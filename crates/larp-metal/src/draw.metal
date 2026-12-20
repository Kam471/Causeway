#include <metal_stdlib>
using namespace metal;
vertex float4 rect_vertex(constant float2 *vertices [[buffer(0)]], uint i [[vertex_id]]) {
    return float4(vertices[i], 0, 1);
}
fragment uint4 rect_pixel(float4 position [[position]], constant uint &mask [[buffer(0)]]) {
    uint2 p = uint2(position.xy);
    return uint4(p.x ^ mask, p.y, p.x ^ p.y, 255);
}

struct IndexedVertex {
    float4 position [[position]];
    float4 colour;
};

vertex IndexedVertex indexed_vertex(constant float2 *positions [[buffer(0)]],
                                    constant float4 *palette [[buffer(1)]],
                                    constant float *depths [[buffer(2)]],
                                    uint v [[vertex_id]], uint i [[instance_id]]) {
    return {float4(positions[v], depths[i], 1.0f), palette[i]};
}

fragment float4 indexed_pixel(IndexedVertex in [[stage_in]]) {
    return in.colour;
}
