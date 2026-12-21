//! Export and import of the F10 menu's settings, to share them as one `.ini`
//! (larpcity `c4bdf63`).
//!
//! The file names every setting the menu has by its stable key, in two
//! sections: `[settings]` (the options of `settings.ini`) and `[menu]` (the
//! menu's own file). It is self-describing: `[larp-settings]` has a `format`
//! and a `version`.
//!
//! Nothing machine-specific goes in: no folder (the pipeline cache), no path,
//! no DLL, nothing that names a device, and no memory budget (its sensible
//! size is the card's). On import an unknown key is ignored, a value the
//! option does not take is skipped, and so is an excluded key or a value that
//! is a path, even if a hand-made file has them. Every value goes through the
//! same save path the menu's own changes use.
//!
//! The pure part (`render`, `parse`, `plan`) knows nothing of the running
//! game; `snapshot` reads the menu's state and `apply` puts a plan into it.
//!
//! Left out of this port: the community fork's `[controls]` section (its
//! `controls.ini`, profiles and rebinding, which this tree does not have) and
//! its start options (`panel_*`, `advisor`, ...), which this tree's options
//! table has no rows for.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use larp_game::settings::{SETTINGS, When};

use super::{Pick, State, look, menu, parse as parse_choice, save};

/// The columns a note has in the classic panel's one line.
const NOTE_COLUMNS: usize = 74;

/// The file the export writes, beside `settings.ini`.
pub(super) const FILE_NAME: &str = "larp-settings-export.ini";
/// The format's name and version, in `[larp-settings]`.
const FORMAT: &str = "larp-settings";
const VERSION: u32 = 1;
/// A file larger than this is not a settings file.
const MAX_BYTES: u64 = 1 << 20;

const HEADER: &str = "larp-settings";
const SETTINGS_SECTION: &str = "settings";
const MENU_SECTION: &str = "menu";

/// Keys that are never exported and never imported besides the layer's own
/// folders: the memory budgets, which depend on the machine's card and memory.
const EXCLUDED: &[&str] = &["stream_budget", "card_budget"];

/// Whether `key` is machine-specific: by name, or by looking like a folder,
/// a path, a library or a device.
pub(super) fn excluded(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    EXCLUDED.contains(&k.as_str())
        || k.ends_with("_dir")
        || k.ends_with("_id")
        || ["path", "folder", "dll", "device", "guid", "serial"].iter().any(|w| k.contains(w))
}

/// Whether `value` is a path (a drive, a UNC path or a slash).
fn looks_like_path(value: &str) -> bool {
    value.contains(":\\") || value.contains(":/") || value.starts_with("\\\\") || value.starts_with('/') || value.contains('\\')
}

/// One `key = value` of the export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) section: &'static str,
    pub(super) key: String,
    pub(super) value: String,
}

fn entry(section: &'static str, key: &str, value: impl Into<String>) -> Entry {
    Entry { section, key: key.to_owned(), value: value.into() }
}

/// What the F10 menu has now, as entries, every excluded key left out.
pub(super) fn snapshot(s: &State) -> Vec<Entry> {
    let mut out = Vec::new();
    for o in &s.opts {
        if !larp_game::settings::active(o.def) {
            continue;
        }
        let text = o.wanted.map_or("default", |i| o.def.choices[i].text);
        out.push(entry(SETTINGS_SECTION, o.def.key, text));
    }
    out.push(entry(MENU_SECTION, "style", if menu::classic(s) { "classic" } else { "new" }));
    out.push(entry(MENU_SECTION, "see", menu::see(s).to_string()));
    out.push(entry(MENU_SECTION, "text", look::text_name(s)));
    out.retain(|e| !excluded(&e.key));
    out
}

