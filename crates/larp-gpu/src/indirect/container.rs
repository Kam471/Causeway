//! Basic DXC output checks before embedding a layer-owned compute helper.
//! This is not a signature verifier. Use a trusted native compiler. D3DMetal
//! caches shader objects by their identifiers. Never give it an empty key
//! or synthesize one for an incomplete compiler installation.

fn word(bytes: &[u8], offset: usize) -> Option<usize> {
    let bytes = bytes.get(offset..)?.get(..4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
}

pub fn check(bytes: &[u8]) -> Result<(), &'static str> {
    if !bytes.starts_with(b"DXBC") || word(bytes, 24) != Some(bytes.len()) {
        return Err("invalid container size or signature");
    }
    if bytes[4..20].iter().all(|&v| v == 0) {
        return Err("missing container identifier");
    }
    let count = word(bytes, 28).ok_or("missing part count")?;
    if count > bytes.len().saturating_sub(32) / 4 {
        return Err("truncated part table");
    }
    let mut program = false;
    let mut identifier = false;
    for i in 0..count {
        let at = word(bytes, 32 + i * 4).ok_or("missing part offset")?;
        if at < 32 + count * 4 || !at.is_multiple_of(4) {
            return Err("bad part offset");
        }
        let part = bytes.get(at..).ok_or("bad part offset")?;
        let length = word(part, 4).ok_or("missing part size")?;
        let data = part[8..].get(..length).ok_or("truncated part")?;
        match &part[..4] {
            b"DXIL" => {
                // Program version for a compute shader at shader model 6.0,
                // then length and the bitcode header.
                if program
                    || word(data, 0) != Some((5 << 16) | 0x60)
                    || data.get(8..12) != Some(b"DXIL")
                    || data.len() <= 24
                {
                    return Err("expected one cs_6_0 program");
                }
                program = true;
            }
            b"HASH" => {
                if identifier || data.len() != 20 || data[4..].iter().all(|&v| v == 0) {
                    return Err("missing or duplicate shader identifier");
                }
                identifier = true;
            }
            _ => {}
        }
    }
    if !program || !identifier {
        return Err("compiler did not produce DXIL with a shader identifier");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, n: usize) {
        bytes[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
    }

    // Synthetic structural fixture only. Does not contain shader bitcode.
    fn sample() -> Vec<u8> {
        let mut bytes = vec![0; 104];
        bytes[0..4].copy_from_slice(b"DXBC");
        bytes[4] = 1;
        put(&mut bytes, 24, 104);
        put(&mut bytes, 28, 2);
        put(&mut bytes, 32, 40);
        put(&mut bytes, 36, 68);
        bytes[40..44].copy_from_slice(b"HASH");
        put(&mut bytes, 44, 20);
        bytes[52] = 1;
        bytes[68..72].copy_from_slice(b"DXIL");
        put(&mut bytes, 72, 28);
        put(&mut bytes, 76, (5 << 16) | 0x60);
        bytes[84..88].copy_from_slice(b"DXIL");
        bytes
    }

    #[test]
    fn only_complete_containers_with_two_nonempty_identifiers_are_embedded() {
        let bytes = sample();
        check(&bytes).unwrap();
        for n in 0..bytes.len() {
            let mut truncated = bytes[..n].to_vec();
            if n >= 28 {
                put(&mut truncated, 24, n);
            }
            assert!(check(&truncated).is_err(), "length {n}");
        }
        for offset in [0, 4, 40, 52, 68, 76, 84] {
            let mut broken = bytes.clone();
            broken[offset] = 0;
            assert!(check(&broken).is_err(), "offset {offset}");
        }
        for offset in [24, 28, 32, 36, 44, 72] {
            let mut broken = bytes.clone();
            put(&mut broken, offset, u32::MAX as usize);
            assert!(check(&broken).is_err(), "word {offset}");
        }
        for offset in [0, 7, 32, 40] {
            let mut duplicate = bytes.clone();
            put(&mut duplicate, 36, offset);
            assert!(check(&duplicate).is_err());
        }
    }
}
