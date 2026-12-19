//! Where IcyTerm keeps its files - changeable by the user.
//!
//! By default everything lives in the platform config folder (on Windows
//! `%APPDATA%\GitHub\icy_term\config`).  Any of the folders can be moved, in this order
//! of priority (the first one that sets a value wins):
//!
//! 1. command line: `--config-dir`, `--cache-dir`, `--log-dir` (and the older `--config FILE`,
//!    `--phonebook FILE` for single files)
//! 2. environment: `ICY_TERM_CONFIG_DIR`, `ICY_TERM_CACHE_DIR`, `ICY_TERM_LOG_DIR`
//! 3. `paths.toml` next to the icy_term executable (portable installs)
//! 4. `paths.toml` in the default config folder (what Settings → Paths writes)
//!
//! `paths.toml`:
//! ```toml
//! config_dir = 'D:\apps\icyterm\config'   # options.toml + phonebook.toml
//! cache_dir  = 'cache'                    # relative = relative to this file's folder
//! log_dir    = 'D:\apps\icyterm\logs'
//! options_file   = '...\options.toml'     # optional, single-file overrides
//! phonebook_file = '...\phonebook.toml'
//! ```

use std::{
    path::{Path, PathBuf},
    sync::OnceLock,
};

use serde::{Deserialize, Serialize};

pub const PATHS_FILE: &str = "paths.toml";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PathsFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_dir: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phonebook_file: Option<String>,
}

#[derive(Debug, Default, Clone)]
struct Overrides {
    config_dir: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    log_dir: Option<PathBuf>,
}

static CLI: OnceLock<Overrides> = OnceLock::new();
static RESOLVED: OnceLock<Resolved> = OnceLock::new();

#[derive(Debug, Clone)]
struct Resolved {
    config_dir: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    log_dir: Option<PathBuf>,
    options_file: Option<PathBuf>,
    phonebook_file: Option<PathBuf>,
    /// Which paths.toml was used, if any.
    source: Option<PathBuf>,
}

/// Set from the command line before anything else asks for a path.
pub fn set_command_line(config_dir: Option<PathBuf>, cache_dir: Option<PathBuf>, log_dir: Option<PathBuf>) {
    let _ = CLI.set(Overrides {
        config_dir,
        cache_dir,
        log_dir,
    });
}

/// The platform default config folder (what IcyTerm always used).
#[must_use]
pub fn default_config_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "GitHub", "icy_term").map(|dirs| dirs.config_dir().to_path_buf())
}

#[must_use]
pub fn default_cache_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("com", "GitHub", "icy_term").map(|dirs| dirs.cache_dir().to_path_buf())
}

/// `paths.toml` next to the executable.
#[must_use]
pub fn portable_paths_file() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join(PATHS_FILE)))
}

/// `paths.toml` in the default config folder.
#[must_use]
pub fn default_paths_file() -> Option<PathBuf> {
    default_config_dir().map(|dir| dir.join(PATHS_FILE))
}

