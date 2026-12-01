//! Bundled UI assets served to GPUI through [`AssetSource`].
//!
//! The Lucide icon set (`https://lucide.dev`, ISC license) lives in
//! `crates/blur/assets/icons` and is embedded at compile time so release
//! binaries need no external files.

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

/// Embedded Lucide SVGs, keyed by their `icons/<name>.svg` path.
pub struct BlurAssets;

/// Every icon shipped in `crates/blur/assets/icons`.
const ICONS: &[&str] = &[
    "braces",
    "chevron-down",
    "chevron-right",
    "code",
    "command",
    "file",
    "file-code",
    "file-plus",
    "file-text",
    "focus",
    "folder",
    "folder-open",
    "git-branch",
    "layout-dashboard",
    "palette",
    "panel-left",
    "pencil",
    "play",
    "plug",
    "search",
    "settings",
    "terminal",
    "type",
    "wrench",
    "x",
];

impl AssetSource for BlurAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes: &'static [u8] = match path {
            "icons/braces.svg" => include_bytes!("../assets/icons/braces.svg"),
            "icons/chevron-down.svg" => include_bytes!("../assets/icons/chevron-down.svg"),
            "icons/chevron-right.svg" => include_bytes!("../assets/icons/chevron-right.svg"),
            "icons/code.svg" => include_bytes!("../assets/icons/code.svg"),
            "icons/command.svg" => include_bytes!("../assets/icons/command.svg"),
            "icons/file.svg" => include_bytes!("../assets/icons/file.svg"),
            "icons/file-code.svg" => include_bytes!("../assets/icons/file-code.svg"),
            "icons/file-plus.svg" => include_bytes!("../assets/icons/file-plus.svg"),
            "icons/file-text.svg" => include_bytes!("../assets/icons/file-text.svg"),
            "icons/focus.svg" => include_bytes!("../assets/icons/focus.svg"),
            "icons/folder.svg" => include_bytes!("../assets/icons/folder.svg"),
            "icons/folder-open.svg" => include_bytes!("../assets/icons/folder-open.svg"),
            "icons/git-branch.svg" => include_bytes!("../assets/icons/git-branch.svg"),
            "icons/layout-dashboard.svg" => include_bytes!("../assets/icons/layout-dashboard.svg"),
            "icons/palette.svg" => include_bytes!("../assets/icons/palette.svg"),
            "icons/panel-left.svg" => include_bytes!("../assets/icons/panel-left.svg"),
            "icons/pencil.svg" => include_bytes!("../assets/icons/pencil.svg"),
            "icons/play.svg" => include_bytes!("../assets/icons/play.svg"),
            "icons/plug.svg" => include_bytes!("../assets/icons/plug.svg"),
            "icons/search.svg" => include_bytes!("../assets/icons/search.svg"),
            "icons/settings.svg" => include_bytes!("../assets/icons/settings.svg"),
            "icons/terminal.svg" => include_bytes!("../assets/icons/terminal.svg"),
            "icons/type.svg" => include_bytes!("../assets/icons/type.svg"),
            "icons/wrench.svg" => include_bytes!("../assets/icons/wrench.svg"),
            "icons/x.svg" => include_bytes!("../assets/icons/x.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        if path.is_empty() || path == "icons" {
            Ok(ICONS
                .iter()
                .map(|name| SharedString::from(format!("icons/{name}.svg")))
                .collect())
        } else {
            Ok(vec![])
        }
    }
}