/// The export's text.
pub(super) fn render(entries: &[Entry]) -> String {
    let mut out = String::from(
        "; LarpCity settings export (F10 menu). Share this file and import it with\n\
         ; F10 > Import settings (the Picture page, or the Display tab in the new look).\n\
         ; Never in it: folders (pipeline cache), paths, DLLs, device names,\n\
         ; memory budgets. Unknown keys are ignored and invalid values skipped.\n\
         ; This tree's controls (controls.ini) are not part of it.\n\n",
    );
    out.push_str(&format!("[{HEADER}]\nformat = {FORMAT}\nversion = {VERSION}\n"));
    for section in [SETTINGS_SECTION, MENU_SECTION] {
        let mut any = false;
        for e in entries.iter().filter(|e| e.section == section) {
            if !any {
                out.push_str(&format!("\n[{section}]\n"));
                any = true;
            }
            out.push_str(&format!("{} = {}\n", e.key, e.value));
        }
    }
    out
}

/// A line of an import file: its number, section, key and value.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Line {
    pub(super) number: usize,
    pub(super) section: String,
    pub(super) key: String,
    pub(super) value: String,
}

/// The lines of an import file, or why it is not a settings file.
pub(super) fn parse(text: &str) -> Result<Vec<Line>, String> {
    let text = text.trim_start_matches('\u{feff}');
    let mut section = String::new();
    let mut lines = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let t = raw.split([';', '#']).next().unwrap_or("").trim();
        if t.is_empty() {
            continue;
        }
        if let Some(name) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            section = name.trim().to_ascii_lowercase();
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            lines.push(Line { number: i + 1, section: section.clone(), key: k.trim().to_ascii_lowercase(), value: v.trim().to_owned() });
        }
    }
    let header = |key: &str| lines.iter().rev().find(|l| l.section == HEADER && l.key == key).map(|l| l.value.as_str());
    let version = header("version")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|_| header("format").is_none_or(|f| f.eq_ignore_ascii_case(FORMAT)))
        .ok_or_else(|| "not a settings file made by the export (no [larp-settings] version)".to_owned())?;
    if version == 0 || version > VERSION {
        return Err(format!("version {version} is not one this build reads (it reads up to {VERSION})"));
    }
    Ok(lines)
}

