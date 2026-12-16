//! The installer payload: the play tree and the layer bundled with the setup
//! (tauri.conf.json bundle.resources: payload/**/*, filled by the release build).
//! On first use the launcher copies it into the chosen play folder, creating what is
//! missing and refreshing the scripts and the layer when the bundled copy is newer,
//! without ever overwriting the player's saves, settings or choices. The same
//! reconcile runs on every start (and before Play): after a launcher update the next
//! start replaces the layer atomically and refreshes the scripts, preserves every
//! user file, never downgrades to an older payload, and defers while the game runs.
//! Nothing is ever deleted here; stale payload-owned files are simply left alone.

use std::cmp::Ordering;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::rig::{Paths, is_root};

/// Files refreshed wholesale when the payload marker is newer than the one on disk.
const REFRESH: &[&str] = &[
    "play/bin/launch.ps1",
    "play/bin/configure.ps1",
    "play/bin/multiplayer.ps1",
    "play/configure.cmd",
    "play/series-x.cmd",
    "play/series-s.cmd",
    "causeway.cmd",
];

/// Subtrees of play that are the player's alone: never copied into, even when missing.
const PRESERVED_SUBTREES: &[&str] = &["data", "cache", "logs"];

/// Marker schema this build writes and reconciles against. A marker with a higher
/// schema was written by a newer launcher: the payload here is older, hands off.
pub const PAYLOAD_SCHEMA: u32 = 1;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayloadReport {
    pub created: usize,
    pub refreshed: usize,
    pub skipped: usize,
    /// the layer exe was missing and is now installed
    pub layer_installed: bool,
    /// the layer exe was there and the bundled one replaced it
    pub layer_updated: bool,
    /// hex sha-256 of the bundled layer exe
    pub layer_sha256: String,
    /// installed, updated, current, payload-older, deferred-game-running, deferred-rebuild,
    /// deferred-manual or payload-missing
    pub status: String,
    /// candidate layer build ("v38 <sha16>") when a bundled layer update is pending
    pub pending_build: Option<String>,
    /// candidate layer version number when a bundled layer update is pending
    pub pending_version: Option<u32>,
    /// the pipelines were prepared on this PC, so a layer change needs a rebuild first
    pub rebuild_required: bool,
}

impl PayloadReport {
    fn pending_line(&self) -> String {
        let what = match (self.pending_version, &self.pending_build) {
            (Some(v), _) => format!("Layer v{v} is available"),
            (None, Some(b)) => format!("Game layer {b} is available"),
            _ => "A game layer update is available".to_owned(),
        };
        if self.status == "deferred-rebuild" {
            format!("{what}, but the pipelines have to be rebuilt first.")
        } else {
            format!("{what}. Update it from Updates and news.")
        }
    }

    /// One plain line for the play page, when anything changed or needs attention.
    pub fn line(&self) -> Option<String> {
        match self.status.as_str() {
            "installed" => Some("Game files installed.".to_owned()),
            "updated" => Some("Game files updated.".to_owned()),
            "payload-older" => Some(
                "A newer game build is already in the play folder; this setup's files were not put back."
                    .to_owned(),
            ),
            "deferred-game-running" => Some("Game files will update when the game is closed.".to_owned()),
            "deferred-rebuild" | "deferred-manual" => Some(self.pending_line()),
            "payload-missing" => Some(
                "This install carries no bundled game files. Reinstall Causeway, or use the zip release."
                    .to_owned(),
            ),
            _ if self.layer_installed => Some("Game files installed.".to_owned()),
            _ if self.layer_updated || self.refreshed > 0 || self.created > 0 => {
                Some("Game files updated.".to_owned())
            }
            _ => None,
        }
    }
}

/// Where a bundled payload may sit, best first: beside the installed exe (the setup puts
/// resources in <exe folder>\resources\payload), beside the exe itself, then the dev
/// fallback in the launcher's own payload folder.
pub fn payload_candidates(exe_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(dir) = exe_dir {
        out.push(dir.join("resources").join("payload"));
        out.push(dir.join("payload"));
    }
    out.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("payload"));
    out
}

/// A payload folder holds the play tree to copy: the layer exe and the daily script.
pub fn valid_payload(dir: &Path) -> bool {
    dir.join("play").join("bin").join("larp.exe").is_file()
        && dir.join("play").join("bin").join("launch.ps1").is_file()
}

/// The first candidate that is a real payload.
pub fn locate_payload_from(exe_dir: Option<&Path>) -> Option<PathBuf> {
    payload_candidates(exe_dir)
        .into_iter()
        .find(|d| valid_payload(d))
}

fn locate_payload() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_owned));
    locate_payload_from(exe_dir.as_deref())
}

