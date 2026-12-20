//! Optional offline DXIL validation for the Mac and Linux development hosts.
//! Use only the explicitly chosen native dxv. Keep inputs off the command
//! line and unlink the staging file while empty, before writing any bytes.
//! Windows uses its in-process validator, including for pipeline creation.

use std::fs::{File, OpenOptions};
use std::io::{self, Seek, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone)]
pub struct Validator {
    program: PathBuf,
}

// dxv expects a seekable file (an ordinary pipe reports a length of zero).
// Its stdin inherits just this file, open at the beginning of the container.
fn input(data: &[u8]) -> io::Result<File> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp = std::env::temp_dir();
    for _ in 0..32 {
        let ticket = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = tmp.join(format!(".causeway-dxv-{}-{ticket}", std::process::id()));
        let mut file = match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            other => other?,
        };
        std::fs::remove_file(path)?;
        file.write_all(data)?;
        file.rewind()?;
        return Ok(file);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no private DXIL input available",
    ))
}

impl Validator {
    /// Never search the working directory, PATH or a Wine prefix.
    pub fn default_path() -> Option<PathBuf> {
        std::env::var_os("CAUSEWAY_DXV").map(PathBuf::from)
    }

    pub fn load(path: Option<&Path>) -> Result<Self, String> {
        let program = path
            .filter(|p| p.is_absolute())
            .ok_or("set CAUSEWAY_DXV to the absolute path of a trusted native dxv executable")?;
        let attr = program
            .metadata()
            .map_err(|e| format!("cannot open CAUSEWAY_DXV: {e}"))?;
        if !attr.is_file() || attr.permissions().mode() & 0o111 == 0 {
            return Err("CAUSEWAY_DXV must be an executable file".into());
        }
        Ok(Self {
            program: program.to_owned(),
        })
    }

    /// Check the executable on a small synthetic program before scanning
    /// a directory. Catch missing libraries and commands that ignore input.
    pub fn checked() -> Result<Self, String> {
        let mut v = Self::load(Self::default_path().as_deref())?;
        v.validate(&mut super::image_dimensions_probe(true))?;
        if v.validate(&mut [0; 64]).is_ok() {
            return Err("CAUSEWAY_DXV accepted invalid input".into());
        }
        Ok(v)
    }

    /// The offline check does not replace the emitted program with a signed
    /// copy. No pipeline is created on this host.
    pub fn validate(&mut self, container: &mut [u8]) -> Result<(), String> {
        let file = input(container).map_err(|e| format!("cannot stage DXIL for dxv: {e}"))?;
        let output = Command::new(&self.program)
            .args(["/dev/stdin", "-o", "/dev/null"])
            .stdin(file)
            .output()
            .map_err(|e| format!("cannot run CAUSEWAY_DXV: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        let text = if output.stderr.is_empty() {
            &output.stdout
        } else {
            &output.stderr
        };
        let message = String::from_utf8_lossy(text);
        Err(format!("dxv {}: {}", output.status, message.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn no_search_path_or_directory() {
        assert!(Validator::load(None).is_err());
        assert!(Validator::load(Some(Path::new("dxv"))).is_err());
        assert!(Validator::load(Some(Path::new("/"))).is_err());
        assert!(Validator::load(Some(Path::new("/dev/null"))).is_err());
    }

    #[test]
    fn seekable_inputs_are_private_unlinked_and_independent() {
        let mut a = input(b"first").unwrap();
        let mut b = input(b"second").unwrap();
        for file in [&a, &b] {
            let meta = file.metadata().unwrap();
            assert_eq!(meta.nlink(), 0);
            assert_eq!(meta.permissions().mode() & 0o077, 0);
        }
        let mut bytes = Vec::new();
        b.read_to_end(&mut bytes).unwrap();
        a.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"secondfirst");
    }

    #[test]
    fn explicit_validator_accepts_emitted_dxil_and_rejects_bad_input() {
        let Some(path) = Validator::default_path() else {
            return;
        };
        let mut validator = Validator::load(Some(&path)).unwrap();
        let mut original = crate::emit::image_dimensions_probe(true);
        let expected = original.clone();
        validator.validate(&mut original).unwrap();
        assert_eq!(original, expected);
        assert!(validator.validate(&mut [0; 64]).is_err());
    }
}