/// A value of the menu's own file to set.
#[derive(Debug, PartialEq)]
pub(super) enum MenuSet {
    Style { classic: bool },
    See(u8),
    Text(&'static str),
}

/// What an import will do, checked: nothing here is applied yet.
#[derive(Default)]
pub(super) struct Plan {
    /// An option of `SETTINGS` (its index) and the pick.
    pub(super) settings: Vec<(usize, Pick)>,
    pub(super) menu: Vec<MenuSet>,
    /// Keys skipped and why.
    pub(super) skipped: Vec<(String, String)>,
    /// Keys the layer does not know (not a failure: a newer file's, say).
    pub(super) ignored: Vec<String>,
}

impl Plan {
    /// How many values the plan sets.
    #[cfg(test)]
    pub(super) fn count(&self) -> usize {
        self.settings.len() + self.menu.len()
    }
}

fn not_a_value(plan: &mut Plan, name: &str, value: &str, number: usize) {
    plan.skipped.push((name.to_owned(), format!("line {number}: `{value}` is not a value it takes")));
}

/// The lines with a key that comes again later left out: of a key written
/// twice (a hand-edited file) the last line counts, whatever the section's
/// kind, so a value is applied and counted once.
fn last_line_wins(lines: &[Line]) -> Vec<&Line> {
    let mut seen = std::collections::HashSet::new();
    let mut kept: Vec<&Line> = lines.iter().rev().filter(|l| seen.insert((l.section.as_str(), l.key.as_str()))).collect();
    kept.reverse();
    kept
}

/// Checks every line of an import file against what the menu has.
pub(super) fn plan(lines: &[Line]) -> Plan {
    let mut plan = Plan::default();
    for l in last_line_wins(lines) {
        if l.section == HEADER {
            continue;
        }
        let name = format!("{}.{}", l.section, l.key);
        if excluded(&l.key) {
            plan.skipped.push((name, "machine-specific, never imported".to_owned()));
            continue;
        }
        if looks_like_path(&l.value) {
            plan.skipped.push((name, "a path, never imported".to_owned()));
            continue;
        }
        let bad = |plan: &mut Plan| not_a_value(plan, &name, &l.value, l.number);
        match l.section.as_str() {
            SETTINGS_SECTION => match SETTINGS.iter().position(|d| d.key == l.key) {
                None => plan.ignored.push(name),
                Some(i) if !larp_game::settings::active(&SETTINGS[i]) => plan.ignored.push(name),
                Some(i) => match parse_choice(&SETTINGS[i], &l.value) {
                    Some(pick) => plan.settings.push((i, pick)),
                    None => bad(&mut plan),
                },
            },
            MENU_SECTION => match l.key.as_str() {
                "style" => match l.value.to_ascii_lowercase().as_str() {
                    "classic" => plan.menu.push(MenuSet::Style { classic: true }),
                    "new" => plan.menu.push(MenuSet::Style { classic: false }),
                    _ => bad(&mut plan),
                },
                "see" => match l.value.parse::<u8>().ok().filter(|v| menu::SEES.contains(v)) {
                    Some(v) => plan.menu.push(MenuSet::See(v)),
                    None => bad(&mut plan),
                },
                "text" => match look::text_names().into_iter().find(|t| t.eq_ignore_ascii_case(&l.value)) {
                    Some(t) => plan.menu.push(MenuSet::Text(t)),
                    None => bad(&mut plan),
                },
                _ => plan.ignored.push(name),
            },
            _ => plan.ignored.push(name),
        }
    }
    plan
}

/// The result of an import, for the menu's note and the log.
pub(super) struct Outcome {
    pub(super) applied: usize,
    pub(super) skipped: Vec<(String, String)>,
    pub(super) ignored: usize,
    /// Something waits for the next start.
    pub(super) restart: bool,
}

impl Outcome {
    pub(super) fn note(&self) -> String {
        let mut note = phrase_with(
            "share.imported",
            "Imported: {0} applied, {1} skipped, {2} ignored.",
            &[&self.applied, &self.skipped.len(), &self.ignored],
        );
        if self.restart {
            note.push(' ');
            note.push_str(phrase("share.restart", "Some need a restart."));
        }
        note
    }
}

/// Puts a checked plan into the menu: every value through the menu's own
/// way of changing it (so it is saved where the menu saves it).
pub(super) fn apply(s: &mut State, mut plan: Plan) -> Outcome {
    let mut applied = 0;
    let mut restart = false;
    for (i, pick) in std::mem::take(&mut plan.settings) {
        let key = SETTINGS[i].key;
        if let Some(var) = super::env_var(s.opts[i].def).filter(|_| s.opts[i].env.is_some()) {
            plan.skipped.push((format!("{SETTINGS_SECTION}.{key}"), format!("fixed by {var} in the environment")));
            continue;
        }
        if s.opts[i].wanted != pick && matches!(s.opts[i].when(s.live), When::Start(_)) {
            restart = true;
        }
        menu::change(s, i, pick);
        applied += 1;
    }
    for set in std::mem::take(&mut plan.menu) {
        match set {
            MenuSet::Style { classic } => {
                if menu::classic(s) != classic {
                    menu::switch_style(s);
                }
            }
            MenuSet::See(v) => menu::set_see(s, v),
            MenuSet::Text(name) => menu::set_value(s, "text", (name != look::text_names()[0]).then_some(name)),
        }
        applied += 1;
    }
    for (key, why) in &plan.skipped {
        println!("settings       import: skipped {key}: {why}");
    }
    for key in &plan.ignored {
        println!("settings       import: ignored unknown key {key}");
    }
    Outcome { applied, skipped: plan.skipped, ignored: plan.ignored.len(), restart }
}

/// Reads `path` as an export and applies it; the note says what happened.
pub(super) fn import_file(s: &mut State, path: &Path) -> String {
    let result = (|| -> Result<Outcome, String> {
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if meta.len() > MAX_BYTES {
            return Err("the file is too large to be a settings file".to_owned());
        }
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&bytes);
        let lines = parse(&text)?;
        Ok(apply(s, plan(&lines)))
    })();
    match result {
        Ok(outcome) => {
            println!(
                "settings       import: {}: {} applied, {} skipped, {} ignored{}",
                path.display(),
                outcome.applied,
                outcome.skipped.len(),
                outcome.ignored,
                if outcome.restart { ", some at the next start" } else { "" }
            );
            outcome.note()
        }
        Err(e) => {
            println!("settings       import: {} not imported ({e})", path.display());
            phrase_with("share.import_failed", "Not imported: {0}", &[&e])
        }
    }
}