/// A folder the picker may accept as the play folder: a Causeway folder already, or an
/// empty folder the payload can be laid into.
pub fn can_provision(root: &Path) -> bool {
    root.is_dir()
        && (is_root(root)
            || fs::read_dir(root)
                .map(|mut d| d.next().is_none())
                .unwrap_or(false))
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path).with_context(|| format!("Reading {}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f
            .read(&mut buf)
            .with_context(|| format!("Reading {}", path.display()))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The marker on disk: play\bin\payload.json (launcher version + layer sha-256 +
/// payload schema). Markers from before the schema existed read as schema 0.
struct Marker {
    version: String,
    sha: String,
    schema: u32,
    /// bundled layer version number; markers from before layer zip updates have none
    layer_version: Option<u32>,
}

fn read_marker(paths: &Paths) -> Option<Marker> {
    let text = fs::read_to_string(paths.bin.join("payload.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some(Marker {
        version: v.get("launcherVersion")?.as_str()?.to_owned(),
        sha: v.get("layerSha256")?.as_str()?.to_owned(),
        schema: v.get("payloadSchema").and_then(|s| s.as_u64()).unwrap_or(0) as u32,
        layer_version: v.get("layerVersion").and_then(|s| s.as_u64()).and_then(|n| u32::try_from(n).ok()),
    })
}

/// Dotted numeric version order (1.10 > 1.9); a missing part counts as 0 and a part's
/// leading digits are its number, so build suffixes do not upset the comparison.
fn compare_versions(a: &str, b: &str) -> Ordering {
    // semver first (pre-releases sort before their release: 1.4.30-beta.2 < 1.4.30)
    if let (Some(va), Some(vb)) = (crate::update::Version::parse(a), crate::update::Version::parse(b)) {
        return va.cmp(&vb);
    }
    fn parts(v: &str) -> Vec<u64> {
        v.split('.')
            .map(|p| {
                let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse().unwrap_or(0)
            })
            .collect()
    }
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let ord = a.get(i).copied().unwrap_or(0).cmp(&b.get(i).copied().unwrap_or(0));
        if ord != Ordering::Equal {
            return ord;
        }
    }
    Ordering::Equal
}

/// Copies src onto dest through a temp file beside dest, renamed over it (atomic on
/// the same folder): a failure at any point leaves the old dest byte for byte. The
/// rename is retried briefly, for a file another program is holding a moment.
fn copy_atomic(src: &Path, dest: &Path, attempts: u32, delay: Duration) -> Result<()> {
    let file_name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".to_owned());
    let tmp = dest.with_file_name(format!("{file_name}.payload-tmp-{}", std::process::id()));
    fs::copy(src, &tmp).with_context(|| format!("Copying {} to {}", src.display(), tmp.display()))?;
    let mut last: Option<std::io::Error> = None;
    for attempt in 0..attempts.max(1) {
        match fs::rename(&tmp, dest) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                if attempt + 1 < attempts {
                    std::thread::sleep(delay);
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(anyhow::Error::new(last.expect("at least one attempt")).context(format!(
        "Replacing {} did not finish (close the game and anything holding that file, then retry; the old file is untouched)",
        dest.display()
    )))
}

/** Keep one backup of a script the payload is about to replace, so hand edits survive an update. */
fn backup_before_refresh(dest: &Path, launcher_version: &str) {
    if !dest.is_file() {
        return;
    }
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "script".to_owned());
    let backup = dest.with_file_name(format!("{name}.bak-payload-{launcher_version}"));
    if !backup.exists() {
        let _ = fs::copy(dest, &backup);
    }
}

/// The layer's own build label (v29 ...), from the payload's layer-version.txt when it has one.
fn payload_layer_version(payload: &Path) -> Option<String> {
    let text = fs::read_to_string(payload.join("layer-version.txt")).ok()?;
    let v = text.trim().trim_start_matches(['v', 'V']);
    (!v.is_empty() && v.len() <= 16 && v.chars().all(|c| c.is_ascii_digit())).then(|| v.to_owned())
}

/// The layer version number and build stamp ("v38 <first 16 hex>") a payload carries.
fn payload_layer_info(payload: &Path, sha: &str) -> (Option<u32>, Option<String>) {
    let v = payload_layer_version(payload);
    let version = v.as_deref().and_then(|s| s.parse::<u32>().ok());
    let build = v.map(|s| format!("v{} {}", s, &sha[..16.min(sha.len())]));
    (version, build)
}

/// Whether a whole prepare shaders run left its pipeline stamp in the play cache. A new layer
/// binary changes the larp stamp, so installing it means those pipelines are rebuilt first.
pub fn pipelines_prepared(paths: &Paths) -> bool {
    if paths.play.join("cache").join("pipelines").join("precompiled.txt").is_file() {
        return true;
    }
    let Ok(entries) = fs::read_dir(&paths.play) else { return false };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with("cache") && e.path().join("pipelines").join("precompiled.txt").is_file() {
            return true;
        }
    }
    false
}

/// What to do with a bundled layer that differs from the one in the play folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerGate {
    Apply,
    DeferredRebuild,
    DeferredManual,
}

/// Automatic layer updates install when no prepared pipelines would need rebuilding; a prepared
/// cache defers for a Yes/No prompt, and manual mode defers to the Updates page.
pub fn layer_gate(layer_changes: bool, auto_layer: bool, prepared: bool) -> LayerGate {
    if !layer_changes {
        LayerGate::Apply
    } else if !auto_layer {
        LayerGate::DeferredManual
    } else if prepared {
        LayerGate::DeferredRebuild
    } else {
        LayerGate::Apply
    }
}

fn is_shader_replace_key(key: &str) -> bool {
    key.starts_with("play/bin/shader-replace-200/")
}

/// Whether any file the payload would lay down is missing on disk (the preserved
/// data/cache/logs subtrees never count: the payload lays nothing there).
fn any_payload_file_missing(payload: &Path, paths: &Paths) -> bool {
    payload_files(payload).iter().any(|rel| {
        let key = rel_key(rel);
        key != "play/bin/payload.json"
            && !key.starts_with("play/data/")
            && !key.starts_with("play/cache/")
            && !key.starts_with("play/logs/")
            && !paths.root.join(rel).exists()
    })
}

fn write_marker(
    paths: &Paths,
    launcher_version: &str,
    layer_sha256: &str,
    layer_size: u64,
    layer_version: Option<u32>,
) -> Result<()> {
    let bin = &paths.bin;
    fs::create_dir_all(bin).with_context(|| format!("Making {}", bin.display()))?;
    let body = serde_json::json!({
        "launcherVersion": launcher_version,
        "layerSha256": layer_sha256,
        "layerSize": layer_size,
        "layerVersion": layer_version,
        "payloadSchema": PAYLOAD_SCHEMA,
    })
    .to_string();
    let tmp = bin.join("payload.json.tmp");
    fs::write(&tmp, body).with_context(|| format!("Writing {}", tmp.display()))?;
    fs::rename(&tmp, bin.join("payload.json"))
        .with_context(|| format!("Writing {}", bin.join("payload.json").display()))
}

/// The bundled play tree rooted at payload (play\** plus Causeway.cmd beside it),
/// as paths relative to it, in a stable order.
fn payload_files(payload: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.is_dir() {
                walk(&p, base, out);
            } else if p.is_file() && let Ok(rel) = p.strip_prefix(base) {
                out.push(rel.to_owned());
            }
        }
    }
    walk(&payload.join("play"), payload, &mut out);
    if payload.join("Causeway.cmd").is_file() {
        out.push(PathBuf::from("Causeway.cmd"));
    }
    out
}

