//! Turn one-dimensional mesh records into bounded dispatch/draw pairs.
//! Each lane owns one pair. An inactive record still writes a complete,
//! empty pair, so a shorter count cannot resurrect work from an old list.
use super::*;

fn constants(s: &mut Shader, b: usize) -> [V; 8] {
    s.user_data = 8;
    let handle = s.user_data_handle();
    let mut result = [s.m.i32(0); 8];
    for (i, values) in result.chunks_exact_mut(4).enumerate() {
        let row = s.m.i32(i as u32);
        let data = s.op(
            b,
            "cbufferLoadLegacy.i32",
            Attr::ReadOnly,
            s.t.cbuf_ret,
            59,
            &[handle, row],
        );
        for (col, value) in values.iter_mut().enumerate() {
            *value = s.m.extract(b, data, col as u32);
        }
    }
    result
}

fn store(s: &mut Shader, b: usize, handle: V, at: V, data: [V; 4]) {
    let undef = s.m.undef(s.t.i32);
    let mask = s.m.i8(15);
    let align = s.m.i32(4);
    let [x, y, z, w] = data;
    s.op(
        b,
        "rawBufferStore.i32",
        Attr::NoUnwind,
        s.t.void,
        140,
        &[handle, at, undef, x, y, z, w, mask, align],
    );
}

/// t0 holds the mesh records, t1 the optional count (alias t0 without
/// a count). u0 gets one 32-byte record per chunk, group base at +0,
/// DISPATCH at +4, DRAW at +16. Bind b0 to the eight constants below.
pub fn mesh_argument_program() -> Vec<u8> {
    let mut s = Shader::new(false);
    s.threads = Some([64, 1, 1]);
    let start = s.entry;
    let count_check = s.m.new_block();
    let read_record = s.m.new_block();
    let write = s.m.new_block();
    let end = s.m.new_block();
    let src = s.root_srv_handle(0);
    let count = s.root_srv_handle(1);
    let output = s.root_uav_handle(0);
    let [
        stride,
        records,
        capacity,
        parts,
        corners,
        counted,
        src_at,
        count_at,
    ] = constants(&mut s, start);
    let zero = s.m.i32(0);
    let one = s.m.i32(1);
    let tid = s.op(start, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[zero]);
    let record = s.m.bin(start, Bin::UDiv, tid, parts);
    let part = s.m.bin(start, Bin::URem, tid, parts);
    let base = s.m.bin(start, Bin::Mul, part, capacity);
    let allocated = s.m.cmp(start, pred::IULT, record, records);
    s.m.terminate(start, Term::CondBr(allocated, count_check, end));

    // Incoming count and argument buffers may have been written by GPU
    // commands on this very list. Never look at an inactive source record.
    let b = count_check;
    let actual = read(&mut s, b, count, count_at);
    let uncounted = s.m.cmp(b, pred::EQ, counted, zero);
    let within = s.m.cmp(b, pred::IULT, record, actual);
    let active = s.m.bin(b, Bin::Or, uncounted, within);
    s.m.terminate(b, Term::CondBr(active, read_record, write));

    let b = read_record;
    let off = s.m.bin(b, Bin::Mul, record, stride);
    let off = s.m.bin(b, Bin::Add, off, src_at);
    let [x, y, z] = [0, 4, 8].map(|bytes| {
        let delta = s.m.i32(bytes);
        let at = s.m.bin(b, Bin::Add, off, delta);
        read(&mut s, b, src, at)
    });
    let limit = s.m.i32(65535);
    let valid_x = s.m.cmp(b, pred::IULE, x, limit);
    let valid_y = s.m.cmp(b, pred::EQ, y, one);
    let valid_z = s.m.cmp(b, pred::EQ, z, one);
    let valid = s.m.bin(b, Bin::And, valid_x, valid_y);
    let valid = s.m.bin(b, Bin::And, valid, valid_z);
    let available = s.m.cmp(b, pred::IUGT, x, base);
    let live = s.m.bin(b, Bin::And, valid, available);
    let remaining = s.m.bin(b, Bin::Sub, x, base);
    let small = s.m.cmp(b, pred::IULT, remaining, capacity);
    let n = s.m.select(b, small, remaining, capacity);
    let groups = s.m.select(b, live, n, zero);
    s.m.terminate(b, Term::Br(write));

    let b = write;
    let size = s.m.phi(b, s.t.i32);
    s.m.set_phi(size, vec![(groups, read_record), (zero, count_check)]);
    let step = s.m.i32(32);
    let delta = s.m.i32(16);
    let at = s.m.bin(b, Bin::Mul, tid, step);
    let draw = s.m.bin(b, Bin::Add, at, delta);
    store(&mut s, b, output, at, [base, size, one, one]);
    store(&mut s, b, output, draw, [corners, size, zero, zero]);
    s.m.terminate(b, Term::Br(end));
    s.m.terminate(end, Term::Ret);
    s.finish()
}

#[cfg(test)]
mod tests {
    #[test]
    fn argument_preparation_is_a_standalone_compute_program() {
        let mut code = super::mesh_argument_program();
        let c = crate::Container::parse(&code).unwrap();
        let dxil = c.part(crate::FourCC::DXIL).unwrap().data;
        assert_eq!(crate::dxbc::u32_at(dxil, 0).unwrap() >> 16, 5);
        use crate::emit::validator::Validator;
        if let Ok(mut v) = Validator::load(Validator::default_path().as_deref()) {
            v.validate(&mut code).unwrap();
        }
    }
}
