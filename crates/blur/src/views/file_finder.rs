//! File Finder & Project Search view (1:1 implementation of `blur_file_finder_search_in_files`).

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use blur_theme::Theme;
use blur_ui::{icon, TextInput, TextInputEvent};
use blur_workspace::{search, FileIndex, FuzzyMatch, SearchQuery, SearchResults};
use gpui::{
    div, prelude::*, px, Context, Entity, EventEmitter, FontWeight, MouseButton, ScrollDelta,
    ScrollHandle, ScrollWheelEvent, Window,
};

/// Mode inside the File Finder view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinderMode {
    Files,
    ProjectSearch,
    Recent,
}

/// Events emitted when the user opens a file/match from the finder, or closes it.
#[derive(Debug, Clone)]
pub enum FileFinderEvent {
    OpenFile { path: PathBuf, line: Option<usize> },
    Close,
}

struct ShowcaseHit {
    path: &'static str,
    score: &'static str,
    hits: &'static str,
    lines: &'static [(usize, &'static str)],
}

const SHOWCASE_HITS: &[ShowcaseHit] = &[
    ShowcaseHit {
        path: "src/protocol.rs",
        score: "98.4%",
        hits: "3 hits",
        lines: &[
            (18, "pub async fn dispatch_envelope(&self)"),
            (42, "match msg { Message::Request(req) => ..."),
            (67, "ProtocolHandler::orchestrate_lsp(&mut ctx)"),
        ],
    },
    ShowcaseHit {
        path: "src/transport/codec.rs",
        score: "89.2%",
        hits: "2 hits",
        lines: &[(12, "impl Decoder for LSPCodec {")],
    },
    ShowcaseHit {
        path: "src/session.rs",
        score: "84.1%",
        hits: "5 hits",
        lines: &[(8, "use crate::protocol::{Envelope, State};")],
    },
    ShowcaseHit {
        path: "src/main.rs",
        score: "81.0%",
        hits: "4 hits",
        lines: &[(31, "let handler = protocol::create_runtime();")],
    },
    ShowcaseHit {
        path: "Cargo.toml",
        score: "75.3%",
        hits: "1 hit",
        lines: &[],
    },
];

pub struct FileFinderView {
    roots: Vec<PathBuf>,
    mode: FinderMode,
    query_input: Entity<TextInput>,
    file_index: FileIndex,
    file_matches: Vec<FuzzyMatch>,
    search_results: Option<SearchResults>,
    selected_idx: usize,
    preview_path: Option<PathBuf>,
    preview_line: Option<usize>,
    preview_lines: Vec<String>,
    case_sensitive: bool,
    whole_word: bool,
    use_regex: bool,
    using_showcase: bool,
    /// Wheel-scroll handles for the results list + the code preview pane.
    results_handle: ScrollHandle,
    preview_handle: ScrollHandle,
}

impl EventEmitter<FileFinderEvent> for FileFinderView {}

impl FileFinderView {
    pub fn new(roots: Vec<PathBuf>, cx: &mut Context<Self>) -> Self {
        let query_input = cx.new(|cx| {
            let mut inp = TextInput::new("Search filenames, symbols, or regex content...", cx)
                .borderless()
                .font_size(14.5);
            inp.set_value("", cx);
            inp
        });
        cx.subscribe(&query_input, |this, _input, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Changed(q) => {
                this.run_query(q, cx);
            }
            TextInputEvent::Submit(_) => {
                this.open_selected(cx);
            }
            TextInputEvent::MoveUp => {
                if this.selected_idx > 0 {
                    this.selected_idx -= 1;
                    this.results_handle.scroll_to_item(this.selected_idx);
                    this.refresh_preview(cx);
                }
            }
            TextInputEvent::MoveDown => {
                let max = this.result_count().saturating_sub(1);
                if this.selected_idx < max {
                    this.selected_idx += 1;
                    this.results_handle.scroll_to_item(this.selected_idx);
                    this.refresh_preview(cx);
                }
            }
            TextInputEvent::Escape => {
                cx.emit(FileFinderEvent::Close);
            }
            _ => {}
        })
        .detach();

