# Blur — UI Architecture

## Render model

Blur is built on **GPUI** (GPU-accelerated, reactive, immediate-mode-style
rendering). The shell is a single root `div` that composes the title bar, the
workspace body, the status bar, and any overlay.

```
div().relative().size_full()                 // shell root
├── Title bar (project · palette/navigator)
├── Workspace body (flex row)
│   ├── Navigator (collapsible, Ctrl+B)      // when visible & Editor mode
│   └── Center
│       ├── Editor action bar (Preview/Terminal)
│       ├── Tab strip
│       └── Editor + optional Preview split
├── Status bar
└── Overlay (absolute().inset_0())            // palette, dialogs, toasts
```

### Shell root
`crates/blur/src/app.rs` — the `render` entry builds the root `div` with the
interface typeface, a focus handle, and a key handler. It is a vertical flex
column that clips to the window.

### Title bar
A slim bar child of the root. Left: project name. Right: navigator toggle and
palette trigger. Pure presentation; the actions delegate to the view model.

### Workspace body
A horizontal flex row. The left navigator is conditionally rendered when
`sidebar_visible && mode == Editor`. The center is the `center_view`, selected
from `WorkspaceMode`.

### `center_view` selection
The center content is chosen by the current `WorkspaceMode`:

| Mode | Content |
| --- | --- |
| `Editor` | action bar → tab strip → editor (+ Preview split) |
| `FileFinder` | file finder panel |
| `VersionControl` | git view |
| `ProtocolsLsp` | LSP view |
| `Utilities` | utilities view |
| `Theme` | theme studio |
| `Settings` | settings view |

Views are owned as view models and rendered via `.clone().into_any_element()`.
Because non-editor views replace the center (rather than sitting in a fixed
panel region), the layout stays a Focus Canvas rather than a workbench.

### Overlay
The overlay (`overlay_el`) is built from `OverlayMode` (`None`,
`CommandPalette`, …). It is wrapped in `div().absolute().inset_0()` so it
covers the full window. GPUI divs default to `Position::Relative`, so the
absolute wrapper is required — without it an overlay sits in-flow and is
clipped by the shell root's `overflow`, making it invisible.

## View model

The shell state lives in the app's view model (`App`):

- **`mode: WorkspaceMode`** — which center view is active.
- **`sidebar_visible: bool`** — navigator visibility (toggled by `Ctrl+B` and
  the title-bar/navigator buttons via `set_sidebar_visible`).
- **`overlay: OverlayMode`** — the active overlay (palette, theme switcher,
  new-file, …).
- **`tabs` / `active_tab`** — open buffers and the active one.
- **`terminal_visible` / `terminal_view`** — the bottom terminal.
- **`preview_visible`** — the split Markdown viewer.
- **`tree_nodes` / `expanded_dirs` / `tree_query` / `tree_filter`** — navigator
  tree state.
- **`notifications`** — the toast stack.

## Theme plumbing

- `blur_theme::Theme` resolves semantic, syntax, and terminal tokens from a
  `ThemeDef`. Tokens are `Hsla` values.
- `blur_theme::ThemeRegistry` / `builtin_themes()` expose the bundled presets;
  **Furusato** is the default (`crates/blur_theme/src/presets.rs`).
- The active theme is held by the app and passed into every render call as
  `&Theme`. Components and views read tokens from it — they do not hardcode
  colors. The one historical exception (a hardcoded diff-green in the git view)
  was replaced with `theme.diff_add_bg` / `theme.success`.

## View composition

- **Primitives** — `crates/blur_ui/src/components.rs` (button, badge, kbd,
  list_row, status_item, icon, …) and `text_input.rs`. Stateless, theme-driven.
- **Views** — `crates/blur/src/views/*.rs`. Each view owns its view model and
  renders itself from a `&Theme`. Views are self-contained panels opened in the
  center (editor-mode views) or as overlays.
- **Shell** — `crates/blur/src/app.rs` composes primitives and views into the
  Focus Canvas layout and wires input events to the view model.

## Assets

Icons are Lucide SVGs embedded at compile time via `crates/blur/src/assets.rs`
(an `AssetSource`). The `icon(name, size, color)` primitive resolves
`icons/<name>.svg` and tints it. Only the icons actually used are bundled.