/// `path` as an absolute path Explorer and the Shell take: made absolute
/// against the working folder (an empty one is the working folder itself),
/// slashes and `..` as the OS normalises them, and without the `\\?\` prefix.
pub(super) fn absolute_clean(path: &Path) -> PathBuf {
    let path = if path.as_os_str().is_empty() { Path::new(".") } else { path };
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    PathBuf::from(strip_verbatim(&abs.to_string_lossy()))
}

/// `text` without a verbatim prefix: `\\?\C:\x` is `C:\x`, `\\?\UNC\h\s` is `\\h\s`.
fn strip_verbatim(text: &str) -> String {
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        text.to_owned()
    }
}

/// `text` in at most `width` columns, its end kept (`...` before it).
fn shorten_tail(text: &str, width: usize) -> String {
    let n = text.chars().count();
    if n <= width {
        return text.to_owned();
    }
    let keep = width.saturating_sub(3);
    let tail: String = text.chars().skip(n - keep).collect();
    format!("...{tail}")
}

/// Where the export is written: beside `settings.ini`.
pub(super) fn export_path(s: &State) -> PathBuf {
    s.path.with_file_name(FILE_NAME)
}

/// Writes the export and shows it in Explorer; the note says where.
pub(super) fn export(s: &State) -> String {
    let entries = snapshot(s);
    let path = export_path(s);
    match save(&path, &render(&entries)) {
        Ok(()) => {
            let full = absolute_clean(&path);
            println!("settings       export: {} values written to {}", entries.len(), full.display());
            show_in_explorer(&full);
            // One line of the classic panel (74 columns): the path's end if it does not fit.
            let room = NOTE_COLUMNS.saturating_sub(larp_core::i18n::display_width(&phrase_with("share.exported", "Exported {0} settings to {1}", &[&entries.len(), &""])));
            phrase_with("share.exported", "Exported {0} settings to {1}", &[&entries.len(), &shorten_tail(&full.to_string_lossy(), room)])
        }
        Err(e) => {
            println!("settings       export: {} not written ({e})", path.display());
            phrase_with("share.export_failed", "Export failed: {0}", &[&e])
        }
    }
}

/// Selects `file` in Explorer, from a thread of its own (nothing waits).
#[cfg(windows)]
fn show_in_explorer(file: &Path) {
    use std::os::windows::process::CommandExt;
    let arg = format!("/select,\"{}\"", file.display());
    let _ = std::thread::Builder::new().name("larp-show-export".into()).spawn(move || {
        // Explorer's exit code is 1 on success: only a failure to start counts.
        if let Err(e) = std::process::Command::new("explorer.exe").raw_arg(arg).spawn() {
            tracing::warn!("settings: explorer.exe did not open the export ({e})");
        }
    });
}

#[cfg(not(windows))]
fn show_in_explorer(_file: &Path) {}

// ------------------------------------------------------------- the texts

