//! Python interpreter & project detection for Blur's Python-focused IDE.
//!
//! Pure Rust, GPUI-free. Locates a usable Python interpreter (preferring a
//! project virtualenv), and reads lightweight metadata from `pyproject.toml`
//! / `requirements.txt` so the shell can present a Python project context.

use std::path::{Path, PathBuf};

/// Where a detected interpreter came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterpreterSource {
    /// An explicitly configured path from settings.
    Configured,
    /// A project virtualenv (`.venv` / `venv`).
    Venv,
    /// A `python3` / `python` found on `PATH`.
    Path,
}

/// A resolved Python interpreter.
#[derive(Debug, Clone)]
pub struct Interpreter {
    pub path: PathBuf,
    pub source: InterpreterSource,
}

impl Interpreter {
    /// Short display name, e.g. `python3.11` or `python`.
    pub fn display_name(&self) -> String {
        self.path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("python")
            .to_string()
    }

    /// The interpreter's directory (for resolving `bin/pip` etc.).
    pub fn bin_dir(&self) -> Option<&Path> {
        self.path.parent()
    }
}

/// Detected Python project metadata.
#[derive(Debug, Clone)]
pub struct PythonProject {
    /// Project name (from `pyproject.toml` `[project].name`, or dir name).
    pub name: String,
    /// Version (from `pyproject.toml` `[project].version`), if present.
    pub version: Option<String>,
    /// Project root directory.
    pub root: PathBuf,
    pub has_pyproject: bool,
    pub has_requirements: bool,
    pub has_venv: bool,
}

/// Detect a Python interpreter, preferring a project virtualenv.
///
/// Resolution order:
/// 1. An explicitly configured path (if it exists on disk).
/// 2. `.venv/bin/python` / `.venv/bin/python3` / `venv/bin/python`.
/// 3. `python3` / `python` on `PATH`.
pub fn detect_interpreter(workspace_root: &Path, configured: Option<&str>) -> Option<Interpreter> {
    // 1. Explicitly configured path, if it exists.
    if let Some(cfg) = configured {
        let cfg = cfg.trim();
        if !cfg.is_empty() {
            let p = PathBuf::from(cfg);
            if p.is_file() {
                return Some(Interpreter {
                    path: p,
                    source: InterpreterSource::Configured,
                });
            }
        }
    }

    // 2. Project virtualenvs, in priority order.
    for rel in [
        ".venv/bin/python",
        ".venv/bin/python3",
        "venv/bin/python",
        "venv/bin/python3",
    ] {
        let candidate = workspace_root.join(rel);
        if candidate.is_file() {
            return Some(Interpreter {
                path: candidate,
                source: InterpreterSource::Venv,
            });
        }
    }

    // 3. PATH lookup.
    for name in ["python3", "python"] {
        if let Some(p) = find_on_path(name) {
            return Some(Interpreter {
                path: p,
                source: InterpreterSource::Path,
            });
        }
    }
    None
}

/// Detect a Python project at `workspace_root`.
///
/// Returns `None` when the workspace has no Python markers at all.
pub fn detect_project(workspace_root: &Path) -> Option<PythonProject> {
    let has_pyproject = workspace_root.join("pyproject.toml").is_file();
    let has_requirements = workspace_root.join("requirements.txt").is_file();
    let has_venv = workspace_root.join(".venv").is_dir() || workspace_root.join("venv").is_dir();

    if !has_pyproject && !has_requirements && !has_venv {
        return None;
    }

    let (name, version) = if has_pyproject {
        read_pyproject(workspace_root.join("pyproject.toml"))
    } else {
        (
            workspace_root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("python-project")
                .to_string(),
            None,
        )
    };

    Some(PythonProject {
        name,
        version,
        root: workspace_root.to_path_buf(),
        has_pyproject,
        has_requirements,
        has_venv,
    })
}

/// Read `name` and `version` from a `pyproject.toml` `[project]` table.
///
/// Uses a lightweight line scan (no TOML dependency) — sufficient for the
/// common `name = "..."` / `version = "..."` string fields.
fn read_pyproject(path: PathBuf) -> (String, Option<String>) {
    let default_name = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or("python-project")
        .to_string();

    let Ok(content) = std::fs::read_to_string(&path) else {
        return (default_name, None);
    };

    let mut in_project = false;
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Table header.
        if line.starts_with('[') && line.ends_with(']') {
            in_project = line == "[project]";
            continue;
        }
        if !in_project {
            continue;
        }
        if let Some(rest) = strip_key(line, "name") {
            if name.is_none() {
                name = Some(unquote(rest));
            }
        } else if let Some(rest) = strip_key(line, "version") {
            if version.is_none() {
                version = Some(unquote(rest));
            }
        }
    }

    (name.unwrap_or(default_name), version)
}

/// If `line` is `key = value`, return the value part (after `=`), else `None`.
fn strip_key<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let eq = line.find('=')?;
    let lhs = line[..eq].trim();
    if lhs != key {
        return None;
    }
    Some(line[eq + 1..].trim())
}

/// Strip surrounding single/double quotes from a TOML string value.
fn unquote(value: &str) -> String {
    let v = value.trim();
    if (v.starts_with('"') && v.ends_with('"') && v.len() >= 2)
        || (v.starts_with('\'') && v.ends_with('\'') && v.len() >= 2)
    {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

/// Look up an executable by name on `PATH`.
fn find_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let full = dir.join(name);
        if is_executable_file(&full) {
            return Some(full);
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unquote_strips_quotes() {
        assert_eq!(unquote("\"blur\""), "blur");
        assert_eq!(unquote("'blur'"), "blur");
        assert_eq!(unquote("blur"), "blur");
    }

    #[test]
    fn strip_key_parses_name() {
        assert_eq!(strip_key("name = \"blur\"", "name"), Some("\"blur\""));
        assert_eq!(strip_key("version = \"1.0\"", "name"), None);
    }
}
