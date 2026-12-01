//! Django project detection and `django-stubs` environment probes.
//!
//! Pyright/basedpyright resolve Django model fields, managers, and ORM querysets
//! through the PEP 561 stub package `django-stubs`. These helpers let the shell
//! detect Django workspaces, locate the project virtualenv, and check whether
//! the stubs are installed — so users get prompted instead of having to
//! discover the dependency themselves.

use std::path::{Path, PathBuf};

/// True when the workspace root looks like a Django project: a `manage.py` at
/// the root, or dependency manifests that mention `django`.
pub fn detect_django(root: &Path) -> bool {
    if root.join("manage.py").is_file() {
        return true;
    }
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let is_requirements = name.starts_with("requirements") && name.ends_with(".txt");
            if !is_requirements && name != "pyproject.toml" && name != "setup.cfg" && name != "Pipfile"
            {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(entry.path()) {
                if text.to_lowercase().contains("django") {
                    return true;
                }
            }
        }
    }
    false
}

/// Locate a virtualenv in the project root (`.venv`, `venv`, `env`, `ENV` —
/// each must contain the `pyvenv.cfg` marker).
pub fn find_project_venv(root: &Path) -> Option<PathBuf> {
    for candidate in [".venv", "venv", "env", "ENV"] {
        let path = root.join(candidate);
        if path.join("pyvenv.cfg").is_file() {
            return Some(path);
        }
    }
    None
}

/// Interpreter inside a virtualenv (`bin/python` on unix, `Scripts/python.exe`
/// on windows).
pub fn venv_python(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

/// True when `django-stubs` is installed in the virtualenv's site-packages
/// (either the PEP 561 `-stubs` package directory or pip's dist-info record).
pub fn django_stubs_installed(venv: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(site_packages(venv)) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if (name.starts_with("django_stubs-") && name.ends_with(".dist-info"))
            || name == "django-stubs"
        {
            return true;
        }
    }
    false
}

/// `site-packages` directory of a virtualenv: `lib/pythonX.Y/site-packages`
/// on unix, `Lib/site-packages` on windows.
fn site_packages(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        return venv.join("Lib").join("site-packages");
    }
    if let Ok(entries) = std::fs::read_dir(venv.join("lib")) {
        for entry in entries.flatten() {
            let sp = entry.path().join("site-packages");
            if sp.is_dir() {
                return sp;
            }
        }
    }
    venv.join("lib").join("site-packages")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_manage_py_and_requirements() {
        let dir = std::env::temp_dir().join(format!("blur-django-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        assert!(!detect_django(&dir));
        std::fs::write(dir.join("requirements.txt"), "django>=5.0\n").unwrap();
        assert!(detect_django(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_venv_by_marker() {
        let dir = std::env::temp_dir().join(format!("blur-venv-{}", std::process::id()));
        let venv = dir.join(".venv");
        std::fs::create_dir_all(&venv).unwrap();
        assert_eq!(find_project_venv(&dir), None);
        std::fs::write(venv.join("pyvenv.cfg"), "home = /usr\n").unwrap();
        assert_eq!(find_project_venv(&dir), Some(venv));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
