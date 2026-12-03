# Blur — Design Research

## Starting point

The previous Blur UI was a VS Code-style workbench: an activity bar, a
persistent sidebar, a tool-panel region, and a dense status bar — the
"workbench" formula. The directive was explicit:

- **Ditch the current UI completely** — a new UI with no connections to the old
  one.
- **Change the layout too** — not just a restyle.
- **"No, I do not want another VS Code."** — the activity-bar + sidebar +
  tool-panel workbench layout is rejected outright.
- The **only** carried-over element is the **Furusato** VS Code colorscheme.

## Why not the workbench

The VS Code workbench solves a problem Blur does not have: juggling a large,
persistent set of tool panels (explorer, search, problems, sources, debug)
alongside an editor. For a focused code editor, that chrome competes with the
buffer for attention. The research question became: *what is the minimum
chrome that supports a full editing session, summonable on demand?*

The answer is the **Focus Canvas**: one slim title bar, one collapsible
navigator, the editor, and on-demand panels invoked from the command palette.

## The Focus Canvas model

- **Title bar** carries identity and the two always-useful controls (palette,
  navigator toggle). It is the only persistent horizontal chrome.
- **Navigator** is the single left column — a collapsible file tree. It replaces
  both the activity bar and the explorer sidebar in one affordance.
- **Editor** occupies the center with a slim contextual action bar (Preview,
  Terminal). Location is conveyed by the tab strip, not a breadcrumb.
- **Command palette** is the primary navigation surface — keyboard-first. Every
  view (Git, LSP, Utilities, Settings, Theme Studio) and action is reachable
  from it, which removes the need for a persistent tool-panel region.
- **Contextual panels** (Git, LSP, terminal, utilities) open as focused
  overlays/panels on demand, then close, returning focus to the editor.
- **Status bar** is slim: branch, language, cursor, indentation, git state —
  essential state only.

This is structurally distinct from the workbench: no activity bar, no
persistent multi-panel region, no redundant breadcrumb, navigation bound to the
palette rather than a fixed chrome.

## Palette research

The Furusato palette was sourced directly from the
[`x017/furusato.vscode`](https://github.com/x017/furusato.vscode) repository
(`themes/furusato-color-theme.json`) to guarantee fidelity rather than
approximation. The full token mapping is recorded in
[`DESIGN_SYSTEM.md`](./DESIGN_SYSTEM.md). Key properties that make Furusato
suitable for a calm, focused editor:

- A very dark, near-neutral canvas (`#090b0d`) with a slightly darker panel
  tone (`#07080a`) — depth comes from tone, not borders.
- A muted slate-teal accent (`#64778d`) that reads as calm rather than bright.
- Distinct, readable semantic colors for warning (`#f2d49e`), error
  (`#B86A6A`), and success (`#526d7c`) at sufficient contrast on the dark
  ground.
- A coherent syntax palette that stays legible without being vivid.

## Anti-patterns deliberately avoided

- **Glassmorphism / blur / translucency veils.** The previous command palette
  used frosted layers; the redesign uses solid `surface` panels over a solid
  `scrim`. Depth is tonal, never frosted.
- **Redundant location chrome.** Breadcrumb ribbons duplicated the tab strip;
  removed.
- **Persistent tool panels.** The workbench's fixed panel region is replaced
  by on-demand panels.
- **Decorative density.** Sidebar "buffer density" / "parser" meta and the
  "B L U R" mark were decoration; removed in favor of a clean file-count footer.

## Outcome

The result is a layout that reads as a focused editor rather than a code
workbench, in the Furusato palette, with chrome that yields to the buffer.
