
cbuffer C : register(b0) { uint triangles; uint swap; uint bias; uint limit; uint ib_bytes; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
uint u16at(uint o) {
    uint a = bias + o;
    uint w = ib.Load(a & ~3u);
    return (w >> ((a & 2u) * 8u)) & 0xFFFFu;
}
uint3 corners(uint t, uint first, uint words, uint blocks, uint at) {
    if (t >= triangles || t >= words) return uint3(0u, 0u, 0u);
    uint tri = ib.Load(bias + first + 4u * t);
    bool bounded = ib_bytes != 0xFFFFFFFFu;
    uint id = tri >> 21;
    if (bounded && id >= blocks) return uint3(0u, 0u, 0u);
    uint2 rec = ib.Load2(bias + 12u + 16u * id);
    uint base = (((rec.x >> 14) & 1u) << 16) | (rec.y & 0xFFFFu);
    uint c0 = tri & 0x7Fu;
    uint c1 = (tri >> 7) & 0x7Fu;
    uint c2 = (tri >> 14) & 0x7Fu;
    if (swap != 0u) { uint c = c0; c0 = c2; c2 = c; }
    if (bounded) {
        uint max_off = 2u * (base + max(c0, max(c1, c2)));
        uint stream_bytes = ib_bytes - at;
        if (stream_bytes < 4u || (max_off & ~3u) > stream_bytes - 4u) return uint3(0u, 0u, 0u);
    }
    return uint3(u16at(at + 2u * (base + c0)), u16at(at + 2u * (base + c1)), u16at(at + 2u * (base + c2)));
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint p = id.x;
    if (2u * p >= triangles) return;
    uint blocks = ib.Load(bias) & 0x1FFFFu;
    uint words = ib.Load(bias + 4u);
    uint first = 12u + 16u * blocks;
    uint at = first + 4u * words;
    if (ib_bytes != 0xFFFFFFFFu && (first > ib_bytes || words > ((ib_bytes - first) >> 2))) {
        outb.Store3(12u * p, uint3(0u, 0u, 0u));
        return;
    }
    uint3 a = corners(2u * p, first, words, blocks, at);
    uint3 b = corners(2u * p + 1u, first, words, blocks, at);
    if (limit != 0u) {
        if (a.x >= limit || a.y >= limit || a.z >= limit) a = uint3(0u, 0u, 0u);
        if (b.x >= limit || b.y >= limit || b.z >= limit) b = uint3(0u, 0u, 0u);
    }
    outb.Store3(12u * p, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
}