/// Expands `%VAR%` / `$VAR` / `${VAR}` / leading `~` and makes relative paths relative to `base`.
#[must_use]
pub fn expand(value: &str, base: Option<&Path>) -> PathBuf {
    let mut out = String::new();
    let chars: Vec<char> = value.trim().chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '%' {
            if let Some(end) = chars[i + 1..].iter().position(|&ch| ch == '%') {
                let name: String = chars[i + 1..i + 1 + end].iter().collect();
                if !name.is_empty() {
                    if let Ok(v) = std::env::var(&name) {
                        out.push_str(&v);
                        i += end + 2;
                        continue;
                    }
                }
            }
        } else if c == '$' {
            let (name, skip) = if chars.get(i + 1) == Some(&'{') {
                let end = chars[i + 2..].iter().position(|&ch| ch == '}');
                match end {
                    Some(end) => (chars[i + 2..i + 2 + end].iter().collect::<String>(), end + 3),
                    None => (String::new(), 0),
                }
            } else {
                let len = chars[i + 1..].iter().take_while(|ch| ch.is_ascii_alphanumeric() || **ch == '_').count();
                (chars[i + 1..i + 1 + len].iter().collect::<String>(), len + 1)
            };
            if !name.is_empty() {
                if let Ok(v) = std::env::var(&name) {
                    out.push_str(&v);
                    i += skip;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    if out == "~" || out.starts_with("~/") || out.starts_with("~\\") {
        if let Some(home) = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf()) {
            out = format!("{}{}", home.display(), &out[1..]);
        }
    }
    let path = PathBuf::from(out);
    match base {
        Some(base) if path.is_relative() => base.join(path),
        _ => path,
    }
}

/// Reads a `paths.toml`.  A file that can't be read or parsed is logged and ignored.
#[must_use]
pub fn read_paths_file(path: &Path) -> Option<PathsFile> {
    let text = std::fs::read_to_string(path).ok()?;
    match toml::from_str::<PathsFile>(&text) {
        Ok(file) => Some(file),
        Err(err) => {
            log::error!("Ignoring {}: {err}", path.display());
            None
        }
    }
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty()).map(|v| expand(&v, None))
}

fn resolve() -> Resolved {
    let cli = CLI.get().cloned().unwrap_or_default();
    let mut file = None;
    let mut source = None;
    for candidate in [portable_paths_file(), default_paths_file()].into_iter().flatten() {
        if candidate.is_file() {
            if let Some(parsed) = read_paths_file(&candidate) {
                file = Some(parsed);
                source = Some(candidate);
                break;
            }
        }
    }
    let file = file.unwrap_or_default();
    let base = source.as_ref().and_then(|p| p.parent().map(Path::to_path_buf));
    let from_file = |v: &Option<String>| v.as_ref().filter(|s| !s.trim().is_empty()).map(|s| expand(s, base.as_deref()));

    let config_dir = cli
        .config_dir
        .or_else(|| env_dir("ICY_TERM_CONFIG_DIR"))
        .or_else(|| from_file(&file.config_dir))
        .or_else(default_config_dir);
    let moved = config_dir != default_config_dir();
    let cache_dir = cli
        .cache_dir
        .or_else(|| env_dir("ICY_TERM_CACHE_DIR"))
        .or_else(|| from_file(&file.cache_dir))
        // a moved config folder takes its cache with it unless told otherwise
        .or_else(|| if moved { config_dir.as_ref().map(|d| d.join("cache")) } else { None });
    let log_dir = cli
        .log_dir
        .or_else(|| env_dir("ICY_TERM_LOG_DIR"))
        .or_else(|| from_file(&file.log_dir))
        .or_else(|| config_dir.clone());
    Resolved {
        options_file: from_file(&file.options_file),
        phonebook_file: from_file(&file.phonebook_file),
        config_dir,
        cache_dir,
        log_dir,
        source,
    }
}

fn resolved() -> &'static Resolved {
    RESOLVED.get_or_init(resolve)
}

/// Folder for options.toml, phonebook.toml and the per-BBS cache.
#[must_use]
pub fn config_dir() -> Option<PathBuf> {
    resolved().config_dir.clone()
}

/// Per-BBS file cache (SyncTERM `C;` cache, downloaded sounds/pictures): `<config>/cache` by default.
#[must_use]
pub fn bbs_cache_dir() -> Option<PathBuf> {
    resolved().cache_dir.clone().or_else(|| config_dir().map(|d| d.join("cache")))
}

/// General cache (web directories). Platform cache folder unless moved.
#[must_use]
pub fn cache_dir() -> Option<PathBuf> {
    resolved().cache_dir.clone().or_else(default_cache_dir)
}

#[must_use]
pub fn log_dir() -> Option<PathBuf> {
    resolved().log_dir.clone()
}