/// `key`'s text in this tree's catalogs, or `english`: the export's own keys
/// (`share.*`, `look.share.*`) are newer than `locales/`, which this port may
/// not write, so each message carries the English it shows until they are
/// added there.
pub(super) fn phrase(key: &str, english: &'static str) -> &'static str {
    larp_core::i18n::lookup(key).unwrap_or(english)
}

/// [`phrase`] with its `{0}`, `{1}` ... filled in, as
/// [`larp_core::i18n::format`] fills them.
pub(super) fn phrase_with(key: &str, english: &'static str, args: &[&dyn std::fmt::Display]) -> String {
    match larp_core::i18n::lookup(key) {
        Some(_) => larp_core::i18n::format(key, args),
        None => fill(english, args),
    }
}

/// `template` with its `{n}` placeholders filled from `args`.
fn fill(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        if let Some((index, tail)) = after.split_once('}')
            && let Ok(index) = index.parse::<usize>()
            && let Some(value) = args.get(index)
        {
            let _ = write!(out, "{value}");
            rest = tail;
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

// ------------------------------------------------------------------ dialog

/// The open-file dialog's state: it runs on a thread of its own, so that the
/// title's and the renderer's threads never wait for it.
#[derive(Default)]
enum Dialog {
    #[default]
    Idle,
    Running,
    /// The file chosen, none if cancelled, or why not.
    Done(Result<Option<PathBuf>, String>),
}

static DIALOG: Mutex<Dialog> = Mutex::new(Dialog::Idle);

fn dialog() -> std::sync::MutexGuard<'static, Dialog> {
    DIALOG.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the dialog is open. The menu takes all input meanwhile.
pub(super) fn picking() -> bool {
    matches!(*dialog(), Dialog::Running)
}

/// The dialog's result, once, if it has ended.
pub(super) fn take_picked() -> Option<Result<Option<PathBuf>, String>> {
    let mut state = dialog();
    if matches!(*state, Dialog::Done(_)) {
        match std::mem::take(&mut *state) {
            Dialog::Done(result) => Some(result),
            _ => None,
        }
    } else {
        None
    }
}

/// Opens the dialog (in `start`'s folder) on its own thread. False if a
/// dialog is open already or the thread cannot start.
pub(super) fn start_picker(start: Option<PathBuf>) -> bool {
    {
        let mut state = dialog();
        if !matches!(*state, Dialog::Idle) {
            return false;
        }
        *state = Dialog::Running;
    }
    let owner = game_window();
    let spawned = std::thread::Builder::new().name("larp-import-dialog".into()).spawn(move || {
        let result = std::panic::catch_unwind(|| pick_file(owner, start.as_deref()))
            .unwrap_or_else(|_| Err("the file dialog failed".to_owned()));
        *dialog() = Dialog::Done(result);
    });
    if spawned.is_err() {
        *dialog() = Dialog::Idle;
        return false;
    }
    true
}

/// The window the dialog belongs to: the foreground window if it is ours (the
/// menu was just used in it), else none.
#[cfg(windows)]
fn game_window() -> isize {
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: plain queries; the handle is only passed on.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return 0;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == GetCurrentProcessId() { hwnd as isize } else { 0 }
    }
}

#[cfg(not(windows))]
fn game_window() -> isize {
    0
}

/// The native open-file dialog (`IFileOpenDialog`): the `.ini` chosen, none
/// if cancelled.
#[cfg(windows)]
fn pick_file(owner: isize, start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FileOpenDialog, IFileOpenDialog, IShellItem,
        SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
    };
    use windows::core::{HRESULT, PCWSTR, w};

    const ERROR_CANCELLED: u32 = 1223;
    // SAFETY: COM on a thread of its own, initialised and uninitialised here;
    // every interface is released before `CoUninitialize`.
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if init.is_err() {
            return Err(format!("COM did not start ({init:?})"));
        }
        let result = (|| -> windows::core::Result<Option<PathBuf>> {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let options = dialog.GetOptions()?;
            dialog.SetOptions(options | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR)?;
            dialog.SetTitle(w!("Import F10 settings (.ini)"))?;
            let types = [
                COMDLG_FILTERSPEC { pszName: w!("Settings (*.ini)"), pszSpec: w!("*.ini") },
                COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
            ];
            dialog.SetFileTypes(&types)?;
            if let Some(start) = start {
                let wide: Vec<u16> = start.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
                if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(wide.as_ptr()), None) {
                    let _ = dialog.SetFolder(&item);
                }
            }
            let parent = (owner != 0).then(|| HWND(owner as *mut core::ffi::c_void));
            if let Err(e) = dialog.Show(parent) {
                if e.code() == HRESULT::from_win32(ERROR_CANCELLED) {
                    return Ok(None);
                }
                return Err(e);
            }
            let item = dialog.GetResult()?;
            let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = PathBuf::from(OsString::from_wide(name.as_wide()));
            CoTaskMemFree(Some(name.0 as *const core::ffi::c_void));
            Ok(Some(path))
        })();
        CoUninitialize();
        result.map_err(|e| e.to_string())
    }
}

#[cfg(not(windows))]
fn pick_file(_owner: isize, _start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    Err("no file dialog on this host".to_owned())
}

