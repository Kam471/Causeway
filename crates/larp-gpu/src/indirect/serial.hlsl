// Built-in Wine compilers may lack structured stores, group sync and
// UAV loads. One thread processes a bounded window of records. The host
// copies the ten budget words to a distinct read-only buffer between
// dispatches. No access aliases the destination or depends on atomics.
cbuffer Record : register(b0) {
    uint kind;
    uint stride;
    uint records;
    uint args_offset;
    uint flags;
    uint count_offset;
    uint first;
    uint limit;
};
ByteAddressBuffer src : register(t0);
ByteAddressBuffer count_buf : register(t1);
ByteAddressBuffer prior : register(t2);
RWByteAddressBuffer dst : register(u0);
RWByteAddressBuffer budget : register(u1);
static const uint BUDGET = 1u << 27;
static const uint SPLIT = 2;

[numthreads(1, 1, 1)]
void main() {
    if ((flags & 8u) != 0) {
        uint x = src.Load(args_offset);
        uint y = src.Load(args_offset + 4u);
        uint z = src.Load(args_offset + 8u);
        if (max(x, max(y, z)) > 65535u) {
            budget.Store(28u, prior.Load(28u) + 1u);
            budget.Store(36u, max(prior.Load(36u), count_offset));
        }
        budget.Store(32u, max(prior.Load(32u), x));
        return;
    }
    uint end = min(records, limit);
    if ((flags & 1u) != 0) {
        end = min(end, count_buf.Load(count_offset));
    }
    uint spent = min(prior.Load(0u), BUDGET);
    uint largest = prior.Load(4u);
    uint asked = prior.Load(8u);
    uint changed = prior.Load(20u);
    uint total = prior.Load(24u);
    for (uint i = first; i < end; ++i) {
        uint read_at = args_offset + i * stride;
        uint write_at = i * stride;
        uint a = src.Load(read_at);
        uint b = src.Load(read_at + 4u);
        uint c = src.Load(read_at + 8u);
        uint x = a;
        uint y = b;
        uint z = c;
        uint cost;
        bool draw = kind <= 1u;
        bool split = (flags & 4u) != 0;
        if (draw) {
            // Vertex / index count and instances. Keep the location,
            // signed vertex offset and any additional words byte exact.
            if (x >= (1u << 23)) {
                x = 0;
                y = 0;
            }
            y = min(y, (1u << 26) / max(x, 1u));
            cost = x * y;
        } else if (kind == 2u) {
            y = min(y, 65535u);
            z = min(z, 65535u);
            if (!split || y > 1u || z > 1u || x > SPLIT * 65535u) {
                x = min(x, 65535u);
            }
            if (z != 0u && x * y > (1u << 20) / max(z, 1u)) {
                x = 0;
                y = 0;
                z = 0;
            }
            cost = x * y * z * 64u;
        } else {
            if (x > 65535u) {
                x = 0;
                y = 0;
                z = 0;
            }
            largest = max(largest, x);
            asked += x;
            y = min(y, 1u);
            z = min(z, 1u);
            cost = x * y * z * 128u;
        }
        if (cost > BUDGET - spent) {
            x = 0;
            y = 0;
            if (!draw) z = 0;
        }
        spent += min(cost, BUDGET - spent);
        total += 1u;
        if (x != a || y != b || z != c) changed += 1u;
        if (split) {
            for (uint j = 0; j < SPLIT; ++j) {
                uint at = write_at + 12u * j;
                dst.Store(at, min(x, 65535u));
                dst.Store(at + 4u, y);
                dst.Store(at + 8u, z);
                x -= min(x, 65535u);
            }
        } else {
            dst.Store(write_at, x);
            dst.Store(write_at + 4u, y);
            dst.Store(write_at + 8u, z);
            for (uint off = 12u; off < stride; off += 4u) {
                dst.Store(write_at + off, src.Load(read_at + off));
            }
        }
    }
    budget.Store(0u, spent);
    budget.Store(4u, largest);
    budget.Store(8u, asked);
    budget.Store(20u, changed);
    budget.Store(24u, total);
}
