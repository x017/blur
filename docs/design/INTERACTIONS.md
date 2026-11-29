# Blur — Interactions

The interaction model is **keyboard-first**. The mouse is a convenience; the
command palette is the primary way to reach views and actions.

## Keyboard

### Navigation
| Key | Action |
| --- | --- |
| `Ctrl+B` (`Cmd+B` on macOS) | Toggle the left navigator. |
| `Ctrl+Shift+P` | Open the command palette (primary navigation). |
| `Alt+X` | Open the command palette (alternate). |
| `Esc` | Close the active overlay / cancel the palette. |

> The palette is bound to `Ctrl+Shift+P` (and `Alt+X`); there is no `Ctrl+K`
> binding. The title bar's `⌘K` chip is a mouse affordance that opens the same
> palette.

### Focus and key delivery
Key events are dispatched root → focused element. If the OS holds keyboard focus
outside the window (e.g. the terminal that launched the app), a single click on
the window restores key delivery. This is environmental, not an app defect.

### Editor
Standard editing keys plus multi-cursor and selection movement. Cursor count,
line, and column are reflected in the status bar.

## Mouse

- **Title bar** — clicking the palette chip or the navigator toggle toggles
  that surface.
- **Navigator** — click a folder to expand/collapse; click a file to open it.
  The header's `file-plus` opens the New File dialog; `chevron-right` collapses
  the navigator.
- **Tab strip** — click a chip to switch; click the `×` (or middle-click) to
  close that buffer.
- **Editor action bar** — Preview toggles the split viewer; Terminal toggles the
  bottom terminal panel.
- **Command palette** — click a row to run its command; click the backdrop (or
  press `Esc`) to dismiss.
- **Overlays** — click outside the panel dismisses and returns focus to the
  window.

## The command palette

The palette is the central interaction hub:

1. Open with `Ctrl+Shift+P` (or `Alt+X`, or the title-bar chip).
2. Type to fuzzy-filter commands, files, and views.
3. Each row shows a glyph, a label, and a keyboard hint.
4. Select with the keyboard or mouse; `Enter` runs, `Esc` cancels.

Because every view (Git, LSP, Utilities, Settings, Theme Studio) and action is
a palette entry, the palette replaces the need for a persistent tool-panel
region. This is the structural departure from a workbench layout.

## Panels and focus

Contextual panels (Git, LSP, terminal, utilities, settings, theme studio) are
**on demand**:

- They open as focused overlays/panels summoned from the palette or the action
  bar.
- They do not persist as a fixed region; closing one returns the editor to the
  center of attention.
- The terminal drops its session on close so a reopened terminal is a fresh PTY
  rather than a resurrected dead one.

## Notifications

Transient toasts appear at the bottom-right, above the status bar. They convey
operation results (saved, copied, errors) without stealing focus or requiring
dismissal.
