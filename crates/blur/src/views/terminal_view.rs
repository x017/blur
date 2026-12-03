//! Native GPU-rendered integrated terminal panel backed by `blur_terminal`.

use std::path::PathBuf;
use std::time::Duration;

use blur_terminal::{encode_key, TermColor, Terminal, TerminalOptions};
use blur_theme::Theme;
use gpui::{
    div, prelude::*, px, rgb, ClipboardItem, Context, EventEmitter, FocusHandle, Focusable,
    FontStyle, FontWeight, Hsla, KeyDownEvent, MouseButton, MouseDownEvent, ScrollDelta,
    ScrollWheelEvent, Window,
};

/// A native GPUI terminal emulator view.
pub struct TerminalView {
    focus_handle: FocusHandle,
    terminal: Option<Terminal>,
    cwd: PathBuf,
    error: Option<String>,
    /// Typeface override pushed from Settings (None = theme mono font).
    font_family: Option<String>,
    /// Cell size in points pushed from Settings (12.0 until first push).
    font_size: f32,
    /// Shell profile used the next time a PTY is spawned.
    profile: TerminalProfile,
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// Shell configuration used for newly spawned PTYs (`terminal.shell` / `args` / `env`).
#[derive(Clone, Default)]
pub struct TerminalProfile {
    pub shell: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Events emitted by [`TerminalView`].
#[derive(Debug, Clone)]
pub enum TerminalEvent {
    /// A primary-modifier keystroke the terminal did not handle, forwarded to
    /// the shell so global shortcuts (Ctrl+K palette, etc.) work while the
    /// terminal holds focus.
    GlobalShortcut {
        key: String,
        shift: bool,
        alt: bool,
        ctrl: bool,
    },
}

impl EventEmitter<TerminalEvent> for TerminalView {}

impl TerminalView {
    pub fn new(cwd: PathBuf, profile: TerminalProfile, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            focus_handle: cx.focus_handle(),
            terminal: None,
            cwd,
            error: None,
            font_family: None,
            font_size: 12.0,
            profile,
        };
        this.spawn_shell(cx);
        this
    }

    /// Typeface + cell size pushed by the app shell on settings changes.
    pub fn set_font(&mut self, family: String, size: f32, cx: &mut Context<Self>) {
        self.font_family = Some(family);
        self.font_size = size.max(6.0);
        cx.notify();
    }

    pub fn spawn_shell(&mut self, cx: &mut Context<Self>) {
        let opts = TerminalOptions {
            shell: self.profile.shell.clone(),
            args: self.profile.args.clone(),
            env: self.profile.env.clone(),
            cwd: Some(self.cwd.clone()),
            cols: 120,
            rows: 16,
            ..Default::default()
        };
        match Terminal::spawn(opts, || {}) {
            Ok(term) => {
                self.terminal = Some(term);
                self.error = None;
                // Poll terminal snapshot at ~30fps while alive. When the shell
                // exits, drop the dead terminal so the view shows "Terminal
                // closed." instead of a frozen, cursorless buffer.
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(33))
                            .await;
                        let keep_going = this
                            .update(cx, |view, cx| {
                                cx.notify();
                                match view.terminal.as_ref() {
                                    Some(t) if t.is_alive() => true,
                                    Some(_) => {
                                        view.terminal = None;
                                        false
                                    }
                                    None => false,
                                }
                            })
                            .unwrap_or(false);
                        if !keep_going {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(err) => {
                self.error = Some(format!("Failed to spawn terminal: {err}"));
            }
        }
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window) {
        window.focus(&self.focus_handle);
    }

    #[allow(dead_code)]
    pub fn is_alive(&self) -> bool {
        self.terminal.as_ref().map(|t| t.is_alive()).unwrap_or(false)
    }

    /// Write a raw command (with trailing newline) to the PTY, as if typed.
    /// Used by Python IDE actions (Run File, REPL, Ruff, Pip) to drive the
    /// integrated terminal. Returns `false` when no terminal is spawned.
    pub fn write_command(&mut self, command: &str) -> bool {
        match &self.terminal {
            Some(term) if term.is_alive() => {
                term.write(command.as_bytes());
                true
            }
            _ => false,
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(term) = &self.terminal else { return };
        let ks = &event.keystroke;

        // Paste with Ctrl+Shift+V
        if (ks.modifiers.control || ks.modifiers.platform)
            && ks.modifiers.shift
            && ks.key.eq_ignore_ascii_case("v")
        {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                term.paste(&text);
                cx.notify();
            }
            return;
        }

        // Forward shell global shortcuts (palette, finder, scale, quit) to the
        // shell instead of writing them to the PTY.
        let primary_mod = ks.modifiers.control || ks.modifiers.platform;
        if primary_mod && is_shell_global_key(&ks.key) {
            cx.emit(TerminalEvent::GlobalShortcut {
                key: ks.key.clone(),
                shift: ks.modifiers.shift,
                alt: ks.modifiers.alt,
                ctrl: true,
            });
            return;
        }

        let app_cursor = term.mode().app_cursor;
        if let Some(bytes) = encode_key(
            &ks.key,
            ks.modifiers.control,
            ks.modifiers.alt,
            ks.modifiers.shift,
            app_cursor,
        ) {
            term.write(&bytes);
            term.scroll_to_bottom();
            cx.notify();
        } else if !ks.modifiers.control && !ks.modifiers.alt {
            if let Some(ch) = ks.key_char.as_deref() {
                if !ch.is_empty() {
                    term.write(ch.as_bytes());
                    term.scroll_to_bottom();
                    cx.notify();
                }
            }
        }
    }

    fn on_scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(term) = &self.terminal {
            let lines = match event.delta {
                ScrollDelta::Lines(pt) => (pt.y * 3.0).round() as i32,
                ScrollDelta::Pixels(pt) => (f32::from(pt.y) / 16.0).round() as i32,
            };
            term.scroll(lines);
            cx.notify();
        }
    }

