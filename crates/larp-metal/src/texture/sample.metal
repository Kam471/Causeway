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