/// options.toml as set in paths.toml (the `--config` command line option still wins).
#[must_use]
pub fn options_file() -> Option<PathBuf> {
    resolved().options_file.clone().or_else(|| config_dir().map(|d| d.join("options.toml")))
}

/// phonebook.toml as set in paths.toml (the `--phonebook` command line option still wins).
#[must_use]
pub fn phonebook_file() -> Option<PathBuf> {
    resolved().phonebook_file.clone().or_else(|| config_dir().map(|d| d.join("phonebook.toml")))
}

/// The `paths.toml` that is in use (if any).
#[must_use]
pub fn paths_file_in_use() -> Option<PathBuf> {
    resolved().source.clone()
}

/// Where Settings → Paths saves: the paths.toml in use, else one next to the exe if that
/// folder is writable (portable), else the default config folder.
#[must_use]
pub fn paths_file_for_saving() -> Option<PathBuf> {
    if let Some(p) = paths_file_in_use() {
        return Some(p);
    }
    default_paths_file()
}

/// Saves new folder settings.  Takes effect the next time IcyTerm starts.
/// If the new config folder has no options.toml / phonebook.toml yet, the current ones are
/// copied there so nothing is lost.
pub fn save_folders(config_dir: Option<&str>, cache_dir: Option<&str>, log_dir: Option<&str>) -> std::io::Result<PathBuf> {
    let target = paths_file_for_saving().ok_or_else(|| std::io::Error::other("no config folder on this system"))?;
    let mut file = if target.is_file() {
        read_paths_file(&target).unwrap_or_default()
    } else {
        PathsFile::default()
    };
    let clean = |v: Option<&str>| v.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    file.config_dir = clean(config_dir);
    file.cache_dir = clean(cache_dir);
    file.log_dir = clean(log_dir);

    if let Some(new_dir) = file.config_dir.as_ref().map(|d| expand(d, target.parent())) {
        std::fs::create_dir_all(&new_dir)?;
        for name in ["options.toml", "phonebook.toml"] {
            let to = new_dir.join(name);
            let from = match name {
                "options.toml" => crate::Options::options_file(),
                _ => phonebook_file(),
            };
            if let Some(from) = from {
                if !to.exists() && from.is_file() && from != to {
                    std::fs::copy(&from, &to)?;
                }
            }
        }
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut text = String::from("# IcyTerm folder settings - written by Settings > Paths.  Takes effect after a restart.\n");
    text.push_str("# Relative paths are relative to this file's folder.  Remove a line to use the default.\n");
    text.push_str(&toml::to_string(&file).map_err(std::io::Error::other)?);
    std::fs::write(&target, text)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_follow_the_file() {
        let base = Path::new("/opt/icy");
        assert_eq!(expand("config", Some(base)), PathBuf::from("/opt/icy/config"));
        assert_eq!(expand("/abs/dir", Some(base)), PathBuf::from("/abs/dir"));
    }

    #[test]
    fn env_vars_expand() {
        std::env::set_var("ICY_TEST_DIR", "/tmp/icytest");
        assert_eq!(expand("%ICY_TEST_DIR%/a", None), PathBuf::from("/tmp/icytest/a"));
        assert_eq!(expand("${ICY_TEST_DIR}/b", None), PathBuf::from("/tmp/icytest/b"));
        assert_eq!(expand("$ICY_TEST_DIR/c", None), PathBuf::from("/tmp/icytest/c"));
        assert_eq!(expand("%NOT_SET_XYZ%/d", None), PathBuf::from("%NOT_SET_XYZ%/d"));
    }

    #[test]
    fn paths_file_parses_windows_paths() {
        let text = "config_dir = 'D:\\apps\\icyterm\\config'      # comment\n# cache_dir = 'x'\n";
        let file: PathsFile = toml::from_str(text).unwrap();
        assert_eq!(file.config_dir.as_deref(), Some("D:\\apps\\icyterm\\config"));
        assert_eq!(file.cache_dir, None);
    }
}
