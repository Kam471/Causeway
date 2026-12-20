#include <metal_stdlib>
using namespace metal;
kernel void detile(device const uchar4 *pixels [[buffer(0)]],
                   device const uint *offsets [[buffer(1)]],
                   texture2d<uint, access::write> out [[texture(0)]],
                   uint2 pos [[thread_position_in_grid]]) {
    if (pos.x >= out.get_width() || pos.y >= out.get_height()) return;
    uint i = pos.y * out.get_width() + pos.x;
    out.write(uint4(pixels[offsets[i]]), pos);
}