/// Relative path with forward slashes, lowercased, for the tables above.
fn rel_key(rel: &Path) -> String {
    rel.components()
        .map(|c| match c {
            Component::Normal(s) => s.to_string_lossy().to_lowercase(),
            _ => String::new(),
        })
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether copying rel (relative to the Causeway root) would touch the player's own files.
fn is_preserved(rel: &Path) -> bool {
    let key = rel_key(rel);
    let parts: Vec<&str> = key.split('/').collect();
    if parts.len() >= 3 && parts[0] == "play" && PRESERVED_SUBTREES.contains(&parts[1]) {
        return true;
    }
    // kept values, kept only when they are already there (a missing one is a fresh start)
    key == "play/game-dir.txt"
        || key == "play/options.ini"
        || rel
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("launcher.json"))
}

/// Copies the payload at payload into the play folder at paths.root: the reconcile
/// behind first install and every later update. Missing files and folders are
/// created; the scripts in REFRESH and the layer are replaced (atomically, temp +
/// rename with brief lock retries) only when the marker on disk is older than this
/// payload (missing marker, lower schema, different layer hash or launcher version);
/// preserved files and subtrees are never overwritten and nothing is deleted. An
/// older payload than the installed marker (rollback or side-by-side setup) changes
/// nothing and reports payload-older; while the game runs a needed reconcile defers
/// untouched. Writes play\bin\payload.json only after the layer and scripts reconcile.
pub fn install_payload_from(payload: &Path, paths: &Paths, launcher_version: &str) -> Result<PayloadReport> {
    install_payload_from_with(payload, paths, launcher_version, crate::rig::game_running(), 10, Duration::from_millis(200))
}

