//! A count of the title's mesh programs by the size of their declared
//! outputs, and of the mesh+pixel pairs linked
//! (`victory_shader::emit::MeshCounts`): what tells whether the mesh output
//! diet (`VICTORY_MESH_DIET=1`) has anything to save.
//!
//! Each program and each pair counts once a process, whether the shader
//! cache served it or it was translated now, so a run with a full cache
//! counts too. The line comes every 1000 programs the cache hands out (when
//! the count changed), at the end of a preload and at the end of a run. It
//! names no program. `VICTORY_MESH_CENSUS=0`: nothing is counted or said.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use victory_shader::emit::{HostShader, MeshCounts};
use victory_shader::{Container, FourCC, HwStage};

#[derive(Default)]
struct State {
    /// The programs and pairs counted (their BLAKE3).
    seen: HashSet<[u8; 32]>,
    counts: MeshCounts,
    /// The counts of the last line.
    said: Option<MeshCounts>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Programs of any stage the cache handed out (not in a link).
static PROGRAMS: AtomicU64 = AtomicU64::new(0);

/// Whether the count runs: on unless `VICTORY_MESH_CENSUS=0`.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| census_on(std::env::var_os("VICTORY_MESH_CENSUS").as_deref()))
}

fn census_on(setting: Option<&std::ffi::OsStr>) -> bool {
    setting.is_none_or(|v| v != "0")
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(s.get_or_insert_with(State::default))
}

/// The title's mesh program in `container`.
fn mesh_program(container: &[u8]) -> Option<victory_shader::NativeProgram> {
    let c = Container::parse(container).ok()?;
    let part = c.part(FourCC::DXIL).or(c.part(FourCC::ACCC))?;
    victory_shader::native_programs(part.data)
        .ok()?
        .into_iter()
        .find(|p| p.stage == HwStage::Ms)
}

/// A program as the cache hands it out, unlinked: counted if it is a mesh
/// program not counted before.
pub(crate) fn note_program(container: &[u8], shader: &HostShader) {
    if !on() {
        return;
    }
    let n = PROGRAMS.fetch_add(1, Ordering::Relaxed) + 1;
    if shader.stage == HwStage::Ms {
        let id = *blake3::hash(container).as_bytes();
        if with_state(|s| s.seen.insert(id)) {
            let shape = mesh_program(container).and_then(|native| {
                victory_shader::emit::mesh_shape(&shader.dxil, &native)
                    .ok()
                    .flatten()
            });
            if let Some(shape) = shape {
                with_state(|s| s.counts.add_program(shape));
            }
        }
    }
    if n.is_multiple_of(1000) {
        say(false);
    }
}

/// A mesh program linked to a pixel program (`key`: the link's cache key,
/// which names the pixel program), or its link failed (`None`).
pub(crate) fn note_link(container: &[u8], key: &[u8; 32], linked: Option<&HostShader>) {
    if !on() {
        return;
    }
    let mut id = blake3::Hasher::new();
    id.update(b"mesh+pixel");
    id.update(key);
    id.update(container);
    let id = *id.finalize().as_bytes();
    let bytes = linked.map(|l| victory_shader::emit::declared_mesh_bytes(&l.dxil).ok());
    with_state(|s| {
        if s.seen.insert(id) {
            match bytes {
                Some(Some(b)) => s.counts.add_link(Some(b)),
                Some(None) => {}
                None => s.counts.add_link(None),
            }
        }
    });
}

/// The line: `always` at the end of a preload or a run (if a mesh program
/// was counted), otherwise only when the count changed since the last one.
pub fn say(always: bool) {
    if !on() {
        return;
    }
    let line = with_state(|s| {
        if !due(&s.counts, s.said.as_ref(), always) {
            return None;
        }
        s.said = Some(s.counts.clone());
        Some(s.counts.line(victory_shader::emit::mesh_diet()))
    });
    if let Some(line) = line {
        tracing::info!("mesh outputs: {line}");
    }
}

/// Whether a line is due: something was counted, and it changed since the
/// last line or this is the end of a preload or run (`always`).
fn due(counts: &MeshCounts, said: Option<&MeshCounts>, always: bool) -> bool {
    *counts != MeshCounts::default() && (always || said != Some(counts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn the_count_is_on_unless_0() {
        assert!(census_on(None));
        assert!(census_on(Some(OsStr::new("1"))));
        assert!(!census_on(Some(OsStr::new("0"))));
    }

    #[test]
    fn a_line_when_the_count_changed_or_at_the_end() {
        let empty = MeshCounts::default();
        assert!(!due(&empty, None, true), "nothing counted: no line");
        let mut one = MeshCounts::default();
        one.add_link(None);
        assert!(due(&one, None, false));
        assert!(!due(&one, Some(&one.clone()), false), "unchanged: no line");
        assert!(
            due(&one, Some(&one.clone()), true),
            "at the end: the line again"
        );
        assert!(due(&one, Some(&empty), false));
    }
}
