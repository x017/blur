# Blur — Design System

Blur's interface is built on the **Focus Canvas** system: an editor-first,
low-chrome work surface. The single carried-over element from the previous UI
is the **Furusato** VS Code colorscheme. Everything else — layout, components,
typography roles, and interaction model — is rebuilt.

## Principles

1. **The editor is the centerpiece.** Chrome exists only to support focus on
   the buffer. Anything that can be hidden or summoned on demand is hidden.
2. **No redundant chrome.** Location is carried by the title bar and the tab
   strip; it is never repeated as a breadcrumb ribbon.
3. **Keyboard-first navigation.** Views and actions are reached through the
   command palette, not a persistent panel of buttons.
4. **Solid, calm surfaces.** Tonal elevation, not glass. No translucency
   veils, no blur, no frosted panels (an explicit anti-pattern).
5. **One palette, one mood.** Furusato's muted slate-teal palette is the only
   source of color. Accent is used sparingly and semantically.

## Color tokens

Every color is a semantic token resolved from the active theme. The bundled
**Furusato** preset maps these to the authoritative Furusato palette.

| Token | Role | Furusato value |
| --- | --- | --- |
| `canvas` | Editor/buffer background | `#090b0d` |
| `surface` | Widget, input, menu, status background | `#0f1114` |
| `surface_panel` | Sidebar, panel, terminal, tab background | `#07080a` |
| `surface_elevated` | Hover / active surface | `#181a1e` |
| `surface_hover` | Row/control hover | `#121417` |
| `border` | Separators, input borders, widget borders | `#1e2025` |
| `border_strong` | Emphasised borders / active indent | `#2d3035` |
| `text` | Primary text | `#adbac7` |
| `text_secondary` | Secondary text | `#8a949e` |
| `text_muted` | Tertiary / chrome text | `#8a949e` |
| `accent` | Primary action, active indicator | `#64778d` |
| `accent_secondary` | Hover accent | `#7a8db0` |
| `on_accent` | Text on accent | `#090b0d` |
| `success` | Added / clean state | `#526d7c` |
| `warning` | Modified / warning | `#f2d49e` |
| `error` | Error / deleted | `#B86A6A` |
| `info` | Info | `#64778d` |
| `hint` | Hint / link | `#7fa8c9` |
| `selection` | Selection background | `#181a1e` |
| `active_line` | Active line highlight | `#121417` |
| `diff_add_bg` | Diff added background | `#526d7c30` |
| `diff_del_bg` | Diff deleted background | `#B86A6A30` |
| `scrim` | Modal backdrop (solid) | surface-derived |

### Syntax tokens

| Token | Furusato value |
| --- | --- |
| keyword / function / label | `#8f8fb3` |
| type / namespace / module | `#7a8db0` |
| string | `#647f9e` |
| number / constant | `#6f6f87` |
| comment | `#8a949e` |
| property / attribute / tag | `#54657d` |
| operator / punctuation | `#adbac7` |
| link | `#7fa8c9` |
| invalid | `#B86A6A` |

### Terminal tokens

Terminal background `#07080a`, foreground/cursor `#adbac7`. The ANSI-16 set
follows Furusato: black `#090b0d`, red `#B86A6A`, green `#526d7c`,
yellow `#f2d49e`, blue `#64778d`, magenta `#7a8db0`, cyan `#7fa8c9`,
white `#adbac7`, bright-black `#8a949e`.

## Typography

Two type roles, never mixed within a surface:

- **Interface** — UI chrome (title bar, navigator, tabs, panels, status bar,
  palette). Configurable via Settings → Typography (`ui.ui_font_family`).
- **Editor** — the buffer and overlays that mirror the buffer (command
  palette, dialogs). Configurable via Settings → Typography
  (`editor.font_family`), defaulting to the monospace stack so code reads
  correctly.

Weights are restrained: regular for body, medium for labels and active states,
semibold reserved for the active tab and section headers.

## Spacing, radius, borders

- Spacing scale is theme-scaled (`theme.scaled(...)`) so the UI scales with the
  user's density preference.
- Radius: `tab_radius` (default 8px) for containers and controls; smaller
  radii (5–6px) for inline chips and pills.
- Borders: 1px hairlines in `border`. Borders define structure; elevation is
  tonal. No shadows.

## Motion

Transitions are short (~120ms) and functional only — hover, focus, panel
collapse. No decorative motion.