/// The reconcile with its running/lock facts given (tests pass their own).
pub fn install_payload_from_with(
    payload: &Path,
    paths: &Paths,
    launcher_version: &str,
    game_running: bool,
    attempts: u32,
    delay: Duration,
) -> Result<PayloadReport> {
    if !payload.is_dir() {
        bail!(
            "The bundled game files were not found (no payload folder at {}). Reinstall Causeway, or use the zip release",
            payload.display()
        );
    }
    if !valid_payload(payload) {
        bail!(
            "The bundled game files are incomplete (the layer or the daily script is missing in {}). Reinstall Causeway, or use the zip release",
            payload.display()
        );
    }
    let layer_src = payload.join("play").join("bin").join("larp.exe");
    let layer_sha = sha256_file(&layer_src)?;
    let layer_size = fs::metadata(&layer_src).map(|m| m.len()).unwrap_or(0);
    let payload_ver = payload_layer_version(payload).and_then(|s| s.parse::<u32>().ok());
    let marker = read_marker(paths);
    // a newer marker on disk (a newer launcher build or schema already reconciled
    // this folder): this payload is the older one, so put nothing back
    if let Some(m) = &marker
        && (m.schema > PAYLOAD_SCHEMA || compare_versions(&m.version, launcher_version) == Ordering::Greater)
    {
        return Ok(PayloadReport {
            layer_sha256: layer_sha,
            status: "payload-older".to_owned(),
            ..Default::default()
        });
    }
    // a newer layer installed from a release zip is never put back to the older bundled layer
    if paths.play.join("bin").join("larp.exe").is_file()
        && let (Some(mv), Some(pv)) = (marker.as_ref().and_then(|m| m.layer_version), payload_ver)
        && mv > pv
    {
        return Ok(PayloadReport {
            layer_sha256: layer_sha,
            status: "payload-older".to_owned(),
            ..Default::default()
        });
    }
    let newer = match &marker {
        None => true,
        Some(m) => {
            m.schema < PAYLOAD_SCHEMA || m.version != launcher_version || !m.sha.eq_ignore_ascii_case(&layer_sha)
        }
    };
    let dest_layer_early = paths.play.join("bin").join("larp.exe");
    let would_change = newer || !dest_layer_early.is_file() || any_payload_file_missing(payload, paths);
    if game_running && would_change {
        return Ok(PayloadReport {
            layer_sha256: layer_sha,
            status: "deferred-game-running".to_owned(),
            ..Default::default()
        });
    }

    let mut report = PayloadReport {
        layer_sha256: layer_sha.clone(),
        ..Default::default()
    };
    let dest_layer = paths.play.join("bin").join("larp.exe");
    let layer_existed = dest_layer.is_file();
    let dest_layer_sha = if layer_existed && newer {
        sha256_file(&dest_layer).ok()
    } else {
        None
    };

    for dir in [
        paths.root.clone(),
        paths.play.clone(),
        paths.bin.clone(),
        paths.play.join("data"),
        paths.play.join("cache"),
        paths.play.join("logs"),
        paths.root.join("launcher"),
    ] {
        fs::create_dir_all(&dir).with_context(|| format!("Making {}", dir.display()))?;
    }

    let files = payload_files(payload);
    for rel in files {
        let key = rel_key(&rel);
        if key == "play/bin/payload.json" {
            continue;
        }
        let src = payload.join(&rel);
        let dest = paths.root.join(&rel);
        if is_preserved(&rel) {
            if dest.exists() {
                report.skipped += 1;
                continue;
            }
            // never lay files into the preserved subtrees, even on a fresh start
            if key.starts_with("play/data/")
                || key.starts_with("play/cache/")
                || key.starts_with("play/logs/")
            {
                report.skipped += 1;
                continue;
            }
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).with_context(|| format!("Making {}", parent.display()))?;
        }
        let is_layer = key == "play/bin/larp.exe";
        if !dest.exists() {
            copy_atomic(&src, &dest, attempts, delay)?;
            report.created += 1;
            if is_layer {
                report.layer_installed = true;
            }
        } else if newer && (is_layer || REFRESH.contains(&key.as_str()) || is_shader_replace_key(&key)) {
            let differs = if is_layer {
                dest_layer_sha.as_deref() != Some(layer_sha.as_str())
            } else {
                fs::read(&src).ok() != fs::read(&dest).ok()
            };
            if differs {
                if REFRESH.contains(&key.as_str()) {
                    backup_before_refresh(&dest, launcher_version);
                }
                copy_atomic(&src, &dest, attempts, delay)?;
                report.refreshed += 1;
                if is_layer {
                    report.layer_updated = layer_existed;
                }
            } else {
                report.skipped += 1;
            }
        } else {
            report.skipped += 1;
        }
    }

    report.status = if report.layer_installed {
        "installed".to_owned()
    } else if report.layer_updated || report.refreshed > 0 || report.created > 0 {
        "updated".to_owned()
    } else {
        "current".to_owned()
    };
    write_marker(paths, launcher_version, &layer_sha, layer_size, payload_ver)?;
    if let Some(v) = payload_layer_version(payload) {
        // the payload always lays down launch.ps1 + larp.exe, so write the marker the next
        // start will read (the Paths this call holds may still name the old layout)
        let stamp = format!("v{v} {}", &layer_sha[..16.min(layer_sha.len())]);
        for stem in ["larp", paths.exe_stem().as_str()] {
            let build = paths.bin.join(format!("{stem}.build"));
            let tmp = build.with_extension("build.tmp");
            if fs::write(&tmp, stamp.as_bytes()).is_ok() {
                let _ = fs::rename(&tmp, &build);
            }
        }
    }
    Ok(report)
}

/// Manual Repair / Yes: lays down the bundled payload, refusing to replace a layer that
/// would need its prepared pipelines rebuilt unless the caller confirmed it. Unlike
/// ensure_payload this ignores the automatic-update switch (the player asked for it).
pub fn repair(paths: &Paths, allow_rebuild: bool) -> Result<PayloadReport> {
    if !allow_rebuild {
        let payload = locate_payload().ok_or_else(|| {
            anyhow::anyhow!("The bundled game files were not found in this install. Reinstall Causeway, or use the zip release")
        })?;
        if valid_payload(&payload) {
            let dest_layer = paths.play.join("bin").join("larp.exe");
            if dest_layer.is_file() {
                let payload_sha = sha256_file(&payload.join("play").join("bin").join("larp.exe"))?;
                let dest_sha = sha256_file(&dest_layer).ok();
                let layer_changes = dest_sha.as_deref() != Some(payload_sha.as_str());
                if layer_changes && pipelines_prepared(paths) {
                    let (version, build) = payload_layer_info(&payload, &payload_sha);
                    return Ok(PayloadReport {
                        layer_sha256: payload_sha,
                        status: "deferred-rebuild".to_owned(),
                        pending_version: version,
                        pending_build: build,
                        rebuild_required: true,
                        ..Default::default()
                    });
                }
            }
        }
    }
    install_payload(paths)
}

/// Installs the bundled payload located for this exe (see payload_candidates), when
/// this build carries one; None for a zip or manual build with no payload.
pub fn install_payload_if_present(paths: &Paths) -> Result<Option<PayloadReport>> {
    match locate_payload() {
        Some(payload) => Ok(Some(install_payload_from(&payload, paths, env!("CARGO_PKG_VERSION"))?)),
        None => Ok(None),
    }
}

/// Installs the bundled payload located for this exe; an error when there is none.
pub fn install_payload(paths: &Paths) -> Result<PayloadReport> {
    install_payload_if_present(paths)?.ok_or_else(|| {
        anyhow::anyhow!("The bundled game files were not found in this install. Reinstall Causeway, or use the zip release")
    })
}

