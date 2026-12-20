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