/// What the file dialog gave: imported, or why not.
pub(super) fn finish_pick(s: &mut State, result: Result<Option<PathBuf>, String>) -> String {
    match result {
        Ok(None) => phrase("share.cancelled", "Import cancelled.").to_owned(),
        Err(e) => phrase_with("share.dialog_failed", "The file dialog failed ({0}).", &[&e]),
        Ok(Some(path)) => import_file(s, &path),
    }
}

/// Starts the import's dialog; the note says what to do or why not.
pub(super) fn start_import(s: &State) -> String {
    // The dialog's start folder must be absolute (`SHCreateItemFromParsingName`);
    // a bare `settings.ini` has the working folder.
    let start = Some(absolute_clean(s.path.parent().unwrap_or(Path::new(""))));
    if start_picker(start) {
        phrase("share.choose", "Choose the exported .ini in the Windows dialog (it may need the mouse).").to_owned()
    } else {
        phrase("share.dialog_busy", "A file dialog is already open.").to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<Entry> {
        vec![
            entry(SETTINGS_SECTION, "gamma", "default"),
            entry(SETTINGS_SECTION, "upscaler", "default"),
            entry(MENU_SECTION, "style", "new"),
            entry(MENU_SECTION, "see", "30"),
            entry(MENU_SECTION, "text", "large"),
        ]
    }

    #[test]
    fn what_is_exported_is_imported_as_it_was() {
        let text = render(&entries());
        assert!(text.contains("[larp-settings]\nformat = larp-settings\nversion = 1"), "{text}");
        let plan = plan(&parse(&text).expect("our own export parses"));
        assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
        assert!(plan.ignored.is_empty(), "{:?}", plan.ignored);
        let keys: Vec<&str> = plan.settings.iter().map(|&(i, _)| SETTINGS[i].key).collect();
        assert_eq!(keys, ["gamma", "upscaler"]);
        assert!(plan.settings.iter().all(|&(_, pick)| pick.is_none()), "default stays default");
        assert_eq!(plan.menu, [MenuSet::Style { classic: false }, MenuSet::See(30), MenuSet::Text("large")]);
        assert_eq!(plan.count(), 2 + 3);
    }

    #[test]
    fn a_choice_of_every_option_round_trips() {
        // Each option's every value, as the export would write it.
        for def in SETTINGS.iter().filter(|d| larp_game::settings::active(d)) {
            let mut texts = vec!["default"];
            texts.extend(def.choices.iter().map(|c| c.text));
            for (n, text) in texts.iter().enumerate() {
                let file = render(&[entry(SETTINGS_SECTION, def.key, *text)]);
                let plan = plan(&parse(&file).unwrap());
                assert!(plan.skipped.is_empty(), "{} = {text}: {:?}", def.key, plan.skipped);
                let (i, pick) = plan.settings[0];
                assert_eq!(SETTINGS[i].key, def.key);
                // A choice named `default` (the `graphics` option's first)
                // reads back as the option's default, as `parse` takes it.
                let want = if text.eq_ignore_ascii_case("default") { None } else { n.checked_sub(1) };
                assert_eq!(pick, want, "{} = {text}", def.key);
            }
        }
    }

    #[test]
    fn unknown_keys_are_ignored_and_invalid_values_are_skipped() {
        let text = "[larp-settings]\nversion = 1\n[settings]\nno_such_option = 3\ngamma = banana\nupscaler = default\n\
                    [menu]\nsee = 33\nstyle = sideways\nfuture_thing = 1\n[extras]\nx = 1\n";
        let plan = plan(&parse(text).unwrap());
        assert_eq!(plan.settings.len(), 1);
        assert_eq!(SETTINGS[plan.settings[0].0].key, "upscaler");
        assert!(plan.menu.is_empty());
        let skipped: Vec<&str> = plan.skipped.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(skipped, ["settings.gamma", "menu.see", "menu.style"]);
        assert_eq!(plan.ignored, ["settings.no_such_option", "menu.future_thing", "extras.x"]);
        assert_eq!(plan.count(), 1);
    }

    #[test]
    fn machine_specific_keys_and_paths_are_never_imported() {
        let text = "[larp-settings]\nversion = 1\n[layer]\nkeep_graphics_pipelines = 1\npipeline_cache_dir = E:\\pso\n\
                    [settings]\npipeline_cache_dir = default\ngamma = D:\\x\n[menu]\nstream_budget = 4000\ncard_budget = 8192\n\
                    dlss_dll_path = C:\\a.dll\nstyle = /etc/passwd\n";
        let plan = plan(&parse(text).unwrap());
        assert_eq!(plan.count(), 0);
        // Seven keys are skipped for what they are; the unknown section's key
        // `layer.keep_graphics_pipelines` is only unknown here.
        assert_eq!(plan.skipped.len(), 7, "{:?}", plan.skipped);
        assert_eq!(plan.ignored, ["layer.keep_graphics_pipelines"]);
    }

    #[test]
    fn the_export_never_has_a_machine_specific_key() {
        for key in EXCLUDED {
            assert!(excluded(key), "{key}");
        }
        for def in SETTINGS.iter() {
            assert!(!excluded(def.key), "{} would never be exported", def.key);
        }
        // The text of a render has no path or excluded key whatever goes in:
        // `snapshot` filters, and a path never passes `plan` either.
        let mut e = entries();
        e.push(entry(SETTINGS_SECTION, "pipeline_cache_dir", "default"));
        e.push(entry(MENU_SECTION, "card_budget", "8192"));
        e.retain(|x| !excluded(&x.key));
        // The header's comment names what is left out; only the values count.
        let text: String = render(&e).lines().filter(|l| !l.starts_with(';')).collect::<Vec<_>>().join("\n");
        for bad in ["pipeline_cache_dir", "keep_graphics_pipelines", "stream_budget", "card_budget", ":\\", "dll"] {
            assert!(!text.to_ascii_lowercase().contains(bad), "{bad} in {text}");
        }
    }

    #[test]
    fn a_file_that_is_not_an_export_is_refused() {
        assert!(parse("gamma = default\n").is_err());
        assert!(parse("[larp-settings]\nversion = 0\n").is_err());
        assert!(parse("[larp-settings]\nversion = 2\n").is_err());
        assert!(parse("[larp-settings]\nformat = something-else\nversion = 1\n").is_err());
        assert!(parse("[larp-settings]\nversion = x\n").is_err());
        assert!(parse("\u{feff}[LARP-SETTINGS]\nVersion = 1\n").is_ok());
        assert!(parse("[larp-settings]\nversion = 1 ; ours\n").is_ok());
    }

    /// Import into a state in a scratch folder: the settings file is the
    /// menu's own file, written the way a change in the menu writes it.
    #[test]
    fn an_import_changes_options_through_the_menus_own_save() {
        let dir = std::env::temp_dir().join(format!("larp-share-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let path = dir.join("settings.ini");
        let mut s = State {
            path: path.clone(),
            file: super::super::file::File::parse(&super::super::file::default_text()),
            opts: SETTINGS
                .iter()
                .map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: Default::default(),
            manager: None,
            live: false,
            applied: false,
        };
        let gamma = SETTINGS.iter().position(|d| d.key == "gamma").unwrap();
        let choice = SETTINGS[gamma].choices[0].text;
        let text = format!(
            "[larp-settings]\nversion = 1\n[settings]\ngamma = {choice}\nbogus = 1\nresolution = D:\\x\n[menu]\nsee = 50\n"
        );
        let outcome = apply(&mut s, plan(&parse(&text).unwrap()));
        let saved = std::fs::read_to_string(&path).unwrap_or_default();
        let menu_file = std::fs::read_to_string(dir.join("menu_style.ini")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((outcome.applied, outcome.skipped.len(), outcome.ignored), (2, 1, 1));
        assert_eq!(s.opts[gamma].wanted, Some(0));
        assert!(saved.contains(&format!("gamma = {choice}")), "{saved}");
        assert_eq!(menu_file, "see = 50\n");
    }

    #[test]
    fn a_key_written_twice_counts_once_and_the_last_line_wins() {
        let def = &SETTINGS[0];
        let first = def.choices[0].text;
        let text = format!(
            "[larp-settings]\nversion = 1\n[settings]\n{k} = default\n{k} = {first}\n\
             [menu]\nsee = 10\nsee = 40\n",
            k = def.key
        );
        let planned = plan(&parse(&text).unwrap());
        assert!(planned.skipped.is_empty() && planned.ignored.is_empty(), "{:?}", planned.skipped);
        assert_eq!(planned.settings.len(), 1);
        assert_eq!(planned.settings[0].1, Some(0), "the second line's choice");
        assert_eq!(planned.menu, [MenuSet::See(40)]);
        assert_eq!(planned.count(), 2);
        // A later bad line is the one that counts: the earlier good value is not applied.
        let text = "[larp-settings]\nversion = 1\n[menu]\nsee = 40\nsee = banana\n";
        let later = plan(&parse(text).unwrap());
        assert!(later.menu.is_empty());
        assert_eq!(later.skipped.len(), 1);
    }

    /// An option the title takes only at its start (the output size) is
    /// applied to the file and waits for the next start: the note says so.
    #[test]
    fn a_start_only_option_asks_for_a_restart() {
        let dir = std::env::temp_dir().join(format!("larp-share-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        let path = dir.join("settings.ini");
        let mut s = State {
            path: path.clone(),
            file: super::super::file::File::parse(&super::super::file::default_text()),
            opts: SETTINGS
                .iter()
                .map(|def| super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
                .collect(),
            menu: Default::default(),
            manager: None,
            live: false,
            applied: false,
        };
        let size = SETTINGS.iter().find(|d| d.key == "resolution").expect("resolution option").choices[0].text;
        let text = format!("[larp-settings]\nversion = 1\n[settings]\nresolution = {size}\n");
        let outcome = apply(&mut s, plan(&parse(&text).unwrap()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(outcome.restart, "the output size waits for the next start");
        assert_eq!(outcome.applied, 1);
        assert!(outcome.note().contains(super::phrase("share.restart", "Some need a restart.")));
    }

    #[test]
    fn paths_are_made_absolute_and_clean() {
        assert_eq!(strip_verbatim(r"\\?\C:\Games\larp\settings.ini"), r"C:\Games\larp\settings.ini");
        assert_eq!(strip_verbatim(r"\\?\UNC\host\share\x.ini"), r"\\host\share\x.ini");
        assert_eq!(strip_verbatim(r"D:\plain.ini"), r"D:\plain.ini");
        // `settings.ini` has no folder: its parent is empty, which is the working folder.
        let cwd = std::env::current_dir().unwrap();
        let bare = Path::new("settings.ini");
        assert_eq!(bare.parent(), Some(Path::new("")));
        assert_eq!(absolute_clean(bare.parent().unwrap()), absolute_clean(&cwd));
        let rel = absolute_clean(Path::new(r"sub\..\larp-settings-export.ini"));
        assert!(rel.is_absolute(), "{rel:?}");
        assert_eq!(rel, absolute_clean(&cwd).join("larp-settings-export.ini"));
        assert!(!rel.to_string_lossy().starts_with(r"\\?\"));
        #[cfg(windows)]
        {
            let slashes = absolute_clean(Path::new("C:/Games/larp/settings.ini"));
            assert_eq!(slashes, Path::new(r"C:\Games\larp\settings.ini"));
        }
    }

    #[test]
    fn a_long_path_keeps_its_end_in_the_note() {
        assert_eq!(shorten_tail("short", 10), "short");
        let s = shorten_tail(r"C:\Users\someone\AppData\Local\Game\larp-settings-export.ini", 30);
        assert_eq!(s.chars().count(), 30);
        assert!(s.starts_with("...") && s.ends_with("larp-settings-export.ini"), "{s}");
    }

    /// A message with no key in `locales/` yet: its English, its `{n}`s filled.
    #[test]
    fn the_english_fallback_fills_its_placeholders() {
        assert_eq!(fill("Imported: {0} applied, {1} skipped.", &[&3, &1]), "Imported: 3 applied, 1 skipped.");
        assert_eq!(fill("no placeholders", &[]), "no placeholders");
        assert_eq!(fill("a {9} b {0}", &[&1]), "a {9} b 1");
    }
}
