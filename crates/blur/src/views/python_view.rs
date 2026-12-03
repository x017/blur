//! Python IDE control panel.
//!
//! Shows the resolved interpreter + detected project, and exposes the
//! Python actions (Run File, REPL, Ruff check/format, Pip install) as
//! buttons. Each button emits a [`PythonViewEvent`] that the shell turns into
//! a command dispatched to the integrated terminal.

use blur_theme::Theme;
use blur_ui::{badge, button, kbd, section_label, BadgeTone, ButtonVariant};
use blur_utils::python::{Interpreter, InterpreterSource, PythonProject};
use gpui::{div, prelude::*, px, Context, FontWeight, Window};

/// A Python action triggered from the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PythonAction {
    RunFile,
    Repl,
    RuffCheck,
    RuffFormat,
    PipInstall,
}

/// Events emitted by [`PythonView`].
#[derive(Debug, Clone)]
pub enum PythonViewEvent {
    Action(PythonAction),
}

/// The Python IDE panel.
pub struct PythonView {
    interpreter: Option<Interpreter>,
    project: Option<PythonProject>,
}

impl PythonView {
    pub fn new(
        interpreter: Option<Interpreter>,
        project: Option<PythonProject>,
        _cx: &mut Context<Self>,
    ) -> Self {
        Self {
            interpreter,
            project,
        }
    }

    /// Replace the interpreter/project context (e.g. after a settings change).
    pub fn set_context(
        &mut self,
        interpreter: Option<Interpreter>,
        project: Option<PythonProject>,
        cx: &mut Context<Self>,
    ) {
        self.interpreter = interpreter;
        self.project = project;
        cx.notify();
    }

    fn source_badge(&self, theme: &Theme) -> gpui::Div {
        let (label, tone) = match self.interpreter.as_ref().map(|i| i.source) {
            Some(InterpreterSource::Venv) => ("VENV", BadgeTone::Success),
            Some(InterpreterSource::Configured) => ("CONFIGURED", BadgeTone::Accent),
            Some(InterpreterSource::Path) => ("PATH", BadgeTone::Neutral),
            None => ("NONE", BadgeTone::Error),
        };
        badge(label, tone, theme)
    }

    fn action_button(
        &self,
        id: &'static str,
        label: &'static str,
        variant: ButtonVariant,
        action: PythonAction,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        button(id, label, variant, theme).on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.cx_emit(action, cx);
            }),
        )
    }

    // Helper to emit without name collision; kept private.
    fn cx_emit(&mut self, action: PythonAction, cx: &mut Context<Self>) {
        cx.emit(PythonViewEvent::Action(action));
    }
}

impl gpui::EventEmitter<PythonViewEvent> for PythonView {}

impl Render for PythonView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::global(cx).clone();

        // ── Interpreter card ────────────────────────────────────────────
        let interp_body = match &self.interpreter {
            Some(interp) => div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .font_family(theme.mono_font.clone())
                                .text_size(px(12.5))
                                .text_color(theme.text_secondary)
                                .child(interp.display_name()),
                        )
                        .child(
                            div()
                                .text_size(px(10.5))
                                .text_color(theme.text_muted)
                                .child(interp.path.display().to_string()),
                        ),
                )
                .child(self.source_badge(&theme)),
            None => div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.error)
                        .child("No Python interpreter found"),
                )
                .child(badge("MISSING", BadgeTone::Error, &theme)),
        };

        // ── Project card ───────────────────────────────────────────────
        let project_body = match &self.project {
            Some(proj) => {
                let mut markers: Vec<gpui::Div> = Vec::new();
                if proj.has_pyproject {
                    markers.push(badge("pyproject", BadgeTone::Accent, &theme));
                }
                if proj.has_requirements {
                    markers.push(badge("requirements", BadgeTone::Neutral, &theme));
                }
                if proj.has_venv {
                    markers.push(badge("venv", BadgeTone::Success, &theme));
                }
                let version_text = proj
                    .version
                    .as_ref()
                    .map(|v| format!("  v{v}"))
                    .unwrap_or_default();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text)
                                    .child(format!("{}{}", proj.name, version_text)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .children(markers),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(theme.text_muted)
                            .child(proj.root.display().to_string()),
                    )
            }
            None => div()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child("No Python project detected in this workspace."),
        };

        // ── Actions ────────────────────────────────────────────────────
        let actions = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.action_button("py-run", "▶  Run File", ButtonVariant::Primary, PythonAction::RunFile, &theme, cx))
            .child(self.action_button("py-repl", "⌥  Open REPL", ButtonVariant::Secondary, PythonAction::Repl, &theme, cx))
            .child(self.action_button("py-ruff-check", "✓  Ruff: Check", ButtonVariant::Secondary, PythonAction::RuffCheck, &theme, cx))
            .child(self.action_button("py-ruff-format", "✶  Ruff: Format", ButtonVariant::Secondary, PythonAction::RuffFormat, &theme, cx))
            .child(self.action_button("py-pip", "＋  Pip Install…", ButtonVariant::Secondary, PythonAction::PipInstall, &theme, cx));

        div()
            .size_full()
            .bg(theme.surface)
            .flex()
            .flex_col()
            .overflow_hidden()
            // Sub-header
            .child(
                div()
                    .w_full()
                    .px(px(18.0))
                    .py(px(8.0))
                    .bg(theme.surface_panel)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_secondary)
                            .child("Python"),
                    )
                    .child(kbd("Ctrl+R", &theme)),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(18.0))
                    .px(px(18.0))
                    .py(px(16.0))
                    .child(section_label("INTERPRETER", &theme))
                    .child(interp_body)
                    .child(divide(&theme))
                    .child(section_label("PROJECT", &theme))
                    .child(project_body)
                    .child(divide(&theme))
                    .child(section_label("ACTIONS", &theme))
                    .child(actions)
                    .child(
                        div()
                            .mt(px(10.0))
                            .text_size(px(10.5))
                            .text_color(theme.text_muted)
                            .child(
                                "Actions run in the integrated terminal. \
                                 Set an interpreter in Settings > Python.",
                            ),
                    ),
            )
    }
}

fn divide(theme: &Theme) -> gpui::Div {
    div()
        .w_full()
        .h(px(1.0))
        .bg(Theme::with_alpha(theme.border_strong, 0.4))
}
