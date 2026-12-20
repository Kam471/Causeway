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

#ifdef GPU_INDEXED
// Synthetic producer. The private records and count are never uploaded
// or read by the CPU. A valid final white draw must be suppressed by the
// GPU count in one pass and by the host maximum in the reverse pass.
kernel void indexed_produce(device uint *records [[buffer(0)]],
                            device uint *count [[buffer(1)]],
                            constant uint &reversed [[buffer(2)]],
                            uint slot [[thread_position_in_grid]]) {
    if (slot >= 13) return;
    if (slot == 0) count[0] = reversed != 0 ? 99u : 12u;
    device uint *r = records + slot * 8;
    r[0] = 6;
    r[1] = 1;
    r[2] = (slot & 1u) == 0 ? 2u : 8u;
    r[3] = (slot & 1u) == 0 ? 1u : as_type<uint>(-3);
    r[4] = slot < 4 ? slot + 1 : 0;
    r[5] = r[6] = r[7] = 0xa5a5a5a5u;
    // Slots 5..11 are only inspected after completion. Never render them.
    switch (slot) {
        case 4: r[1] = 0; break;
        case 5: r[0] = 0; r[2] = 0xffffffffu; break;
        case 6: r[2] = 0xfffffffeu; break;
        case 7: r[1] = 2; r[4] = 0xffffffffu; break;
        case 8: r[3] = as_type<uint>(-1); break;
        case 9: r[3] = 1; break;
        case 10: r[0] = 1; r[2] = 14; break;
        case 11: r[0] = 0xffffffffu; break;
    }
}

// One 32-thread group per input slot. Inactive, empty or invalid commands
// always overwrite the whole output record. Never compact across slots:
// each draw is associated with its own scissor, depth and stencil state.
kernel void indexed_prepare(device const uint *records [[buffer(0)]],
                            device const uint *count [[buffer(1)]],
                            device const uchar *indices [[buffer(2)]],
                            device uint *output [[buffer(3)]],
                            device uint *status [[buffer(4)]],
                            constant uint *limits [[buffer(5)]],
                            uint slot [[threadgroup_position_in_grid]],
                            uint lane [[thread_index_in_threadgroup]]) {
    threadgroup uint errors[32];
    if (slot >= limits[6]) return;
    uint state = 0;
    device const uint *r = records + slot * limits[0];
    if (slot < min(count[0], limits[1])) {
        const uint n = r[0], instances = r[1], first = r[2], start = r[4];
        if (n == 0 || instances == 0) state = 2;
        else if (first > limits[2] || n > limits[2] - first ||
                 start > limits[5] || instances > limits[5] - start) state = 3;
        else state = 1;
    }
    uint invalid = 0;
    if (state == 1) {
        const uint width = limits[3], base = r[3];
        for (uint j = lane; j < r[0]; j += 32) {
            device const uchar *p = indices + (r[2] + j) * width;
            uint index = uint(p[0]) | (uint(p[1]) << 8);
            if (width == 4) index |= (uint(p[2]) << 16) | (uint(p[3]) << 24);
            // 32-bit addition is defined modulo 2^32. Check the wrap
            // direction before accepting the adjusted vertex.
            const uint v = index + base;
            const bool overflow = as_type<int>(base) < 0 ? v > index : v < index;
            invalid |= uint(overflow || v >= limits[4]);
        }
    }
    errors[lane] = invalid;
    threadgroup_barrier(mem_flags::mem_threadgroup);
    if (lane != 0) return;
    for (uint i = 0; i < 32; ++i) {
        if (errors[i] != 0) state = 4;
    }
    for (uint i = 0; i < 5; ++i) output[slot * 5 + i] = state == 1 ? r[i] : 0;
    status[slot] = state;
}
#endif
