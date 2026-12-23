//! Where the user's files live: each from its environment variable, else
//! the default.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::policy::ensure_outside_repo;

/// The stream pager's automatic lower bound. A suggested memory preset
/// should not force a smaller pool than the layer can keep supplied.
pub const STREAM_FLOOR_MIB: u64 = 2400;

#[derive(Debug, Default, Clone)]
pub struct Config {
    /// The user's dump of the title (`LARP_GAME_DIR`).
    pub game_dir: Option<PathBuf>,
    /// Root for all derived data (`LARP_CACHE_DIR`). Always outside the
    /// repository.
    pub cache_dir: PathBuf,
    /// What titles write and must keep, persistent local storage
    /// (`LARP_DATA_DIR`). Never inside the cache, which may be deleted at
    /// any time.
    pub data_dir: PathBuf,
}

impl Config {
    /// Loads configuration from the environment.
    pub fn load() -> Result<Self> {
        let cache_dir = env_path("LARP_CACHE_DIR").map_or_else(|| default_dir("cache"), Ok)?;
        let data_dir = env_path("LARP_DATA_DIR").map_or_else(|| default_dir("data"), Ok)?;
        Ok(Config { game_dir: env_path("LARP_GAME_DIR"), cache_dir, data_dir })
    }

    /// Returns `<cache>/<sub>`, creating it, after checking that it is outside the source tree.
    pub fn cache_subdir(&self, sub: &str) -> Result<PathBuf> {
        subdir(&self.cache_dir, sub)
    }

    /// Returns `<data>/<sub>`, creating it, after checking that it is outside the source tree.
    pub fn data_subdir(&self, sub: &str) -> Result<PathBuf> {
        subdir(&self.data_dir, sub)
    }
}

fn subdir(root: &Path, sub: &str) -> Result<PathBuf> {
    let dir = root.join(sub);
    ensure_outside_repo(&dir)?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

#[cfg(target_os = "macos")]
fn default_dir(name: &str) -> Result<PathBuf> {
    let home = env_path("HOME").filter(|p| p.is_absolute())
        .context("cannot determine a home directory, set LARP_CACHE_DIR and LARP_DATA_DIR")?;
    let dirs = MacDirs::new(&home);
    Ok(if name == "cache" { dirs.cache } else { dirs.data })
}

/// Shared defaults for the native CLI and the Mac launcher. The launcher
/// keeps its settings outside both the game's data and the disposable cache.
#[cfg(any(unix, test))]
pub struct MacDirs {
    pub support: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
}

#[cfg(any(unix, test))]
impl MacDirs {
    pub fn new(home: &Path) -> Self {
        let library = home.join("Library");
        let support = library.join("Application Support/Causeway");
        Self {
            data: support.join("data"),
            support,
            cache: library.join("Caches/Causeway/cache"),
            logs: library.join("Logs/Causeway"),
        }
    }
}

#[cfg(not(target_os = "macos"))]
/// `%LOCALAPPDATA%/larp/<name>` (elsewhere the XDG or home cache).
fn default_dir(name: &str) -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CACHE_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .context("cannot determine a user directory; set LARP_CACHE_DIR and LARP_DATA_DIR")?;
    Ok(base.join("larp").join(name))
}

/// `LARP_FOLDER_UNQUOTE` (default on, `0`/`off` = a folder variable is taken as
/// it stands, only empty meaning unset).
fn unquote_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch_on("LARP_FOLDER_UNQUOTE"))
}

/// `value` with the spaces and quotes cmd keeps (`set LARP_CACHE_DIR="D:\my
/// cache"`) taken off.
fn unquoted(value: &str) -> &str {
    value.trim().trim_matches('"').trim()
}

/// An environment value as a path: surrounding spaces and quotes go; a value
/// that is no Unicode is taken as it is. Empty after that, as unset.
pub fn env_path_value(v: &OsStr) -> Option<PathBuf> {
    if !unquote_on() {
        return if v.is_empty() { None } else { Some(PathBuf::from(v)) };
    }
    let v = v.to_str().map_or(v, |s| OsStr::new(unquoted(s)));
    if v.is_empty() { None } else { Some(PathBuf::from(v)) }
}

/// The path variable `name` as [`Config::load`] reads it: `None` when unset or
/// empty once its spaces and quotes are gone. Source: larpcity c2ee263
/// and dde8d86 (BeegSchmooze).
pub fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).and_then(|v| env_path_value(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_persistent_files_are_outside_the_disposable_cache() {
        let home = Path::new("Home with spaces");
        let dirs = MacDirs::new(home);
        assert_eq!(dirs.data, home.join("Library/Application Support/Causeway/data"));
        assert_eq!(dirs.cache, home.join("Library/Caches/Causeway/cache"));
    }

    #[test]
    fn quotes_and_spaces_come_off_a_folder_value() {
        assert_eq!(unquoted(r#" "D:\my cache" "#), r"D:\my cache");
        assert_eq!(unquoted(r"D:\plain"), r"D:\plain");
        assert_eq!(unquoted(r#""""#), "");
    }
}