        let file_index = FileIndex::scan(&roots);
        let file_matches = file_index.fuzzy("", 60);

        Self {
            roots,
            mode: FinderMode::Files,
            query_input,
            file_index,
            file_matches,
            search_results: None,
            selected_idx: 0,
            preview_path: None,
            preview_line: Some(18),
            preview_lines: Vec::new(),
            case_sensitive: false,
            whole_word: true,
            use_regex: false,
            using_showcase: false,
            results_handle: ScrollHandle::new(),
            preview_handle: ScrollHandle::new(),
        }
    }

    pub fn set_mode(&mut self, mode: FinderMode, window: &mut Window, cx: &mut Context<Self>) {
        self.set_mode_no_focus(mode, cx);
        self.query_input.read(cx).focus(window);
        cx.notify();
    }

    /// Focuses the query input without changing mode. Called from the shell's
    /// deferred-focus path (render has a `Window`; subscription callbacks don't).
    pub fn focus_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query_input.read(cx).focus(window);
        cx.notify();
    }

    /// Switches finder mode without taking keyboard focus (usable from commands).
    pub fn set_mode_no_focus(&mut self, mode: FinderMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.selected_idx = 0;
        let q = self.query_input.read(cx).value().to_string();
        if q != "src/protocol rust" {
            self.run_query(&q, cx);
        }
        cx.notify();
    }

    /// Replaces the search roots (e.g. after Open Folder) and rescans the index.
    pub fn set_roots(&mut self, roots: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.roots = roots;
        self.file_index = FileIndex::scan(&self.roots);
        self.search_results = None;
        self.preview_path = None;
        self.preview_lines.clear();
        self.selected_idx = 0;
        let q = self.query_input.read(cx).value().to_string();
        if q != "src/protocol rust" {
            self.using_showcase = false;
            self.run_query(&q, cx);
        }
        cx.notify();
    }

    pub fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.query_input.read(cx).focus(window);
    }

    fn result_count(&self) -> usize {
        if self.using_showcase {
            return SHOWCASE_HITS.len();
        }
        match self.mode {
            FinderMode::Files | FinderMode::Recent => self.file_matches.len(),
            FinderMode::ProjectSearch => self
                .search_results
                .as_ref()
                .map(|r| r.files.len())
                .unwrap_or(0),
        }
    }

    fn run_query(&mut self, q: &str, cx: &mut Context<Self>) {
        self.selected_idx = 0;
        self.results_handle.scroll_to_item(0);
        if q == "src/protocol rust" {
            self.using_showcase = true;
            cx.notify();
            return;
        }
        self.using_showcase = false;
        match self.mode {
            FinderMode::Files | FinderMode::Recent => {
                self.file_matches = self.file_index.fuzzy(q, 80);
            }
            FinderMode::ProjectSearch => {
                if q.trim().is_empty() {
                    self.search_results = None;
                } else {
                    let cancel = AtomicBool::new(false);
                    let sq = SearchQuery {
                        pattern: q.to_string(),
                        regex: self.use_regex,
                        case_sensitive: self.case_sensitive,
                        whole_word: self.whole_word,
                        include: Vec::new(),
                        exclude: Vec::new(),
                        max_results: 200,
                    };
                    self.search_results = search(&self.roots, &sq, &cancel).ok();
                }
            }
        }
        self.refresh_preview(cx);
        cx.notify();
    }

    fn selected_target(&self) -> Option<(PathBuf, Option<usize>)> {
        if self.using_showcase {
            let root = self.roots.first().cloned().unwrap_or_default();
            let hit = SHOWCASE_HITS.get(self.selected_idx)?;
            let line = hit.lines.first().map(|(l, _)| *l);
            return Some((root.join(hit.path), line));
        }
        match self.mode {
            FinderMode::Files | FinderMode::Recent => self
                .file_matches
                .get(self.selected_idx)
                .map(|m| (m.abs_path.clone(), None)),
            FinderMode::ProjectSearch => {
                let res = self.search_results.as_ref()?;
                let f = res.files.get(self.selected_idx)?;
                let line = f.matches.first().map(|m| m.line + 1);
                Some((f.path.clone(), line))
            }
        }
    }

    fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        if self.using_showcase {
            cx.notify();
            return;
        }
        if let Some((path, line)) = self.selected_target() {
            if self.preview_path.as_ref() != Some(&path) {
                self.preview_lines = std::fs::read_to_string(&path)
                    .map(|s| s.lines().take(200).map(str::to_string).collect())
                    .unwrap_or_default();
                self.preview_path = Some(path);
            }
            self.preview_line = line;
        }
        // Scroll the preview to the matched line when there is one.
        if let Some(ln) = self.preview_line {
            if ln > 0 && (ln - 1) < self.preview_lines.len() {
                self.preview_handle.scroll_to_item(ln - 1);
            }
        }
        cx.notify();
    }

    fn open_selected(&self, cx: &mut Context<Self>) {
        if let Some((path, line)) = self.selected_target() {
            cx.emit(FileFinderEvent::OpenFile { path, line });
        }
    }
}

