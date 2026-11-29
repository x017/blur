# Blur — Components

Component inventory for the Focus Canvas. All primitives live in
`crates/blur_ui/src/components.rs` (and `text_input.rs`); the shell and views
compose them in `crates/blur/src/app.rs` and `crates/blur/src/views/`.

## Shell chrome

### Title bar
A slim (32px) bar: left = project name with a folder glyph; right = the
navigator toggle and the command-palette trigger (`⌘K`). No product mark, no
nav pills, no breadcrumb. Solid `surface_panel` with a hairline bottom border.

### Navigator
A collapsible (Ctrl+B) left column (236px). Structure:
- **Header** — project name + new-file (`file-plus`) and collapse
  (`chevron-right`) icon buttons.
- **Filter** — a solid `surface` input that narrows the tree to matching names
  and paths, keeping ancestors and matched directories' children.
- **Tree** — the directory hierarchy; folders toggle expansion, files open in
  the editor and switch to the Editor mode.
- **Footer** — file count only.

### Tab strip
One chip per open buffer. Active tab is accent-toned; close via the `×` or
middle-click. Clicking switches the active buffer. This is the primary location
indicator (it replaces the old breadcrumb).

### Editor action bar
A slim (34px) bar above the buffer carrying only on-demand toggles: **Preview**
and **Terminal**. No breadcrumb, no center search, no stats — the palette and
tabs cover those needs.

### Status bar
Slim (32px) essential-state bar, monospace: mode · branch · encoding on the
left; language · cursor position · indentation · git status on the right. Git
status is colored semantically (clean = success, modified = warning).

### Command palette
The primary navigation surface (`Ctrl+Shift+P`, also `Alt+X`). Solid `surface`
panel over a solid `scrim`, hairline `border`, accent-free header. Each row
carries a glyph, label, and keyboard hint. Fuzzy-searches commands, files, and
views.

## Primitives (`blur_ui`)

| Component | Purpose |
| --- | --- |
| `button(id, label, variant, theme)` | Primary / Secondary / Ghost / Danger action button. |
| `badge(label, tone, theme)` | Compact semantic tag (neutral, accent, success, warning, error). |
| `kbd(label, theme)` | Keyboard-key chip. |
| `divider()` | Hairline separator. |
| `section_label(label, theme)` | Small uppercase-style section header. |
| `list_row(id, active, theme)` | Selectable list row (used by the tree and palette). |
| `toggle_switch` | On/off control. |
| `status_item(label, color)` | Status-bar segment. |
| `icon(name, size, color)` | Lucide SVG glyph tinted with a color. |
| `notification_toast(item, theme)` | Bottom-right transient toast. |
| `text_input` | Single-line input (filter, palette, composer). |

## Views (on-demand panels)

These open as focused panels/overlays from the command palette rather than
persisting in a tool-panel region:

- **File Finder** — fuzzy file/path search and quick open.
- **Git view** — changes, staging, diff, commit composer. Diff additions use
  `theme.diff_add_bg` / `theme.success`; deletions use the deletion tokens.
- **LSP view** — server connections and diagnostics.
- **Terminal** — PTY terminal, summoned from the editor action bar or palette;
  drops the session on close so reopening spawns a fresh PTY.
- **Settings** — the full settings surface (typography, editor, files, git,
  tabs, theme).
- **Theme Studio** — theme preview and switching; Furusato is the bundled
  default.
- **Utilities** — auxiliary tools.
- **Viewer pane** — Markdown/preview render, shown beside the buffer when
  Preview is on.

## Overlays

Modal overlays (palette, theme switcher, dialogs) render in the **editor**
typeface and are wrapped in an `absolute().inset_0()` container so they cover
the full window above the shell (GPUI divs default to `Position::Relative`, so
the absolute wrapper is required for a full-window scrim).
