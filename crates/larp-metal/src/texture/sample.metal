#include <metal_stdlib>
using namespace metal;

vertex float4 sample_vertex(uint id [[vertex_id]]) {
    float2 uv = float2(id & 1u, id >> 1u);
    return float4(uv * 4.0f - 1.0f, 0.0f, 1.0f);
}

fragment uint4 read_array(float4 position [[position]],
                          texture2d_array<uint, access::read> source [[texture(0)]],
                          constant uint2& region [[buffer(0)]]) {
    uint2 size = uint2(source.get_width(region.y), source.get_height(region.y));
    return source.read(uint2(position.xy) % size, region.x, region.y);
}

// Same layout and generated pattern as the R32_UINT -> RGB9E5 guest
// comparison. Each mip is an independent dispatch. Keep full precision
// even on hardware with faster half math.
kernel void light_write(texture2d<uint, access::write> image [[texture(0)]],
                        constant uint4& region [[buffer(0)]],
                        uint2 p [[thread_position_in_grid]]) {
    if (any(p >= region.xy)) return;
    uint index = region.w + p.y * region.x + p.x;
    image.write(uint4(index * 2654435761u), p, region.z);
}

kernel void light_read(texture2d<float, access::read> image [[texture(0)]],
                       constant uint4& region [[buffer(0)]],
                       device uint4* result [[buffer(1)]],
                       uint2 p [[thread_position_in_grid]]) {
    if (any(p >= region.xy)) return;
    uint index = region.w + p.y * region.x + p.x;
    result[index] = as_type<uint4>(image.read(p, region.z));
}

// The same eight 2x2 quads used by the translated guest programs.
// Sampling in a kernel has no implicit fragment derivatives. Recover the
// gradients from each quad, and scale both by two to express bias +1.
kernel void sample_offsets(texture2d<float> image [[texture(0)]],
                           depth2d<float> depth [[texture(1)]],
                           device float *values [[buffer(0)]],
                           uint lane [[thread_position_in_grid]]) {
    constexpr sampler nearestPoint(coord::normalized, address::clamp_to_edge,
                            filter::nearest, mip_filter::nearest);
    constexpr sampler comparison(coord::normalized, address::clamp_to_edge,
                              filter::nearest, mip_filter::nearest,
                              compare_func::less);
    constexpr int2 offset(-1, 2);
    const float2 pos = float2(4 + (lane & 1), 2 + ((lane >> 1) & 1)) * 0.125f;
    for (uint narrow = 0; narrow < 2; ++narrow) {
        const float2 uv = narrow ? float2(half2(pos)) : pos;
        const float2 dx = abs(quad_shuffle_xor(uv, ushort(1)) - uv);
        const float2 dy = abs(quad_shuffle_xor(uv, ushort(2)) - uv);
        const float2 gx = narrow ? float2(half2(0.125h, 0.0h)) : float2(0.125f, 0.f);
        const float2 gy = gx.yx;
        const float lod = narrow ? float(half(2.0h)) : 2.0f;
        const uint first = narrow * 32 + lane;
        values[first] = image.sample(nearestPoint, uv, gradient2d(dx, dy), min_lod_clamp(lod), offset).r;
        values[first + 64] = image.sample(nearestPoint, uv, gradient2d(gx, gy), offset).r;
        values[first + 128] = image.sample(nearestPoint, uv, gradient2d(gx, gy), min_lod_clamp(lod), offset).r;
        values[first + 192] = image.sample(nearestPoint, uv, level(lod), offset).r;
        values[first + 256] = image.sample(nearestPoint, uv, gradient2d(dx * 2.f, dy * 2.f), offset).r;
        values[first + 320] = image.sample(nearestPoint, uv, gradient2d(dx * 2.f, dy * 2.f), min_lod_clamp(lod), offset).r;

        // In these six pairs, coordinate precision varies independently
        // from derivative precision. Decode the two half components of
        // each direction separately and put the larger step on each axis.
        const float2 span(0.125f, 0.f);
        const uint base = 416 + first;
        values[base] = image.sample(nearestPoint, uv, gradient2d(span, span.yx)).r;
        values[base + 64] = image.sample(nearestPoint, uv, gradient2d(span, span.yx), min_lod_clamp(lod)).r;
        const float2 wideX = float2(as_type<half2>(0x00003000u));
        const float2 shortX = float2(as_type<half2>(0x00002c00u));
        const float2 wideY = float2(as_type<half2>(0x30000000u));
        const float2 tallY = float2(as_type<half2>(0x38000000u));
        values[base + 128] = image.sample(nearestPoint, uv, gradient2d(wideY, shortX)).r;
        values[base + 192] = image.sample(nearestPoint, uv, gradient2d(shortX, tallY), min_lod_clamp(lod)).r;
        values[base + 256] = image.sample(nearestPoint, uv, gradient2d(shortX.yx, wideX), offset).r;
        values[base + 320] = image.sample(nearestPoint, uv, gradient2d(wideX, wideY), min_lod_clamp(lod), offset).r;
    }
    values[384 + lane] = depth.sample_compare(comparison, pos, 0.75f, level(0.f), offset);
}