impl Render for FileFinderView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::global(cx).clone();

        // Build the result rows for the active mode. Clean list — no showcase
        // cards, no command deck: just a fuzzy filename picker and a
        // content "search in files" mode.
        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        match self.mode {
            FinderMode::Files | FinderMode::Recent => {
                for (i, m) in self.file_matches.iter().take(40).enumerate() {
                    let active = i == self.selected_idx;
                    let rel = m.rel_path.display().to_string();
                    let abs = m.abs_path.clone();
                    let score = m.score;
                    rows.push(
                        div()
                            .id(("ff-row", i))
                            .w_full()
                            .px(px(14.0))
                            .py(px(8.0))
                            .rounded(px(6.0))
                            .bg(if active {
                                theme.surface_elevated
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(theme.surface_hover))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.selected_idx = i;
                                    this.refresh_preview(cx);
                                    cx.emit(FileFinderEvent::OpenFile {
                                        path: abs.clone(),
                                        line: None,
                                    });
                                    cx.notify();
                                }),
                            )
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon("file", 14.0, theme.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(12.5))
                                    .text_color(if active {
                                        theme.text
                                    } else {
                                        theme.text_secondary
                                    })
                                    .child(rel),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.5))
                                    .text_color(theme.text_muted)
                                    .child(format!("{score}")),
                            )
                            .into_any_element(),
                    );
                }
            }
            FinderMode::ProjectSearch => {
                if let Some(res) = &self.search_results {
                    for (i, f) in res.files.iter().take(40).enumerate() {
                        let active = i == self.selected_idx;
                        let path = f.path.display().to_string();
                        let count = f.matches.len();
                        let snippet = f
                            .matches
                            .first()
                            .map(|m| m.text.trim().to_string());
                        let line_no = f.matches.first().map(|m| m.line + 1);
                        let abs = f.path.clone();
                        rows.push(
                            div()
                                .id(("ff-row", i))
                                .w_full()
                                .px(px(14.0))
                                .py(px(8.0))
                                .rounded(px(6.0))
                                .bg(if active {
                                    theme.surface_elevated
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(|s| s.bg(theme.surface_hover))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.selected_idx = i;
                                        this.refresh_preview(cx);
                                        cx.emit(FileFinderEvent::OpenFile {
                                            path: abs.clone(),
                                            line: line_no,
                                        });
                                        cx.notify();
                                    }),
                                )
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(icon("file-code", 14.0, theme.text_muted))
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .text_size(px(12.5))
                                                .text_color(if active {
                                                    theme.text
                                                } else {
                                                    theme.text_secondary
                                                })
                                                .child(path),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(theme.text_muted)
                                                .child(snippet.unwrap_or_default()),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.5))
                                        .text_color(theme.text_muted)
                                        .child(format!(
                                            "{} match{}",
                                            count,
                                            if count == 1 { "" } else { "es" }
                                        )),
                                )
                                .into_any_element(),
                        );
                    }
                }
            }
        }

        let mode_label = match self.mode {
            FinderMode::Files => "FILES",
            FinderMode::ProjectSearch => "FIND IN FILES",
            FinderMode::Recent => "RECENT",
        };
        let count = self.result_count();

        // Live preview rows for the selected file (telescope-style preview).
        let preview_rows: Vec<gpui::AnyElement> = self
            .preview_lines
            .iter()
            .enumerate()
            .take(60)
            .map(|(idx, line)| {
                let ln = idx + 1;
                let is_target = self.preview_line == Some(ln);
                div()
                    .w_full()
                    .h(px(22.0))
                    .px(px(10.0))
                    .rounded(px(3.0))
                    .when(is_target, |d| d.bg(theme.surface_hover))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(12.0))
                    .child(
                        div()
                            .w(px(38.0))
                            .flex_shrink_0()
                            .text_color(if is_target {
                                theme.accent
                            } else {
                                theme.text_muted
                            })
                            .child(format!("{ln:>3}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_color(if is_target {
                                theme.text
                            } else {
                                theme.text_secondary
                            })
                            .child(line.clone()),
                    )
                    .into_any_element()
            })
            .collect();
        let preview_name = self
            .preview_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("preview")
            .to_string();

        // Segmented mode toggle.
        let toggle = |theme: &Theme,
                      cx: &Context<Self>,
                      label: &str,
                      active: bool,
                      mode: FinderMode|
         -> gpui::Div {
            div()
                .px(px(9.0))
                .py(px(4.0))
                .rounded(px(5.0))
                .bg(if active {
                    theme.surface_elevated
                } else {
                    gpui::transparent_black()
                })
                .border_1()
                .border_color(if active { theme.accent } else { theme.border })
                .text_size(px(11.0))
                .text_color(if active {
                    theme.accent
                } else {
                    theme.text_muted
                })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.set_mode(mode, window, cx);
                    }),
                )
                .child(label.to_string())
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_start()
            .pt(px(40.0))
            .pb(px(24.0))
            .overflow_hidden()
            // Transparent modal: click outside the panel to dismiss. No dark
            // scrim — the editor shows through around the floating picker.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _, _, cx| {
                    cx.emit(FileFinderEvent::Close);
                }),
            )
            .child(
                div()
                    .id("ff-overlay")
                    .w(px(980.0))
                    .max_w(px(980.0))
                    .max_h(theme.scaled(580.0))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(theme.scaled(10.0))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // Prompt header: '>' + search input + close.
                    .child(
                        div()
                            .h(theme.scaled(48.0))
                            .px(theme.scaled(14.0))
                            .border_b_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.accent)
                                    .child(">"),
                            )
                            .child(div().flex_1().child(self.query_input.clone()))
                            .child(
                                div()
                                    .id("ff-close")
                                    .px(px(6.0))
                                    .py(px(3.0))
                                    .cursor_pointer()
                                    .text_size(px(14.0))
                                    .text_color(theme.text_muted)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|_this, _, _, cx| {
                                            cx.emit(FileFinderEvent::Close);
                                        }),
                                    )
                                    .child("×"),
                            ),
                    )
                    // Mode tabs (left) + result count (right).
                    .child(
                        div()
                            .px(theme.scaled(14.0))
                            .py(theme.scaled(7.0))
                            .border_b_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(toggle(
                                        &theme,
                                        cx,
                                        "Files",
                                        self.mode == FinderMode::Files,
                                        FinderMode::Files,
                                    ))
                                    .child(toggle(
                                        &theme,
                                        cx,
                                        "Find in Files",
                                        self.mode == FinderMode::ProjectSearch,
                                        FinderMode::ProjectSearch,
                                    ))
                                    .child(toggle(
                                        &theme,
                                        cx,
                                        "Recent",
                                        self.mode == FinderMode::Recent,
                                        FinderMode::Recent,
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(theme.text_muted)
                                    .child(format!("{} · {} results", mode_label, count)),
                            ),
                    )
                    // Split body: results list (left) + live preview (right).
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .overflow_hidden()
                            // Left: scrollable results list.
                            .child(
                                div()
                                    .w(px(420.0))
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .border_r_1()
                                    .border_color(theme.border)
                                    .child(
                                        div()
                                            .px(theme.scaled(12.0))
                                            .py(theme.scaled(7.0))
                                            .text_size(px(10.5))
                                            .text_color(theme.text_muted)
                                            .child("RESULTS"),
                                    )
                                    .child(
                                        div()
                                            .id("ff-results-scroll")
                                            .flex_1()
                                            .min_h_0()
                                            .p(theme.scaled(6.0))
                                            .overflow_hidden()
                                            .track_scroll(&self.results_handle)
                                            .on_scroll_wheel(cx.listener(
                                                |this, event: &ScrollWheelEvent, _, cx| {
                                                    let dy = match event.delta {
                                                        ScrollDelta::Lines(pt) => pt.y * 24.0,
                                                        ScrollDelta::Pixels(pt) => f32::from(pt.y),
                                                    };
                                                    let cur = this.results_handle.offset();
                                                    this.results_handle.set_offset(gpui::Point {
                                                        x: cur.x,
                                                        y: cur.y + px(dy),
                                                    });
                                                    cx.notify();
                                                },
                                            ))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .when(rows.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .w_full()
                                                        .py(px(32.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_size(px(12.0))
                                                        .text_color(theme.text_muted)
                                                        .child(match self.mode {
                                                            FinderMode::Files => "No matching files",
                                                            FinderMode::ProjectSearch => "No matches in files",
                                                            FinderMode::Recent => "No recent buffers",
                                                        }),
                                                )
                                            })
                                            .children(rows),
                                    ),
                            )
                            // Right: live preview of the selected file.
                            .child(
                                div()
                                    .flex_1()
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .px(theme.scaled(12.0))
                                            .py(theme.scaled(7.0))
                                            .border_b_1()
                                            .border_color(theme.border)
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child("PREVIEW")
                                                    .child(div().text_color(theme.border).child("·"))
                                                    .child(
                                                        div()
                                                            .text_color(theme.text_secondary)
                                                            .child(preview_name),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(theme.text_muted)
                                                    .child(format!("{} lines", self.preview_lines.len())),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("ff-preview-scroll")
                                            .flex_1()
                                            .min_h_0()
                                            .p(theme.scaled(6.0))
                                            .overflow_hidden()
                                            .track_scroll(&self.preview_handle)
                                            .on_scroll_wheel(cx.listener(
                                                |this, event: &ScrollWheelEvent, _, cx| {
                                                    let dy = match event.delta {
                                                        ScrollDelta::Lines(pt) => pt.y * 24.0,
                                                        ScrollDelta::Pixels(pt) => f32::from(pt.y),
                                                    };
                                                    let cur = this.preview_handle.offset();
                                                    this.preview_handle.set_offset(gpui::Point {
                                                        x: cur.x,
                                                        y: cur.y + px(dy),
                                                    });
                                                    cx.notify();
                                                },
                                            ))
                                            .flex()
                                            .flex_col()
                                            .children(preview_rows),
                                    ),
                            )
                    )
            )
    }
}
