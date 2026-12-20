#include <metal_stdlib>
using namespace metal;
vertex float4 rect_vertex(constant float2 *vertices [[buffer(0)]], uint i [[vertex_id]]) {
    return float4(vertices[i], 0, 1);
}
fragment uint4 rect_pixel(float4 position [[position]], constant uint &mask [[buffer(0)]]) {
    uint2 p = uint2(position.xy);
    return uint4(p.x ^ mask, p.y, p.x ^ p.y, 255);
}
