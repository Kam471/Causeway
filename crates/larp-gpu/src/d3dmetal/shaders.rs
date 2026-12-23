//! D3DMetal looks up translated programs by the DXIL HASH part. A zero
//! identifier on every program can return another program's compiled code.
//! See WinMac 9f4adbb9, docs/macos.md. Apply DXC's bitcode identifier only
//! to our own translated copies, downstream of the portable shader cache.
//! The DXBC header digest covers the entire part table, including HASH.

use super::Backend;
use larp_shader::{Container, FourCC, emit::container_digest};

impl Backend {
    pub(crate) fn identify_shader(self, bytes: &mut [u8]) -> Result<(), &'static str> {
        if self == Self::Default {
            return Ok(());
        }
        let container = Container::parse(bytes).map_err(|_| "invalid translated DXBC container")?;
        if container.size != bytes.len() || container.digest != container_digest(bytes) {
            return Err("translated DXBC size or checksum mismatch");
        }
        // The translator emits a packed, nonoverlapping sequence. A bad
        // table must never let a metadata write touch program bytes.
        let mut end = 32 + 4 * container.parts.len();
        let mut hash = None;
        let mut dxil = None;
        for part in &container.parts {
            if part.offset != end {
                return Err("unexpected translated DXBC part layout");
            }
            end += 8 + part.data.len();
            match part.fourcc {
                FourCC::HASH if hash.replace(part).is_some() => {
                    return Err("duplicate shader identifier");
                }
                FourCC::DXIL if dxil.replace(part.data).is_some() => {
                    return Err("duplicate shader program");
                }
                _ => {}
            }
        }
        let hash = hash.ok_or("missing shader identifier")?;
        let program = dxil.ok_or("missing translated program")?;
        if end != bytes.len() || hash.data.len() != 20 {
            return Err("unexpected translated shader identifier layout");
        }
        // These are the program fields written in larp-shader/emit/shader.rs.
        // BitcodeOffset is relative to the magic at byte eight.
        if program.len() <= 24
            || !program.len().is_multiple_of(4)
            || program[4..8] != ((program.len() / 4) as u32).to_le_bytes()
            || &program[8..12] != b"DXIL"
            || program[16..20] != 16u32.to_le_bytes()
            || program[20..24] != ((program.len() - 24) as u32).to_le_bytes()
        {
            return Err("invalid translated bitcode range");
        }
        // Keep existing compiler identifiers and their flags unchanged.
        if hash.data != [0; 20] {
            return Ok(());
        }
        // The first four bytes are DXC's flags (no source text included).
        // MD5 here is a program identifier for driver interoperability.
        let id = md5::compute(&program[24..]);
        let start = hash.offset + 8 + 4;
        bytes[start..start + 16].copy_from_slice(&id.0);
        let digest = container_digest(bytes);
        bytes[4..20].copy_from_slice(&digest);
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../larp-shader/tests/page_boundaries/page_boundary_input.rs"]
mod input;

#[cfg(test)]
mod tests {
    use super::*;

    fn translated(threads: u32) -> Vec<u8> {
        // A synthetic compute program with no side effects. Changing its
        // group size changes the program metadata but keeps the stage.
        let source = input::boundary_container(&[0xbf81_0000], 4, 4 << 1, [threads, 1, 1]);
        larp_shader::emit::translate(&source).unwrap().dxil
    }

    fn identifier(bytes: &[u8]) -> [u8; 16] {
        let parsed = Container::parse(bytes).unwrap();
        let hash = parsed.part(FourCC::HASH).unwrap();
        assert_eq!(&hash.data[..4], &[0; 4]);
        hash.data[4..].try_into().unwrap()
    }

    fn refresh_header(bytes: &mut [u8]) {
        let digest = container_digest(bytes);
        bytes[4..20].copy_from_slice(&digest);
    }

    #[test]
    fn same_length_translations_have_distinct_dxc_program_identifiers() {
        let mut shaders = [translated(2), translated(3)];
        assert_eq!(shaders[0].len(), shaders[1].len());
        for bytes in &mut shaders {
            assert_eq!(identifier(bytes), [0; 16]);
            let original = bytes.clone();
            Backend::Default.identify_shader(bytes).unwrap();
            assert_eq!(bytes, &original);
            Backend::D3DMetal.identify_shader(bytes).unwrap();
            let updated = Container::parse(bytes).unwrap();
            assert_eq!(updated.digest, container_digest(bytes));
            let program = updated.part(FourCC::DXIL).unwrap();
            assert_eq!(identifier(bytes), md5::compute(&program.data[24..]).0);
            for before in Container::parse(&original).unwrap().parts {
                let after = updated.part(before.fourcc).unwrap();
                assert_eq!(before.offset, after.offset);
                if before.fourcc != FourCC::HASH {
                    assert_eq!(before.data, after.data);
                }
            }
            let once = bytes.clone();
            Backend::D3DMetal.identify_shader(bytes).unwrap();
            assert_eq!(bytes, &once);
        }
        assert_ne!(identifier(&shaders[0]), identifier(&shaders[1]));
    }

    // When DXC built the optional helpers, compare the entire regenerated
    // container against the actual output of the user's compiler.
    #[cfg(all(windows, larp_helper_dxc))]
    #[test]
    fn program_identifiers_match_dxc_on_both_indirect_variants() {
        let programs: [&[u8]; 2] = [
            include_bytes!(concat!(env!("OUT_DIR"), "/clamp-2.dxil")),
            include_bytes!(concat!(env!("OUT_DIR"), "/clamp-4.dxil")),
        ];
        for program in programs {
            let parsed = Container::parse(program).unwrap();
            let start = parsed.part(FourCC::HASH).unwrap().offset + 8;
            let mut generated = program.to_vec();
            generated[start..start + 20].fill(0);
            refresh_header(&mut generated);
            Backend::D3DMetal.identify_shader(&mut generated).unwrap();
            assert_eq!(generated.as_slice(), program);
        }
    }

    #[test]
    fn invalid_cached_programs_are_rejected_without_any_write() {
        let source = translated(1);
        let parsed = Container::parse(&source).unwrap();
        let hash = parsed.part(FourCC::HASH).unwrap().offset;
        let program = parsed.part(FourCC::DXIL).unwrap().offset + 8;
        let reject = |mut bytes: Vec<u8>| {
            let unchanged = bytes.clone();
            assert!(Backend::D3DMetal.identify_shader(&mut bytes).is_err());
            assert_eq!(bytes, unchanged);
        };
        reject(source[..source.len() - 1].to_vec());
        let mut corrupt = source.clone();
        corrupt[program + 24] ^= 1;
        reject(corrupt);
        for offset in [
            32,
            hash,
            hash + 4,
            program + 4,
            program + 8,
            program + 16,
            program + 20,
        ] {
            let mut bytes = source.clone();
            bytes[offset] ^= 1;
            refresh_header(&mut bytes);
            reject(bytes);
        }
    }
}
