<p align="center">
  <img src="docs/blur-logo.svg" alt="Blur" width="280">
</p>

# Blur

**Blur** is a native, lightweight, cross-platform development environment built entirely with **Rust** and **GPUI** — with zero WebView, HTML, CSS, or JavaScript frontend, zero built-in AI dependencies, and zero mandatory cloud services or marketplaces.

## Highlights

- **Command palette** (`Ctrl+K` / `Ctrl+Shift+P`) with category sections, keyboard-hint caps, and a frosted overlay — plus Quick Open, project search, and a theme switcher.
- **Native editor**: incremental Tree-sitter highlighting for 16 grammars, code folding, multi-cursor, hover/definition/references/rename, find & replace, inline **git blame**, and Standard/Vim/Emacs navigation.
- **Git built in**: status, commit log with visual DAG lanes, hunk/line staging, stash, a 2-way/diff3 conflict editor, and a commit-graph view.
- **Integrated terminal**, **DAP debugging**, and generic **LSP 3.17** support for any language server — including a Django/Python bootstrap that detects stub-less projects and sets up `django-stubs` into the project venv.
- **Font picker & Theme Studio**: choose the editor/UI/terminal typeface and accent from Settings, or press `Ctrl+,`.
- **Lazy & local**: services start on demand; configuration is layered TOML (`~/.config/blur/config.toml` + `.blur/config.toml`); extensions are sandboxed Lua.

## Core Principles

- **Native GPU UI**: Rendered directly with GPUI (Wayland/X11/macOS/Windows).
- **Lightweight & Lazy**: Expensive services (language servers, PTYs, debug adapters, file watchers) start only when needed.
- **Universal**: Generic LSP 3.17 and DAP clients support any external language server or debug adapter.
- **Modular**: 15 focused workspace crates separating pure-Rust services from GPUI presentation.
- **Offline-first & Local**: Layered TOML configuration, local workspace persistence, and local/Git-installed Lua extensions.

## Workspace Crates

| Crate | Layer | Purpose |
| --- | --- | --- |
| `crates/blur` | Application | Binary entry point, `AppShell`, mode views (Editor, File Finder, Git, Protocols & LSP, Utilities, Settings), Command Palette, Theme Switcher, and integrated Terminal drawer |
| `crates/blur_editor` | UI | Native GPUI code editor (`EditorView`) with incremental Tree-sitter highlights, gutter diff/diagnostics, hover/completion popups, and Standard/Vim/Emacs navigation |
| `crates/blur_ui` | UI | Reusable GPUI component library (buttons, badges, `<kbd>` caps, toggles, list rows, toasts, interactive `TextInput`) |
| `crates/blur_theme` | UI | Theme engine with 6 built-in themes (`Furusato Slate`, `Obsidian Precision`, `Warm Amber Soft`, `Tokyo Dusk`, `Rose Pine Moon`, `E-Ink Paper Light`) + TOML custom theme loading |
| `crates/blur_core` | Core | Layered TOML `ConfigStore`, `CommandRegistry`, `KeyBindingSpec` defaults, `EventBus`, `ServiceRegistry`, paths |
| `crates/blur_buffer` | Editor Core | Ropey text buffer, multi-cursor `Selections`, coalescing undo/redo, `EditDelta` (Tree-sitter + LSP UTF-16), movement & editing ops |
| `crates/blur_syntax` | Editor Core | Incremental Tree-sitter parsing (16 built-in grammars), visible-range syntax highlighting, fold ranges, symbol outline |
| `crates/blur_lsp` | Protocols | Generic LSP 3.17 stdio JSON-RPC client, lazy per-root `LspManager`, capability negotiation, incremental/full doc sync, wire log & latency tracking |
| `crates/blur_dap` | Protocols | Generic Debug Adapter Protocol client + `.blur/launch.toml` loader |
| `crates/blur_git` | Development | First-class Git via `git2` + Git CLI: status, commit log, visual DAG lane layout, hunk/line partial staging, blame, stash, 2-way/diff3 conflict resolver, heatmap |
| `crates/blur_terminal` | Development | Cross-platform PTY (`portable-pty`) + VT100/ANSI grid (`alacritty_terminal`) with xterm key encoding |
| `crates/blur_workspace` | Workspace | Directory listing, `nucleo-matcher` fuzzy file index, parallel project search & replace, debounced file watcher, local workspace persistence & snapshots, task detection & runner |
| `crates/blur_extensions` | Extensibility | Sandboxed Lua 5.4 runtime (`mlua`), explicit permission gates, memory/instruction limits, `blur.*` API, local/Git installer + sample `extensions/hello-blur` |
| `crates/blur_utils` | Utilities | HTTP client, JSON formatter/validator/query, Regex tester, Base64/URL/Hex, UUID v4/v7, Timestamp converter, Color/contrast tools, Diff, SQL CLI runner |
| `crates/blur_viewers` | Viewers | Native GFM Markdown parser, KaTeX-subset Unicode math, Mermaid flowchart/sequence parser & layered layout, JSON/YAML/TOML tree, CSV table |

## Building & Running

```bash
# Run all unit tests across the workspace
cargo test --workspace

# Build and launch Blur on the current directory (or pass a workspace path)
cargo run -p blur -- /path/to/project
```

Configuration lives in `~/.config/blur/config.toml` (user) layered over `.blur/config.toml` (workspace).

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+K` / `Ctrl+Shift+P` | Command Palette |
| `Ctrl+P` | Quick File Open |
| `Ctrl+Shift+F` | Search in Project |
| `Ctrl+B` | Toggle File Explorer Sidebar |
| `` Ctrl+` `` | Toggle Integrated GPU Terminal |
| `Ctrl+S` | Save Active File |
| `Ctrl+F` | Find in Active Buffer |
| `Ctrl+Space` | Trigger LSP Autocomplete |
| `Ctrl+Shift+I` / `K` (Vim) | LSP Hover |
| `F12` / `gd` (Vim) | Go to Definition |
| `Ctrl+,` | System Settings & Theme Studio |
| `Ctrl+Q` | Quit |

## Documentation

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — system architecture and crate boundaries
- [`docs/CONTRACTS.md`](docs/CONTRACTS.md) — trait contracts between layers

## License

Licensed under either of [Apache License, Version 2.0](http://www.apache.org/licenses/LICENSE-2.0) or the MIT license (`MIT OR Apache-2.0`, see `Cargo.toml`), at your option.