/// The reconcile, run on every start (once on load, again before Play): the layer
/// and scripts the payload carries are put in place when missing and refreshed when
/// this build is newer than the marker on disk, so a launcher update lands on the
/// next start. Already current (same version, schema, layer hash, nothing missing):
/// nothing. An older payload, or a running game, reports its status and changes
/// nothing. No bundled payload (a zip or manual rig) with the layer already there:
/// nothing to do. No payload and no layer: an error the player can act on.
pub fn ensure_payload(paths: &Paths) -> Result<Option<PayloadReport>> {
    // an older rig layout (its own script and exe names) keeps its own files untouched
    if paths.bin.join("launch-200-fix.ps1").is_file() && !paths.bin.join("larp.exe").is_file() {
        return Ok(None);
    }
    let dest_layer = paths.play.join("bin").join("larp.exe");
    let Some(payload) = locate_payload() else {
        if dest_layer.is_file() {
            return Ok(None);
        }
        bail!(
            "The layer (play\\bin\\larp.exe) is missing and this install carries no bundled game files. Reinstall Causeway, or use the zip release"
        );
    };
    if !valid_payload(&payload) {
        return install_payload(paths).map(Some);
    }
    let payload_sha = sha256_file(&payload.join("play").join("bin").join("larp.exe"))?;
    let payload_ver = payload_layer_version(&payload).and_then(|s| s.parse::<u32>().ok());
    let marker = read_marker(paths);
    // a newer launcher payload or a newer layer from a release zip is never put back by this one
    if let Some(m) = &marker
        && (m.schema > PAYLOAD_SCHEMA || compare_versions(&m.version, env!("CARGO_PKG_VERSION")) == Ordering::Greater)
    {
        return Ok(None);
    }
    if dest_layer.is_file()
        && let (Some(mv), Some(pv)) = (marker.as_ref().and_then(|m| m.layer_version), payload_ver)
        && mv > pv
    {
        return Ok(None);
    }
    if dest_layer.is_file() {
        if let Some(m) = &marker
            && m.schema == PAYLOAD_SCHEMA
            && m.version == env!("CARGO_PKG_VERSION")
            && m.sha.eq_ignore_ascii_case(&payload_sha)
            && !any_payload_file_missing(&payload, paths)
        {
            return Ok(None);
        }
        let dest_sha = sha256_file(&dest_layer).ok();
        let layer_changes = dest_sha.as_deref() != Some(payload_sha.as_str());
        if layer_changes {
            let prepared = pipelines_prepared(paths);
            let gate = layer_gate(true, crate::update::prefs().auto_layer, prepared);
            if gate != LayerGate::Apply {
                let (version, build) = payload_layer_info(&payload, &payload_sha);
                let status = match gate {
                    LayerGate::DeferredRebuild => "deferred-rebuild",
                    _ => "deferred-manual",
                };
                return Ok(Some(PayloadReport {
                    layer_sha256: payload_sha,
                    status: status.to_owned(),
                    pending_version: version,
                    pending_build: build,
                    rebuild_required: prepared,
                    ..Default::default()
                }));
            }
        }
    }
    Ok(Some(install_payload(paths)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERSION: &str = "9.9.9";

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A fake payload: the play tree and scripts the release bundle carries, a stub layer.
    fn fake_payload(root: &Path) -> PathBuf {
        let p = root.join("payload");
        write(&p.join("play/bin/larp.exe"), "LAYER-v1");
        write(&p.join("play/bin/launch.ps1"), "launch v1\r\n");
        write(&p.join("play/bin/configure.ps1"), "configure v1\r\n");
        write(&p.join("play/bin/multiplayer.ps1"), "multiplayer v1\r\n");
        write(&p.join("play/configure.cmd"), "@echo configure v1\r\n");
        write(&p.join("play/series-x.cmd"), "@echo series-x v1\r\n");
        write(&p.join("play/series-s.cmd"), "@echo series-s v1\r\n");
        write(&p.join("play/options.ini"), "frame_rate = 60\n");
        write(&p.join("play/data/seed.txt"), "seed\n");
        write(&p.join("Causeway.cmd"), "@echo causeway v1\r\n");
        write(&p.join("layer-version.txt"), "29\n");
        p
    }

    fn fresh(tag: &str) -> PathBuf {
        let root = crate::saveshare::temp_dir(tag);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn cleanup(root: &Path) {
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_stable_update_replaces_a_beta_marker() {
        let root = fresh("payload-beta-stable");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        install_payload_from(&payload, &dest, "1.4.30-beta.2").unwrap();
        let report = install_payload_from(&payload, &dest, "1.4.30").unwrap();
        assert_ne!(report.status, "payload-older", "a stable release replaces the beta marker");
        assert_eq!(
            fs::read_to_string(dest.bin.join("payload.json")).unwrap().contains("\"launcherVersion\":\"1.4.30\""),
            true
        );
        cleanup(&root);
    }

    #[test]
    fn a_newer_layer_is_not_downgraded_by_an_older_bundled_payload() {
        let root = fresh("payload-downgrade");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        write(&payload.join("play/bin/larp.exe"), "LAYER-v30");
        write(&payload.join("layer-version.txt"), "30\n");
        install_payload_from(&payload, &dest, "1.4.30").unwrap();
        let marker = fs::read_to_string(dest.bin.join("payload.json")).unwrap();
        assert!(marker.contains("\"layerVersion\":30"), "{marker}");
        // the stale bundled layer of the same launcher version is refused and changes nothing
        write(&payload.join("play/bin/larp.exe"), "LAYER-v29");
        write(&payload.join("layer-version.txt"), "29\n");
        let report = install_payload_from(&payload, &dest, "1.4.30").unwrap();
        assert_eq!(report.status, "payload-older");
        assert_eq!(fs::read_to_string(dest.bin.join("larp.exe")).unwrap(), "LAYER-v30");
        cleanup(&root);
    }

    #[test]
    fn pipelines_prepared_finds_cache_stamps() {
        let root = fresh("payload-prepared");
        let paths = Paths::at(root.clone());
        assert!(!pipelines_prepared(&paths));
        write(&paths.play.join("cache/pipelines/precompiled.txt"), "translation x\n");
        assert!(pipelines_prepared(&paths));
        cleanup(&root);
        let root = fresh("payload-prepared-2");
        let paths = Paths::at(root.clone());
        write(&root.join("play/cache-1209/pipelines/precompiled.txt"), "translation x\n");
        assert!(pipelines_prepared(&paths));
        cleanup(&root);
    }

    #[test]
    fn layer_gate_defers_rebuild_and_manual() {
        assert_eq!(layer_gate(false, true, true), LayerGate::Apply);
        assert_eq!(layer_gate(true, true, false), LayerGate::Apply);
        assert_eq!(layer_gate(true, true, true), LayerGate::DeferredRebuild);
        assert_eq!(layer_gate(true, false, false), LayerGate::DeferredManual);
        assert_eq!(layer_gate(true, false, true), LayerGate::DeferredManual);
    }

    #[test]
    fn report_lines_for_deferred_layer() {
        let r = PayloadReport {
            status: "deferred-rebuild".into(),
            pending_version: Some(38),
            pending_build: Some("v38 abc".into()),
            rebuild_required: true,
            ..Default::default()
        };
        let line = r.line().unwrap();
        assert!(line.contains("Layer v38"), "{line}");
        assert!(line.contains("rebuilt"), "{line}");
        let r = PayloadReport {
            status: "deferred-manual".into(),
            pending_version: Some(38),
            pending_build: Some("v38 abc".into()),
            ..Default::default()
        };
        assert!(r.line().unwrap().contains("Updates and news"));
    }

    #[test]
    fn shader_replacements_refresh_when_the_payload_is_newer() {
        let root = fresh("payload-shader-refresh");
        let p = fake_payload(&root);
        write(&p.join("play/bin/shader-replace-200/a.dxil"), "v1");
        let dest = Paths::at(root.join("dest"));
        install_payload_from(&p, &dest, VERSION).unwrap();
        assert_eq!(fs::read_to_string(dest.bin.join("shader-replace-200/a.dxil")).unwrap(), "v1");
        write(&p.join("play/bin/larp.exe"), "LAYER-v2");
        write(&p.join("play/bin/shader-replace-200/a.dxil"), "v2");
        let report = install_payload_from(&p, &dest, "9.9.10").unwrap();
        assert!(report.layer_updated, "{report:?}");
        assert_eq!(fs::read_to_string(dest.bin.join("shader-replace-200/a.dxil")).unwrap(), "v2");
        cleanup(&root);
    }

    #[test]
    fn candidates_put_the_installed_resources_first() {
        let exe = PathBuf::from(r"C:\Apps\Causeway");
        let c = payload_candidates(Some(&exe));
        assert_eq!(c[0], exe.join("resources").join("payload"));
        assert_eq!(c[1], exe.join("payload"));
        assert!(c[2].ends_with("payload"));
    }

    #[test]
    fn fresh_install_lays_the_layer_and_scripts() {
        let root = fresh("payload-fresh");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        let report = install_payload_from(&payload, &dest, VERSION).unwrap();
        assert!(report.layer_installed);
        assert!(!report.layer_updated);
        assert_eq!(report.layer_sha256, sha256_hex(b"LAYER-v1"));
        assert_eq!(
            fs::read_to_string(dest.bin.join("larp.exe")).unwrap(),
            "LAYER-v1"
        );
        assert_eq!(
            fs::read_to_string(dest.bin.join("launch.ps1")).unwrap(),
            "launch v1\r\n"
        );
        assert!(dest.bin.join("configure.ps1").is_file());
        assert!(dest.bin.join("multiplayer.ps1").is_file());
        assert!(dest.play.join("configure.cmd").is_file());
        assert!(dest.play.join("series-x.cmd").is_file());
        assert!(dest.play.join("series-s.cmd").is_file());
        assert_eq!(
            fs::read_to_string(dest.root.join("Causeway.cmd")).unwrap(),
            "@echo causeway v1\r\n"
        );
        assert!(
            dest.play.join("data").is_dir()
                && dest.play.join("cache").is_dir()
                && dest.play.join("logs").is_dir()
        );
        assert!(!dest.play.join("data/seed.txt").exists());
        let marker = fs::read_to_string(dest.bin.join("payload.json")).unwrap();
        let v: serde_json::Value = serde_json::from_str(&marker).unwrap();
        assert_eq!(v["launcherVersion"], VERSION);
        assert_eq!(v["layerSha256"], sha256_hex(b"LAYER-v1"));
        assert_eq!(v["payloadSchema"], PAYLOAD_SCHEMA);
        assert_eq!(report.status, "installed");
        assert_eq!(report.line().as_deref(), Some("Game files installed."));
        assert_eq!(
            fs::read_to_string(dest.bin.join("larp.build")).unwrap(),
            format!("v29 {}", &sha256_hex(b"LAYER-v1")[..16])
        );
        cleanup(&root);
    }

    #[test]
    fn user_data_survives_a_current_payload() {
        let root = fresh("payload-keep");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        install_payload_from(&payload, &dest, VERSION).unwrap();
        write(&dest.play.join("data/save.txt"), "my save\n");
        write(&dest.play.join("cache/blob.bin"), "cache\n");
        write(&dest.play.join("game-dir.txt"), r"C:\somewhere\game");
        write(&dest.play.join("options.ini"), "user options\n");
        write(
            &dest.root.join("launcher/launcher.json"),
            "{\"user\":true}\n",
        );
        write(&dest.bin.join("launch.ps1"), "my own edits\n");
        let report = install_payload_from(&payload, &dest, VERSION).unwrap();
        assert_eq!((report.created, report.refreshed), (0, 0));
        assert_eq!(
            fs::read_to_string(dest.play.join("data/save.txt")).unwrap(),
            "my save\n"
        );
        assert_eq!(
            fs::read_to_string(dest.play.join("cache/blob.bin")).unwrap(),
            "cache\n"
        );
        assert_eq!(
            fs::read_to_string(dest.play.join("game-dir.txt")).unwrap(),
            r"C:\somewhere\game"
        );
        assert_eq!(
            fs::read_to_string(dest.play.join("options.ini")).unwrap(),
            "user options\n"
        );
        assert_eq!(
            fs::read_to_string(dest.root.join("launcher/launcher.json")).unwrap(),
            "{\"user\":true}\n"
        );
        assert_eq!(
            fs::read_to_string(dest.bin.join("launch.ps1")).unwrap(),
            "my own edits\n"
        );
        cleanup(&root);
    }

    #[test]
    fn v2_refreshes_a_v1_install_without_replacing_profiles_or_saves() {
        let root = fresh("v2-upgrade");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        install_payload_from(&payload, &dest, "1.4.36").unwrap();
        let user_files = [
            (dest.state.clone(), r#"{"profiles":[{"name":"quiet"}],"seriesS":true}"#),
            (dest.play.join("data/slot1/save.bin"), "saved progress"),
            (dest.play.join("options.ini"), "frame_rate = 40"),
            (dest.bin.join("mods/custom.ini"), "player preferences"),
        ];
        for (path, contents) in &user_files {
            write(path, contents);
        }
        write(&payload.join("play/bin/multiplayer.ps1"), "new helper");
        install_payload_from(&payload, &dest, "2.0.0").unwrap();
        assert_eq!(fs::read_to_string(dest.bin.join("multiplayer.ps1")).unwrap(), "new helper");
        // Neither a repair nor starting a leftover v1 executable should revert the new scripts.
        install_payload_from(&payload, &dest, "2.0.0").unwrap();
        write(&payload.join("play/bin/multiplayer.ps1"), "older helper");
        install_payload_from(&payload, &dest, "1.4.36").unwrap();
        assert_eq!(fs::read_to_string(dest.bin.join("multiplayer.ps1")).unwrap(), "new helper");
        for (path, contents) in user_files {
            assert_eq!(fs::read_to_string(path).unwrap(), contents);
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn a_newer_marker_refreshes_scripts_and_layer_but_keeps_user_data() {
        let root = fresh("payload-refresh");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        write(&dest.bin.join("larp.exe"), "LAYER-old");
        write(&dest.bin.join("launch.ps1"), "edited launch\n");
        write(
            &dest.bin.join("payload.json"),
            "{\"launcherVersion\":\"0.0.1\",\"layerSha256\":\"0000\"}",
        );
        write(&dest.play.join("data/save.txt"), "my save\n");
        write(&dest.play.join("options.ini"), "user options\n");
        write(&dest.root.join("launcher/launcher.json"), "{}\n");
        let report = install_payload_from(&payload, &dest, VERSION).unwrap();
        assert_eq!(report.status, "updated");
        assert!(report.layer_updated);
        assert!(!report.layer_installed);
        assert!(report.refreshed >= 2);
        assert_eq!(
            fs::read_to_string(dest.bin.join("larp.exe")).unwrap(),
            "LAYER-v1"
        );
        assert_eq!(
            fs::read_to_string(dest.bin.join("launch.ps1")).unwrap(),
            "launch v1\r\n"
        );
        assert_eq!(
            fs::read_to_string(dest.bin.join(format!("launch.ps1.bak-payload-{VERSION}"))).unwrap(),
            "edited launch\n"
        );
        assert_eq!(
            fs::read_to_string(dest.bin.join("larp.build")).unwrap(),
            format!("v29 {}", &sha256_hex(b"LAYER-v1")[..16])
        );
        assert_eq!(
            fs::read_to_string(dest.play.join("data/save.txt")).unwrap(),
            "my save\n"
        );
        assert_eq!(
            fs::read_to_string(dest.play.join("options.ini")).unwrap(),
            "user options\n"
        );
        assert_eq!(
            fs::read_to_string(dest.root.join("launcher/launcher.json")).unwrap(),
            "{}\n"
        );
        let marker = fs::read_to_string(dest.bin.join("payload.json")).unwrap();
        assert!(marker.contains(VERSION));
        cleanup(&root);
    }

    #[test]
    fn missing_or_incomplete_payload_is_an_error_and_copies_nothing() {
        let root = fresh("payload-invalid");
        let dest = Paths::at(root.join("dest"));
        assert!(install_payload_from(&root.join("nope"), &dest, VERSION).is_err());
        let empty = root.join("empty");
        fs::create_dir_all(&empty).unwrap();
        let err = install_payload_from(&empty, &dest, VERSION).unwrap_err();
        assert!(format!("{err:#}").contains("incomplete"));
        assert!(!dest.bin.join("larp.exe").exists());
        let partial = fake_payload(&root.join("src2"));
        fs::remove_file(partial.join("play/bin/larp.exe")).unwrap();
        assert!(install_payload_from(&partial, &dest, VERSION).is_err());
        assert!(!dest.bin.join("larp.exe").exists());
        cleanup(&root);
    }

    #[test]
    fn installing_twice_is_idempotent() {
        let root = fresh("payload-twice");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        install_payload_from(&payload, &dest, VERSION).unwrap();
        let marker = fs::read_to_string(dest.bin.join("payload.json")).unwrap();
        let second = install_payload_from(&payload, &dest, VERSION).unwrap();
        assert_eq!(second.status, "current");
        assert_eq!((second.created, second.refreshed), (0, 0));
        // a payload file deleted since is noticed and put back on the next reconcile
        fs::remove_file(dest.bin.join("multiplayer.ps1")).unwrap();
        assert!(any_payload_file_missing(&payload, &dest));
        let third = install_payload_from(&payload, &dest, VERSION).unwrap();
        assert_eq!(third.created, 1);
        assert!(dest.bin.join("multiplayer.ps1").is_file());
        assert!(!second.layer_installed && !second.layer_updated);
        assert_eq!(second.line(), None);
        assert_eq!(
            fs::read_to_string(dest.bin.join("payload.json")).unwrap(),
            marker
        );
        cleanup(&root);
    }

    #[test]
    fn an_older_payload_never_downgrades() {
        let root = fresh("payload-older");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        write(&dest.bin.join("larp.exe"), "LAYER-newer");
        write(&dest.bin.join("launch.ps1"), "newer launch\r\n");
        write(
            &dest.bin.join("payload.json"),
            "{\"launcherVersion\":\"9.9.10\",\"layerSha256\":\"abab\",\"payloadSchema\":1}",
        );
        write(&dest.play.join("data/save.txt"), "my save\n");
        // this payload (VERSION 9.9.9) is older than the marker's 9.9.10
        let report = install_payload_from(&payload, &dest, VERSION).unwrap();
        assert_eq!(report.status, "payload-older");
        assert_eq!((report.created, report.refreshed), (0, 0));
        assert!(!report.layer_installed && !report.layer_updated);
        assert_eq!(fs::read_to_string(dest.bin.join("larp.exe")).unwrap(), "LAYER-newer");
        assert_eq!(fs::read_to_string(dest.bin.join("launch.ps1")).unwrap(), "newer launch\r\n");
        assert_eq!(fs::read_to_string(dest.play.join("data/save.txt")).unwrap(), "my save\n");
        let marker = fs::read_to_string(dest.bin.join("payload.json")).unwrap();
        assert!(marker.contains("9.9.10"), "the newer marker stays: {marker}");
        assert!(report.line().is_some_and(|l| l.contains("not put back")));
        cleanup(&root);
    }

    #[test]
    fn a_reconcile_defers_while_the_game_runs() {
        let root = fresh("payload-deferred");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        let report = install_payload_from_with(&payload, &dest, VERSION, true, 1, Duration::from_millis(1)).unwrap();
        assert_eq!(report.status, "deferred-game-running");
        assert_eq!((report.created, report.refreshed), (0, 0));
        assert!(!dest.bin.join("larp.exe").exists());
        assert!(!dest.bin.join("payload.json").exists());
        cleanup(&root);
    }

    #[cfg(windows)]
    #[test]
    fn a_locked_layer_fails_and_the_old_layer_stays() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = fresh("payload-locked");
        let payload = fake_payload(&root.join("src"));
        let dest = Paths::at(root.join("dest"));
        write(&dest.bin.join("larp.exe"), "LAYER-old");
        write(
            &dest.bin.join("payload.json"),
            "{\"launcherVersion\":\"0.0.1\",\"layerSha256\":\"0000\"}",
        );
        let held = fs::OpenOptions::new().read(true).write(true).share_mode(0).open(dest.bin.join("larp.exe")).unwrap();
        let err = install_payload_from_with(&payload, &dest, VERSION, false, 2, Duration::from_millis(10)).unwrap_err();
        drop(held);
        assert!(format!("{err:#}").contains("untouched"), "{err:#}");
        assert_eq!(fs::read_to_string(dest.bin.join("larp.exe")).unwrap(), "LAYER-old");
        // no marker is written for a layer that did not land
        let marker = fs::read_to_string(dest.bin.join("payload.json")).unwrap();
        assert!(marker.contains("0.0.1"), "{marker}");
        // and with the lock gone the same reconcile lands
        let report = install_payload_from_with(&payload, &dest, VERSION, false, 2, Duration::from_millis(10)).unwrap();
        assert_eq!(report.status, "updated");
        assert_eq!(fs::read_to_string(dest.bin.join("larp.exe")).unwrap(), "LAYER-v1");
        cleanup(&root);
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(compare_versions("1.10.0", "1.9.9"), Ordering::Greater);
        assert_eq!(compare_versions("1.9.9", "1.10.0"), Ordering::Less);
        assert_eq!(compare_versions("2.0", "2.0.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.4.21", "1.4.21"), Ordering::Equal);
    }
}