    fn on_mouse_down(
        &mut self,
        _ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        cx.notify();
    }

    #[allow(dead_code)]
    pub fn copy_visible(&self, cx: &mut Context<Self>) {
        if let Some(term) = &self.terminal {
            let snap = term.snapshot();
            let text = snap
                .lines
                .iter()
                .map(|row| {
                    row.iter()
                        .filter(|c| !c.wide_spacer)
                        .map(|c| c.ch)
                        .collect::<String>()
                        .trim_end()
                        .to_string()
                })
                .collect::<Vec<_>>()
                .join("\n");
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }
}

/// Keys the app shell handles globally with a primary modifier. The terminal
/// forwards these to the shell instead of sending them to the PTY.
fn is_shell_global_key(key: &str) -> bool {
    matches!(
        key,
        "k" | "n" | "o" | "p" | "f" | "b" | "`" | "," | "q" | "=" | "+" | "-" | "0"
    )
}

fn resolve_term_color(color: TermColor, theme: &Theme, is_bg: bool) -> Hsla {
    match color {
        TermColor::Default => {
            if is_bg {
                theme.term_bg
            } else {
                theme.term_fg
            }
        }
        TermColor::DefaultBg => theme.term_bg,
        TermColor::Cursor => theme.term_cursor,
        TermColor::Named(idx) => theme.term_ansi[(idx as usize).min(15)],
        TermColor::Indexed(idx) => {
            if (idx as usize) < 16 {
                theme.term_ansi[idx as usize]
            } else if idx < 232 {
                let n = idx - 16;
                let r = (n / 36) * 51;
                let g = ((n / 6) % 6) * 51;
                let b = (n % 6) * 51;
                let hex = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                rgb(hex).into()
            } else {
                let gray = 8 + (idx - 232) * 10;
                let hex = ((gray as u32) << 16) | ((gray as u32) << 8) | (gray as u32);
                rgb(hex).into()
            }
        }
        TermColor::Rgb(r, g, b) => {
            let hex = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
            rgb(hex).into()
        }
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::global(cx).clone();
        let focused = self.focus_handle.is_focused(window);

        let body = if let Some(err) = &self.error {
            div()
                .p(px(12.0))
                .text_size(px(12.0))
                .text_color(theme.error)
                .child(err.clone())
                .into_any_element()
        } else if let Some(term) = &self.terminal {
            let snap = term.snapshot();
            let cell = self.font_size;
            // Row height in points; captured before the inner cell loop, where
            // the loop variable `cell` shadows the font-size with a `&TermCell`.
            let row_h = cell * 1.35;
            let mut rows = Vec::with_capacity(snap.lines.len());

            for (row_idx, row) in snap.lines.iter().enumerate() {
                // Group contiguous cells with identical style into runs for fast rendering
                let mut runs = Vec::new();
                let mut cur_text = String::new();
                let mut cur_fg = theme.term_fg;
                let mut cur_bg = theme.term_bg;
                let mut cur_bold = false;
                let mut cur_italic = false;

                for (col_idx, cell) in row.iter().enumerate() {
                    if cell.wide_spacer {
                        continue;
                    }
                    let is_cursor = focused
                        && snap.display_offset == 0
                        && snap.cursor == Some((col_idx, row_idx));

                    let (mut fg, mut bg) = (
                        resolve_term_color(cell.fg, &theme, false),
                        resolve_term_color(cell.bg, &theme, true),
                    );
                    if cell.inverse {
                        std::mem::swap(&mut fg, &mut bg);
                    }

                    // A focused cursor cell is drawn as a thin vertical caret
                    // bar overlaid on the character (not an inverted block), so
                    // the caret is always visible regardless of cell content.
                    if is_cursor {
                        // Flush the run accumulated before the cursor cell.
                        if !cur_text.is_empty() {
                            runs.push(
                                div()
                                    .when(cur_bg != theme.term_bg, |d| d.bg(cur_bg))
                                    .text_color(cur_fg)
                                    .when(cur_bold, |d| d.font_weight(FontWeight::BOLD))
                                    .when(cur_italic, |d| d.italic())
                                    .child(std::mem::take(&mut cur_text)),
                            );
                        }
                        runs.push(
                            div()
                                .relative()
                                .h(px(row_h))
                                .flex()
                                .items_center()
                                // The character renders first so the caret bar
                                // (painted after) sits on top of its left edge.
                                .child(
                                    div()
                                        .text_color(fg)
                                        .when(cell.bold, |d| d.font_weight(FontWeight::BOLD))
                                        .when(cell.italic, |d| d.italic())
                                        .child(cell.ch.to_string()),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(0.0))
                                        .top(px(0.0))
                                        .bottom(px(0.0))
                                        .w(px(2.0))
                                        .bg(theme.term_cursor),
                                ),
                        );
                        // Reset run state so the next cell starts a fresh run.
                        cur_text.clear();
                        cur_fg = fg;
                        cur_bg = bg;
                        cur_bold = cell.bold;
                        cur_italic = cell.italic;
                        continue;
                    }

                    if !cur_text.is_empty()
                        && (fg != cur_fg
                            || bg != cur_bg
                            || cell.bold != cur_bold
                            || cell.italic != cur_italic)
                    {
                        runs.push(
                            div()
                                .when(cur_bg != theme.term_bg, |d| d.bg(cur_bg))
                                .text_color(cur_fg)
                                .when(cur_bold, |d| d.font_weight(FontWeight::BOLD))
                                .when(cur_italic, |d| d.italic())
                                .child(std::mem::take(&mut cur_text)),
                        );
                    }
                    if cur_text.is_empty() {
                        cur_fg = fg;
                        cur_bg = bg;
                        cur_bold = cell.bold;
                        cur_italic = cell.italic;
                    }
                    cur_text.push(cell.ch);
                }
                if !cur_text.is_empty() {
                    let trimmed = cur_text.trim_end();
                    let out = if trimmed.is_empty() && cur_bg == theme.term_bg {
                        " ".to_string()
                    } else {
                        cur_text
                    };
                    runs.push(
                        div()
                            .when(cur_bg != theme.term_bg, |d| d.bg(cur_bg))
                            .text_color(cur_fg)
                            .when(cur_bold, |d| d.font_weight(FontWeight::BOLD))
                            .when(cur_italic, |d| d.italic())
                            .child(out),
                    );
                }

                rows.push(
                    div()
                        .w_full()
                        .h(px(cell * 1.35))
                        .flex()
                        .items_center()
                        .text_size(px(cell))
                        .children(runs),
                );
            }

            div()
                .size_full()
                .px(px(10.0))
                .py(px(6.0))
                .flex()
                .flex_col()
                .overflow_hidden()
                .children(rows)
                .into_any_element()
        } else {
            div()
                .p(px(12.0))
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child("Terminal closed.")
                .into_any_element()
        };

        // Keep FontStyle referenced cleanly
        let _ = FontStyle::Normal;

        div()
            .id("terminal-surface")
            .size_full()
            .bg(theme.term_bg)
            .font_family(
                self.font_family
                    .clone()
                    .filter(|f| !f.trim().is_empty())
                    .unwrap_or_else(|| theme.mono_font.clone()),
            )
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_scroll_wheel(cx.listener(Self::on_scroll_wheel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .child(body)
    }
}
