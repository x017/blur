//! Root GPUI application shell (`AppShell`) for Blur.
//!
//! Mac-native layout (design skill: macOS App Design) — translated to GPUI:
//! - Unified toolbar / title bar (Mac §3): sidebar toggle + workspace title
//!   (+ active-file breadcrumb) on the left; Command Palette (⌘K), Theme, and
//!   Settings (⌘,) as primary actions on the right. Hover on every control.
//! - Docked left file-explorer sidebar (Mac §2): 220pt, "FILES" section header,
//!   type-to-select filter, disclosure tree with hover + right-click context
//!   menus (Open / New File / Copy Path / Delete), translucent material bg.
//! - Center workspace switching between Editor (+ split preview), File Finder,
//!   Protocols & LSP, Utilities, Theme Studio, and Settings.
//! - Bottom status bar (Mac §10): mode · language · cursor · diagnostics · count.
//! - Collapsible integrated native GPU Terminal panel (slides up above status).
//! - Floating Command Palette (⌘K) & Theme Switcher overlays + toasts.
//!
//! Keyboard-first (Mac §5): ⌘K palette, ⌘, settings, ⌘B sidebar, ⌘P file
//! picker, ⌘Shift+F find-in-files, ⌘1/3/4/5 view switching, ⌘` terminal.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use blur_buffer::Buffer;
use blur_core::{CommandRegistry, ConfigStore};
use blur_editor::{EditorEvent, EditorView, GutterChangeKind};
use blur_extensions::{EditorContext, ExtensionHost, HostRequest, Permission};
use blur_lsp::{builtin_server_presets, LspEvent, LspManager, ServerConfig};
use blur_syntax::LanguageRegistry;
use blur_theme::{Theme, ThemeRegistry};
use blur_ui::{
    badge, button, icon, kbd, list_row, notification_toast, section_label, status_item, BadgeTone,
    ButtonVariant, NotificationItem, NotificationLevel, TextInput, TextInputEvent,
};
use blur_utils::python::{self, Interpreter, PythonProject};
use blur_workspace::{list_dir, ListOptions};
use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Entity, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, MouseButton, MouseDownEvent, ScrollDelta, ScrollHandle, ScrollWheelEvent, Window,
};

use crate::views::file_finder::{FileFinderEvent, FileFinderView, FinderMode};
use crate::views::lsp_view::LspView;
use crate::views::python_view::{PythonAction, PythonView, PythonViewEvent};
use crate::views::settings_view::{SettingsPatch, SettingsView, SettingsViewEvent};
use crate::views::terminal_view::{TerminalEvent, TerminalProfile, TerminalView};
use crate::views::theme_studio_view::{ThemeStudioEvent, ThemeStudioView};
use crate::views::utilities_view::UtilitiesView;
use crate::views::viewer_pane;

/// Top-level workspace modes (matching the 7 Stitch navigation tabs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceMode {
    Editor,
    FileFinder,
    Python,
    ProtocolsLsp,
    Utilities,
    Theme,
    Settings,
}

/// Floating modal overlay mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayMode {
    None,
    CommandPalette,
    ThemeSwitcher,
    NewFile,
    OpenFile,
    OpenFolder,
    OpenWorkspace,
    NewWorkspace,
}

struct TreeNode {
    name: String,
    path: PathBuf,
    is_dir: bool,
    depth: usize,
}

/// Right-click context menu state for sidebar file-tree rows (Mac §8).
/// Position is captured in window coordinates so the popover can be placed
/// at the cursor via an absolutely-positioned overlay.
struct CtxMenu {
    pos_x: f32,
    pos_y: f32,
    path: PathBuf,
    is_dir: bool,
}

pub struct AppShell {
    focus_handle: FocusHandle,
    workspace_root: PathBuf,
    config: ConfigStore,
    commands: CommandRegistry,
    lang_registry: Arc<LanguageRegistry>,
    lsp_manager: LspManager,
    /// Tokio runtime handle for background jobs (pip installs, etc.).
    tokio_handle: tokio::runtime::Handle,
    extension_host: ExtensionHost,

    // Layout state
    mode: WorkspaceMode,
    sidebar_visible: bool,
    terminal_visible: bool,
    preview_visible: bool,
    zen_mode: bool,
    expanded_dirs: HashSet<PathBuf>,
    tree_nodes: Vec<TreeNode>,
    /// Live query for the sidebar file-tree filter box.
    tree_query: String,
    /// Filter box shown above the sidebar directory tree.
    tree_filter: Entity<TextInput>,

    // Editor tabs
    tabs: Vec<Entity<EditorView>>,
    active_tab: usize,
    cursor_line: usize,
    cursor_col: usize,
    cursor_count: usize,

    // Sub-views
    file_finder: Entity<FileFinderView>,
    lsp_view: Entity<LspView>,
    python_view: Entity<PythonView>,
    utilities_view: Entity<UtilitiesView>,
    theme_studio_view: Entity<ThemeStudioView>,
    settings_view: Entity<SettingsView>,
    terminal_view: Option<Entity<TerminalView>>,

    // Python IDE context
    python_interpreter: Option<Interpreter>,
    python_project: Option<PythonProject>,
    /// Wheel-scroll handle for the sidebar directory tree.
    tree_handle: ScrollHandle,

    // Overlays
    overlay: OverlayMode,
    palette_input: Entity<TextInput>,
    palette_idx: usize,

    // Notifications
    notifications: Vec<NotificationItem>,
    next_notif_id: u64,
    /// Set once the Django / django-stubs setup hint has been shown this session.
    django_hinted: bool,
    /// True after the first render has given the shell root keyboard focus.
    focus_bootstrapped: bool,
    /// Set when an overlay closes on a path without a `Window` handle (the
    /// palette-input Escape subscription); the next render returns focus.
    restore_focus: bool,
    /// Overlay/terminal/finder focus requests raised from subscription
    /// callbacks (which have no `Window` access); applied at the top of `render`.
    pending_overlay_focus: bool,
    pending_terminal_focus: bool,
    pending_finder_focus: bool,
    /// Set when a tab switch should move keyboard focus into the active
    /// editor; applied at the top of `render` (key handlers may lack a Window).
    pending_editor_focus: bool,
    /// Right-click context menu for a sidebar file-tree row (window coords).
    ctx_menu: Option<CtxMenu>,
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    pub fn new(
        workspace_root: PathBuf,
        tokio_handle: tokio::runtime::Handle,
        config: ConfigStore,
        cx: &mut Context<Self>,
    ) -> Self {
        // Register bundled fonts (JetBrains Mono for editor/terminal, Geist for
        // UI chrome) before any view measures or paints text, so the configured
        // family names resolve instead of falling back to a system default.
        crate::assets::register_fonts(|fonts| cx.text_system().add_fonts(fonts))
            .expect("failed to register bundled fonts");

        let lang_registry = Arc::new(LanguageRegistry::new());
        let mut commands = CommandRegistry::with_defaults();

        // Build LSP server configs (presets + user overrides)
        let mut lsp_configs = builtin_server_presets();
        for (name, entry) in &config.settings().lsp.servers {
            if !entry.enabled {
                lsp_configs.retain(|c| c.name != *name);
                continue;
            }
            let cfg = ServerConfig {
                name: name.clone(),
                command: entry.command.clone(),
                args: entry.args.clone(),
                env: entry
                    .env
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
                languages: entry.languages.clone(),
                root_markers: entry.root_markers.clone(),
                initialization_options: entry.initialization_options_json(),
                settings: entry.settings_json(),
            };
            if let Some(slot) = lsp_configs.iter_mut().find(|c| c.name == *name) {
                *slot = cfg;
            } else {
                lsp_configs.push(cfg);
            }
        }
        // Django: aim the Python servers at the project virtualenv so
        // django-stubs (model fields, ORM managers) resolves from site-packages.
        if blur_lsp::detect_django(&workspace_root) {
            if let Some(venv) = blur_lsp::find_project_venv(&workspace_root) {
                if let Some(name) = venv.file_name() {
                    let venv_name = name.to_string_lossy().into_owned();
                    let settings = serde_json::json!({
                        "python": { "venvPath": ".", "venv": venv_name }
                    });
                    for cfg in &mut lsp_configs {
                        if (cfg.name == "pyright" || cfg.name == "basedpyright")
                            && cfg.settings.is_none()
                        {
                            cfg.settings = Some(settings.clone());
                        }
                    }
                }
            }
        }
        let lsp_manager = LspManager::new(tokio_handle.clone(), lsp_configs);

        // Load Lua extensions from workspace `extensions/` and `~/.config/blur/extensions/`
        let ext_dirs = vec![
            workspace_root.join("extensions"),
            blur_core::paths::extensions_dir(),
        ];
        let mut granted: HashMap<String, Vec<Permission>> = HashMap::new();
        granted.insert(
            "hello-blur".to_string(),
            vec![
                Permission::Commands,
                Permission::Keymap,
                Permission::Ui,
                Permission::WorkspaceRead,
            ],
        );
        let mut extension_host = ExtensionHost::new(ext_dirs, granted);
        extension_host.set_context(EditorContext {
            workspace_root: Some(workspace_root.clone()),
            active_path: None,
            active_text: None,
            selection: None,
        });
        let _ = extension_host.load_all();
        for req in extension_host.drain_requests() {
            if let HostRequest::RegisterCommand(reg) = req {
                commands.register(blur_core::commands::CommandMeta::new(
                    reg.id,
                    reg.title,
                    reg.category,
                ));
            }
        }
        let ext_names: Vec<String> = extension_host
            .list_info()
            .into_iter()
            .map(|e| e.manifest.name)
            .collect();

        // Sub-views
        let file_finder = cx.new(|cx| FileFinderView::new(vec![workspace_root.clone()], cx));
        cx.subscribe(&file_finder, |this, _, ev: &FileFinderEvent, cx| match ev {
            FileFinderEvent::OpenFile { path, line } => {
                this.open_path(path.clone(), *line, cx);
                this.mode = WorkspaceMode::Editor;
                cx.notify();
            }
            FileFinderEvent::Close => {
                this.mode = WorkspaceMode::Editor;
                cx.notify();
            }
        })
        .detach();

        let lsp_view = cx.new(|cx| LspView::new(lsp_manager.clone(), &workspace_root, cx));
        let utilities_view = cx.new(UtilitiesView::new);

        // ── Python IDE context ──────────────────────────────────────────
        // Resolve the interpreter (configured → venv → PATH) and detect the
        // project, then build the Python control panel.
        let py_settings = config.settings().python.clone();
        let python_interpreter = python::detect_interpreter(&workspace_root, py_settings.interpreter.as_deref());
        let python_project = python::detect_project(&workspace_root);
        let python_view = cx.new(|cx| {
            PythonView::new(python_interpreter.clone(), python_project.clone(), cx)
        });
        cx.subscribe(&python_view, |this, _, ev: &PythonViewEvent, cx| match ev {
            PythonViewEvent::Action(action) => {
                this.run_python_action(*action, cx);
            }
        })
        .detach();
        let theme_studio_view = cx.new(ThemeStudioView::new);
        cx.subscribe(&theme_studio_view, |this, _, ev: &ThemeStudioEvent, cx| match ev {
            ThemeStudioEvent::ThemeSelected(name) => {
                this.apply_theme(name, cx);
            }
            ThemeStudioEvent::Notification(msg) => {
                this.push_notification(msg.clone(), NotificationLevel::Success, cx);
            }
            ThemeStudioEvent::TabRadius(radius) => {
                let _ = this
                    .config
                    .set_user_value("ui.tab_radius", toml::Value::Float(*radius as f64));
                cx.notify();
            }
        })
        .detach();
        let settings_view = cx.new(|cx| SettingsView::new(&config, ext_names, cx));
        cx.subscribe(&settings_view, |this, sv, ev: &SettingsViewEvent, cx| match ev {
            SettingsViewEvent::SettingsChanged => {
                let patch = sv.read(cx).patch();
                this.apply_settings_patch(&patch, cx);
            }
            SettingsViewEvent::SaveNow => {
                let patch = sv.read(cx).patch();
                this.apply_settings_patch(&patch, cx);
                let path = this.config.user_path().display().to_string();
                this.push_notification(
                    format!("Configuration saved to {path}"),
                    NotificationLevel::Success,
                    cx,
                );
            }
            SettingsViewEvent::Notify(msg) => {
                this.push_notification(msg.clone(), NotificationLevel::Info, cx);
            }
            SettingsViewEvent::ThemeSelected(name) => {
                this.apply_theme(name, cx);
            }
        })
        .detach();

        // Sidebar file-tree filter
        let tree_filter = cx.new(|cx| {
            TextInput::new("Filter files\u{2026}", cx)
                .borderless()
                .font_size(12.0)
        });
        cx.subscribe(&tree_filter, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Changed(q) => {
                this.tree_query = q.clone();
                cx.notify();
            }
            TextInputEvent::Escape => {
                this.tree_filter.update(cx, |inp, cx| inp.clear(cx));
                this.tree_query.clear();
                cx.notify();
            }
            _ => {}
        })
        .detach();

        // Command palette input
        let palette_input = cx.new(|cx| {
            TextInput::new("Type a command or > theme...", cx)
                .borderless()
                .font_size(14.5)
        });
        cx.subscribe(&palette_input, |this, _, ev: &TextInputEvent, cx| match ev {
            TextInputEvent::Changed(_) => {
                this.palette_idx = 0;
                cx.notify();
            }
            TextInputEvent::MoveUp => {
                if this.palette_idx > 0 {
                    this.palette_idx -= 1;
                    cx.notify();
                }
            }
            TextInputEvent::MoveDown => {
                // Clamp to the number of rows the overlay actually renders.
                let max = match this.overlay {
                    OverlayMode::CommandPalette => {
                        let q = this.palette_input.read(cx).value().to_string();
                        this.commands.fuzzy_search(&q).len().min(12)
                    }
                    OverlayMode::ThemeSwitcher => {
                        let q = this.palette_input.read(cx).value().to_lowercase();
                        cx.global::<ThemeRegistry>()
                            .list()
                            .iter()
                            .filter(|t| q.is_empty() || t.name.to_lowercase().contains(&q))
                            .count()
                    }
                    OverlayMode::None => 0,
                    _ => 1,
                };
                if this.palette_idx + 1 < max {
                    this.palette_idx += 1;
                }
                cx.notify();
            }
            TextInputEvent::Escape => {
                this.overlay = OverlayMode::None;
                // No `Window` handle in this subscription — hand focus back on
                // the next render so shortcut keystrokes keep working.
                this.restore_focus = true;
                cx.notify();
            }
            TextInputEvent::Submit(_) => {
                this.execute_palette_selection(cx);
            }
            _ => {}
        })
        .detach();

        // Forward LSP diagnostics events into open editor tabs
        let mut lsp_events = lsp_manager.events();
        cx.spawn(async move |this, cx| {
            use futures::StreamExt;
            while let Some(ev) = lsp_events.next().await {
                if let LspEvent::Diagnostics {
                    uri, diagnostics, ..
                } = ev
                {
                    if let Some(path) = blur_lsp::url_to_path(&uri) {
                        let _ = this.update(cx, |shell, cx| {
                            for tab in &shell.tabs {
                                if tab.read(cx).path() == Some(path.as_path()) {
                                    tab.update(cx, |ed, cx| {
                                        ed.set_diagnostics(diagnostics.clone(), cx);
                                    });
                                }
                            }
                        });
                    }
                }
            }
        })
        .detach();

        let mut expanded_dirs = HashSet::new();
        expanded_dirs.insert(workspace_root.clone());

        let mut shell = Self {
            focus_handle: cx.focus_handle(),
            workspace_root: workspace_root.clone(),
            config,
            commands,
            lang_registry,
            lsp_manager,
            tokio_handle,
            extension_host,
            mode: WorkspaceMode::Editor,
            sidebar_visible: true,
            terminal_visible: false,
            preview_visible: false,
            zen_mode: false,
            expanded_dirs,
            tree_nodes: Vec::new(),
            tree_query: String::new(),
            tree_filter,
            tabs: Vec::new(),
            active_tab: 0,
            cursor_line: 0,
            cursor_col: 0,
            cursor_count: 1,
            file_finder,
            lsp_view,
            python_view,
            utilities_view,
            theme_studio_view,
            settings_view,
            terminal_view: None,
            python_interpreter,
            python_project,
            tree_handle: ScrollHandle::new(),
            overlay: OverlayMode::None,
            palette_input,
            palette_idx: 0,
            notifications: Vec::new(),
            next_notif_id: 1,
            django_hinted: false,
            focus_bootstrapped: false,
            restore_focus: false,
            pending_overlay_focus: false,
            pending_terminal_focus: false,
            pending_finder_focus: false,
            pending_editor_focus: false,
            ctx_menu: None,
        };

        shell.rebuild_tree();

        // Populate the exact 1:1 Stitch Focused Editor showcase buffer (`src/protocol.rs`) as primary tab,
        // plus real workspace files as background tabs so `4 tabs` and instant editing work out of the box.
        let protocol_rs_code = "\
use std::sync::Arc;\n\
use tokio::sync::mpsc;\n\
use lsp_types::notification::*;\n\
use crate::transport::{Stream, Result, Message};\n\
\n\
// ProtocolHandler orchestrates non-blocking bidirectional LSP frame\n\
// dispatch over bounded ring buffers with deterministic backpressure.\n\
pub struct ProtocolHandler<T: Stream> {\n\
    transport: Arc<T>,\n\
    inbound_tx: mpsc::Sender<Message>,\n\
    max_capacity: usize,\n\
}\n\
\n\
impl<T> ProtocolHandler<T> where T: Stream + Send + Sync + 'static {\n\
    pub fn new(transport: T, capacity: usize) -> Self {\n\
        let (tx, _rx) = mpsc::channel(capacity);\n\
        Self {\n\
            transport: Arc::new(transport),\n\
            inbound_tx: tx,\n\
            max_capacity: capacity,\n\
        }\n\
    }\n\
\n\
    pub async fn dispatch_envelope(&mut self, msg: Message) -> Result<()> {\n\
        match msg {\n\
            Message::Request(req) => {\n\
                // Yield executor slot to prioritize downstream batch ingestion\n\
                tokio::task::yield_now().await;\n\
                self.inbound_tx.send(Message::Request(req)).await?;\n\
            },\n\
            Message::Notification(notif) => {\n\
                self.transport.write_notification(&notif).await?;\n\
            },\n\
        }\n\
\n\
        Ok(())\n\
    }\n\
}";
        let mut proto_buf = Buffer::from_text(protocol_rs_code);
        proto_buf.set_path(workspace_root.join("src/protocol.rs"));
        let lr = shell.lang_registry.clone();
        let ed_settings = shell.config.settings().editor.clone();
        let proto_ed = cx.new(|cx| {
            let mut ed = EditorView::new(proto_buf, lr, ed_settings, cx);
            ed.set_gutter_changes(
                [
                    (6, GutterChangeKind::Modified),
                    (7, GutterChangeKind::Modified),
                    (8, GutterChangeKind::Modified),
                ],
                cx,
            );
            ed.set_primary_cursor_line(17, 18);
            ed.set_hover_card(
                Some(blur_editor::HoverCard {
                    line: 23,
                    header_tag: "lsp_types · asynchronous dispatch".to_string(),
                    signature: Some(
                        "pub async fn dispatch_envelope(&mut self, msg: Message) -> Result<()>"
                            .to_string(),
                    ),
                    body: "Serializes framed protocol packets and pushes through backpressure pipeline. Guarantees non-interleaved RPC sequencing across async boundaries.".to_string(),
                    location_label: "protocol.rs:18".to_string(),
                    footer_tags: vec![
                        "Zero Alloc".to_string(),
                        "Thread-Safe".to_string(),
                        "Returns Result<(), WireError>".to_string(),
                    ],
                }),
                cx,
            );
            ed
        });
        shell.subscribe_editor(&proto_ed, cx);
        if shell.config.settings().lsp.enabled {
            if let Some(client) = shell.lsp_manager.client_for("rust", &workspace_root) {
                proto_ed.update(cx, |ed, _| ed.set_lsp_client(Some(client)));
            }
        }
        shell.tabs.push(proto_ed);
        shell.cursor_line = 41;
        shell.cursor_col = 17;

        let extra_candidates = [
            workspace_root.join("crates/blur/src/main.rs"),
            workspace_root.join("Cargo.toml"),
            workspace_root.join("README.md"),
        ];
        for p in extra_candidates {
            if p.is_file() {
                shell.open_path(p, None, cx);
            }
        }
        // Focus the first real workspace file if available so LSP works immediately
        if shell.tabs.len() > 1 {
            shell.active_tab = 1;
        } else {
            shell.active_tab = 0;
        }

        shell.maybe_hint_django(cx);
        shell
    }

    fn rebuild_tree(&mut self) {
        self.tree_nodes.clear();
        let root = self.workspace_root.clone();
        // Only prepend the Stitch showcase tree nodes if `src/protocol.rs` exists in the workspace
        if root.join("src/protocol.rs").exists() {
            let stitch_nodes = [
                ("src", root.join("src"), true, 0),
                ("transport", root.join("src/transport"), true, 1),
                ("protocol.rs", root.join("src/protocol.rs"), false, 1),
                ("session.rs", root.join("crates/blur/src/app.rs"), false, 1),
                ("codec.rs", root.join("crates/blur_editor/src/lib.rs"), false, 1),
                ("main.rs", root.join("crates/blur/src/main.rs"), false, 1),
            ];
            for (name, path, is_dir, depth) in stitch_nodes {
                self.tree_nodes.push(TreeNode {
                    name: name.to_string(),
                    path,
                    is_dir,
                    depth,
                });
            }
        }
        self.collect_dir(&root, 0);
    }

    fn collect_dir(&mut self, dir: &Path, depth: usize) {
        if depth > 4 || self.tree_nodes.len() > 250 {
            return;
        }
        let opts = ListOptions {
            show_hidden: self.config.settings().files.show_hidden,
            respect_gitignore: self.config.settings().files.respect_gitignore,
        };
        if let Ok(entries) = list_dir(dir, &opts) {
            for e in entries {
                if e.name == ".git" || e.name == "target" {
                    continue;
                }
                let path = e.path.clone();
                let is_dir = e.is_dir;
                self.tree_nodes.push(TreeNode {
                    name: e.name,
                    path: path.clone(),
                    is_dir,
                    depth,
                });
                if is_dir && self.expanded_dirs.contains(&path) {
                    self.collect_dir(&path, depth + 1);
                }
            }
        }
    }

    fn subscribe_editor(&self, entity: &Entity<EditorView>, cx: &mut Context<Self>) {
        cx.subscribe(entity, |this, ed, ev: &EditorEvent, cx| match ev {
            EditorEvent::CursorMoved {
                line,
                col,
                cursor_count,
            } => {
                this.cursor_line = *line;
                this.cursor_col = *col;
                this.cursor_count = *cursor_count;
                cx.notify();
            }
            EditorEvent::OpenLocation { path, line, .. } => {
                this.open_path(path.clone(), Some(*line), cx);
                this.mode = WorkspaceMode::Editor;
            }
            EditorEvent::Notification(msg) => {
                this.push_notification(msg.clone(), NotificationLevel::Info, cx);
            }
            EditorEvent::GlobalShortcut { key, shift, alt, ctrl } => {
                this.handle_global_shortcut(&key, *shift, *alt, *ctrl, cx);
            }
            EditorEvent::Saved(saved_path) => {
                let _ = this.extension_host.emit(
                    "file_saved",
                    serde_json::json!({ "path": saved_path.display().to_string() }),
                );
            }
            EditorEvent::RequestHover { line, character } => {
                this.request_lsp_hover(ed.clone(), *line, *character, cx);
            }
            EditorEvent::RequestCompletion { line, character } => {
                this.request_lsp_completion(ed.clone(), *line, *character, cx);
            }
            EditorEvent::RequestDefinition { line, character } => {
                this.request_lsp_definition(ed.clone(), *line, *character, cx);
            }
            EditorEvent::RequestReferences { line, character } => {
                this.request_lsp_references(ed.clone(), *line, *character, cx);
            }
            EditorEvent::RequestRename {
                line,
                character,
                new_name,
            } => {
                this.request_lsp_rename(ed.clone(), *line, *character, new_name.clone(), cx);
            }
            EditorEvent::RequestCodeActions {
                line,
                character,
                diagnostics,
            } => {
                this.request_lsp_code_actions(
                    ed.clone(),
                    *line,
                    *character,
                    diagnostics.clone(),
                    cx,
                );
            }
            EditorEvent::RequestFormat {
                tab_size,
                insert_spaces,
            } => {
                this.request_lsp_format(ed.clone(), *tab_size, *insert_spaces, cx);
            }
            EditorEvent::DirtyChanged(_) => {
                cx.notify();
            }
        })
        .detach();
    }

    pub fn open_path(&mut self, path: PathBuf, goto_line: Option<usize>, cx: &mut Context<Self>) {
        // Reuse existing tab if already open
        if let Some(idx) = self
            .tabs
            .iter()
            .position(|t| t.read(cx).path() == Some(path.as_path()))
        {
            self.active_tab = idx;
            if let Some(line) = goto_line {
                self.tabs[idx].update(cx, |ed, cx| ed.goto_line(line, 0, cx));
            }
            cx.notify();
            return;
        }

        let lr = self.lang_registry.clone();
        let ed_settings = self.config.settings().editor.clone();
        let inset = self.sidebar_inset();
        match Buffer::open(&path) {
            Ok(buffer) => {
                let entity = cx.new(|cx| EditorView::new(buffer, lr, ed_settings, cx));
                entity.update(cx, |ed, _| ed.set_left_inset(inset));

                // Attach LSP client lazily if enabled and available
                if self.config.settings().lsp.enabled {
                    let lang_id = entity.read(cx).lsp_language_id();
                    if let Some(lang_id) = lang_id {
                        if let Some(client) =
                            self.lsp_manager.client_for(lang_id, &self.workspace_root)
                        {
                            entity.update(cx, |ed, _| ed.set_lsp_client(Some(client)));
                        }
                    }
                }
                self.subscribe_editor(&entity, cx);

                if let Some(line) = goto_line {
                    entity.update(cx, |ed, cx| ed.goto_line(line, 0, cx));
                }

                self.tabs.push(entity);
                self.active_tab = self.tabs.len() - 1;
                let _ = self.extension_host.emit(
                    "file_opened",
                    serde_json::json!({ "path": path.display().to_string() }),
                );
                cx.notify();
            }
            Err(err) => {
                self.push_notification(
                    format!("Could not open {}: {err}", path.display()),
                    NotificationLevel::Error,
                    cx,
                );
            }
        }
    }

    fn request_lsp_hover(
        &mut self,
        ed: Entity<EditorView>,
        line: u32,
        character: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = ed.read(cx).path().map(Path::to_path_buf) else {
            return;
        };
        let Some(lang_id) = ed.read(cx).lsp_language_id() else {
            return;
        };
        let Some(client) = self.lsp_manager.client_for(lang_id, &self.workspace_root) else {
            self.push_notification("No LSP server active for this file".into(), NotificationLevel::Warning, cx);
            return;
        };
        let Ok(uri) = blur_lsp::path_to_url(&path) else {
            return;
        };
        cx.spawn(async move |_this, cx| {
            if let Ok(Some(hover)) = client
                .hover(uri, blur_lsp::Position::new(line, character))
                .await
            {
                let _ = ed.update(cx, |view, cx| {
                    view.set_hover(line as usize, Some(&hover), cx);
                });
            }
        })
        .detach();
    }

    fn request_lsp_references(
        &mut self,
        ed: Entity<EditorView>,
        line: u32,
        character: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = ed.read(cx).path().map(Path::to_path_buf) else {
            return;
        };
        let Some(lang_id) = ed.read(cx).lsp_language_id() else {
            return;
        };
        let Some(client) = self.lsp_manager.client_for(lang_id, &self.workspace_root) else {
            self.push_notification("No LSP server active for references".into(), NotificationLevel::Warning, cx);
            return;
        };
        let Ok(uri) = blur_lsp::path_to_url(&path) else {
            return;
        };
        cx.spawn(async move |_this, cx| {
            if let Ok(locs) = client
                .references(uri, blur_lsp::Position::new(line, character))
                .await
            {
                let _ = ed.update(cx, |view, cx| {
                    view.set_references(locs, cx);
                });
            }
        })
        .detach();
    }

    fn request_lsp_rename(
        &mut self,
        ed: Entity<EditorView>,
        line: u32,
        character: u32,
        new_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = ed.read(cx).path().map(Path::to_path_buf) else {
            return;
        };
        let Some(lang_id) = ed.read(cx).lsp_language_id() else {
            return;
        };
        let Some(client) = self.lsp_manager.client_for(lang_id, &self.workspace_root) else {
            self.push_notification("No LSP server active for rename".into(), NotificationLevel::Warning, cx);
            return;
        };
        let Ok(uri) = blur_lsp::path_to_url(&path) else {
            return;
        };
        let Ok(lsp_uri) = blur_lsp::url_to_lsp_uri(&uri) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Ok(Some(edit)) = client
                .rename(uri, blur_lsp::Position::new(line, character), new_name)
                .await
            {
                if let Some(changes) = edit.changes {
                    if let Some(file_edits) = changes.get(&lsp_uri) {
                        let _ = ed.update(cx, |view, cx| {
                            view.apply_lsp_edits(file_edits, cx);
                        });
                        let _ = this.update(cx, |shell, cx| {
                            shell.push_notification(
                                format!("Renamed ({} edits)", file_edits.len()),
                                NotificationLevel::Success,
                                cx,
                            );
                        });
                    }
                }
            }
        })
        .detach();
    }

    fn request_lsp_code_actions(
        &mut self,
        ed: Entity<EditorView>,
        line: u32,
        character: u32,
        diagnostics: Vec<blur_lsp::Diagnostic>,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = ed.read(cx).path().map(Path::to_path_buf) else {
            return;
        };
        let Some(lang_id) = ed.read(cx).lsp_language_id() else {
            return;
        };
        let Some(client) = self.lsp_manager.client_for(lang_id, &self.workspace_root) else {
            return;
        };
        let Ok(uri) = blur_lsp::path_to_url(&path) else {
            return;
        };
        let pos = blur_lsp::Position::new(line, character);
        let range = blur_lsp::Range::new(pos, pos);
        cx.spawn(async move |_this, cx| {
            if let Ok(actions) = client.code_actions(uri, range, diagnostics).await {
                let _ = ed.update(cx, |view, cx| {
                    view.set_code_actions(actions, cx);
                });
            }
        })
        .detach();
    }

    fn request_lsp_format(
        &mut self,
        ed: Entity<EditorView>,
        tab_size: u32,
        insert_spaces: bool,
        cx: &mut Context<Self>,
    ) {
        // A format-on-save cycle that cannot run must release its flag so
        // later saves keep formatting.
        let Some(path) = ed.read(cx).path().map(Path::to_path_buf) else {
            let _ = ed.update(cx, |v, _| v.format_save_pass = false);
            return;
        };
        let Some(lang_id) = ed.read(cx).lsp_language_id() else {
            let _ = ed.update(cx, |v, _| v.format_save_pass = false);
            return;
        };
        let Some(client) = self.lsp_manager.client_for(lang_id, &self.workspace_root) else {
            let _ = ed.update(cx, |v, _| v.format_save_pass = false);
            self.push_notification("No LSP formatter active".into(), NotificationLevel::Warning, cx);
            return;
        };
        let Ok(uri) = blur_lsp::path_to_url(&path) else {
            let _ = ed.update(cx, |v, _| v.format_save_pass = false);
            return;
        };
        cx.spawn(async move |this, cx| {
            let result = client.formatting(uri, tab_size, insert_spaces).await;
            let n = result.as_ref().map(|e| e.len()).unwrap_or(0);
            let _ = ed.update(cx, |view, cx| {
                if let Ok(edits) = &result {
                    view.apply_lsp_edits(edits, cx);
                }
                // When save() triggered this format, persist the edits right
                // away so the disk catches them without another manual save.
                if view.format_save_pass {
                    if result.is_ok() {
                        let _ = view.save(cx);
                    }
                    view.format_save_pass = false;
                }
            });
            if result.is_ok() {
                let _ = this.update(cx, |shell, cx| {
                    shell.push_notification(
                        format!("Formatted document ({n} edits)"),
                        NotificationLevel::Success,
                        cx,
                    );
                });
            }
        })
        .detach();
    }

    fn request_lsp_completion(
        &mut self,
        ed: Entity<EditorView>,
        line: u32,
        character: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = ed.read(cx).path().map(Path::to_path_buf) else {
            return;
        };
        let Some(lang_id) = ed.read(cx).lsp_language_id() else {
            return;
        };
        let Some(client) = self.lsp_manager.client_for(lang_id, &self.workspace_root) else {
            return;
        };
        let Ok(uri) = blur_lsp::path_to_url(&path) else {
            return;
        };
        cx.spawn(async move |_this, cx| {
            if let Ok(items) = client
                .completion(uri, blur_lsp::Position::new(line, character))
                .await
            {
                let _ = ed.update(cx, |view, cx| {
                    view.set_completions(items, cx);
                });
            }
        })
        .detach();
    }

    fn request_lsp_definition(
        &mut self,
        ed: Entity<EditorView>,
        line: u32,
        character: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = ed.read(cx).path().map(Path::to_path_buf) else {
            return;
        };
        let Some(lang_id) = ed.read(cx).lsp_language_id() else {
            return;
        };
        let Some(client) = self.lsp_manager.client_for(lang_id, &self.workspace_root) else {
            return;
        };
        let Ok(uri) = blur_lsp::path_to_url(&path) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            if let Ok(locs) = client
                .definition(uri, blur_lsp::Position::new(line, character))
                .await
            {
                if let Some(first) = locs.first() {
                    if let Ok(url) = blur_lsp::lsp_uri_to_url(&first.uri) {
                        if let Some(target_path) = blur_lsp::url_to_path(&url) {
                            let target_line = first.range.start.line as usize + 1;
                            let _ = this.update(cx, |shell, cx| {
                                shell.open_path(target_path, Some(target_line), cx);
                            });
                        }
                    }
                }
            }
        })
        .detach();
    }

    fn apply_theme(&mut self, name: &str, cx: &mut Context<Self>) {
        let current_scale = Theme::global(cx).ui_scale;
        let mut resolved = cx.global::<ThemeRegistry>().resolve(name);
        resolved.ui_scale = current_scale;
        resolved.density = self.config.settings().ui.density.scale_factor();
        let applied_name = resolved.name.clone();
        Theme::set_global(resolved, cx);
        let _ = self
            .config
            .set_user_value("ui.theme", toml::Value::String(applied_name.clone()));
        self.settings_view
            .update(cx, |sv, cx| sv.sync_from_store(&self.config, cx));
        self.push_notification(
            format!("Theme switched to {applied_name}"),
            NotificationLevel::Success,
            cx,
        );
        cx.notify();
    }

    fn set_ui_scale(&mut self, scale: f32, cx: &mut Context<Self>) {
        let clamped = (scale.clamp(0.75, 1.75) * 100.0).round() / 100.0;
        let mut theme = Theme::global(cx).clone();
        if (theme.ui_scale - clamped).abs() < f32::EPSILON {
            return;
        }
        theme.ui_scale = clamped;
        Theme::set_global(theme, cx);
        let _ = self
            .config
            .set_user_value("ui.ui_scale", toml::Value::Float(clamped as f64));
        self.settings_view
            .update(cx, |sv, cx| sv.sync_from_store(&self.config, cx));
        cx.notify();
    }

    /// Window-space left inset of the editor column (sidebar width when visible).
    fn sidebar_inset(&self) -> f32 {
        if self.sidebar_visible {
            256.0
        } else {
            0.0
        }
    }

    /// Toggles/shows/hides the sidebar and keeps every open editor's mouse
    /// mapping inset in sync so text selection stays pixel-accurate.
    fn set_sidebar_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.sidebar_visible == visible {
            return;
        }
        self.sidebar_visible = visible;
        let inset = self.sidebar_inset();
        for tab in &self.tabs {
            tab.update(cx, |ed, cx| {
                ed.set_left_inset(inset);
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Persists and applies the editor font size (0.5px steps, 10–28px).
    fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let clamped = (size.clamp(10.0, 28.0) * 2.0).round() / 2.0;
        let current = self.config.settings().editor.font_size;
        if (current - clamped).abs() < f32::EPSILON {
            return;
        }
        if let Err(err) = self
            .config
            .set_user_value("editor.font_size", toml::Value::Float(clamped as f64))
        {
            self.push_notification(
                format!("Failed to save font size: {err}"),
                NotificationLevel::Error,
                cx,
            );
            return;
        }
        let ed = self.config.settings().editor.clone();
        for tab in &self.tabs {
            tab.update(cx, |e, cx| e.update_settings(ed.clone(), cx));
        }
        self.settings_view
            .update(cx, |sv, cx| sv.sync_from_store(&self.config, cx));
        cx.notify();
    }

    /// Effective terminal typeface: `terminal.font_family` override, else the editor font.
    fn terminal_font(&self) -> String {
        let s = self.config.settings();
        s.terminal
            .font_family
            .clone()
            .filter(|f| !f.trim().is_empty())
            .unwrap_or_else(|| s.editor.font_family.clone())
    }

    /// Effective terminal cell size: `terminal.font_size`, else the editor font size.
    fn terminal_font_size(&self) -> f32 {
        let s = self.config.settings();
        s.terminal.font_size.unwrap_or(s.editor.font_size)
    }

    /// Shell profile for newly spawned terminals (`terminal.shell` / `args` / `env`).
    fn terminal_profile(&self) -> TerminalProfile {
        let t = &self.config.settings().terminal;
        TerminalProfile {
            shell: t.shell.clone(),
            args: t.args.clone(),
            env: t.env.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        }
    }

    /// Applies a full settings patch from the Settings view: persists every value
    /// to the layered config in a single write, pushes editor settings to open
    /// tabs, and refreshes dependent views (tree, LSP clients, dock).
    fn apply_settings_patch(&mut self, p: &SettingsPatch, cx: &mut Context<Self>) {
        // UI scale first (persists ui.ui_scale itself).
        self.set_ui_scale(p.ui_scale, cx);

        let nav_mode = format!("{:?}", p.navigation_mode).to_lowercase();
        let nav_tabs = toml::Value::Array(
            p.nav_tabs
                .iter()
                .map(|s| toml::Value::String(s.clone()))
                .collect(),
        );
        let values: Vec<(&str, toml::Value)> = vec![
            (
                "editor.font_size",
                toml::Value::Float(p.font_size.clamp(10.0, 28.0) as f64),
            ),
            (
                "editor.line_height",
                toml::Value::Float(p.line_height.clamp(1.0, 2.4) as f64),
            ),
            ("editor.tab_size", toml::Value::Integer(p.tab_size as i64)),
            (
                "editor.trim_trailing_whitespace",
                toml::Value::Boolean(p.trim_trailing_whitespace),
            ),
            (
                "editor.relative_line_numbers",
                toml::Value::Boolean(p.relative_line_numbers),
            ),
            ("editor.auto_pairs", toml::Value::Boolean(p.auto_pairs)),
            (
                "editor.navigation_mode",
                toml::Value::String(nav_mode),
            ),
            (
                "editor.font_family",
                toml::Value::String(p.font_family.clone()),
            ),
            (
                "ui.ui_font_family",
                toml::Value::String(p.ui_font_family.clone()),
            ),
            (
                "ui.density",
                toml::Value::String(p.density.as_str().to_string()),
            ),
            (
                "terminal.font_family",
                toml::Value::String(p.terminal_font_family.clone().unwrap_or_default()),
            ),
            ("ui.nav_tabs", nav_tabs),
            (
                "ui.top_bar_breadcrumb",
                toml::Value::Boolean(p.top_bar_breadcrumb),
            ),
            ("ui.top_bar_search", toml::Value::Boolean(p.top_bar_search)),
            ("ui.top_bar_stats", toml::Value::Boolean(p.top_bar_stats)),
            (
                "ui.top_bar_actions",
                toml::Value::Boolean(p.top_bar_actions),
            ),
            (
                "ui.top_bar_quick_actions",
                toml::Value::Boolean(p.top_bar_quick_actions),
            ),
            ("lsp.enabled", toml::Value::Boolean(p.lsp_enabled)),
            (
                "files.show_hidden",
                toml::Value::Boolean(p.files_show_hidden),
            ),
            (
                "files.respect_gitignore",
                toml::Value::Boolean(p.files_respect_gitignore),
            ),
            (
                "python.interpreter",
                toml::Value::String(p.python_interpreter.clone().unwrap_or_default()),
            ),
            ("python.auto_detect", toml::Value::Boolean(p.python_auto_detect)),
        ];
        if let Err(err) = self.config.set_user_values(&values) {
            self.push_notification(
                format!("Failed to save settings: {err}"),
                NotificationLevel::Error,
                cx,
            );
        }

        // Spacing density drives Theme::scaled().
        let density = self.config.settings().ui.density.scale_factor();
        let mut th = Theme::global(cx).clone();
        if (th.density - density).abs() > f32::EPSILON {
            th.density = density;
            Theme::set_global(th, cx);
        }

        // Push editor settings to every open tab.
        let ed = self.config.settings().editor.clone();
        for tab in &self.tabs {
            tab.update(cx, |e, cx| e.update_settings(ed.clone(), cx));
        }

        // Keep the live terminal's typeface in sync (inherits the editor font
        // when no explicit terminal override is set).
        let term_font = self.terminal_font();
        let term_size = self.terminal_font_size();
        if let Some(tv) = &self.terminal_view {
            tv.update(cx, |t, cx| t.set_font(term_font, term_size, cx));
        }

        // LSP enable / disable across open tabs.
        if !p.lsp_enabled {
            for tab in &self.tabs {
                tab.update(cx, |e, _| e.set_lsp_client(None));
            }
        } else if self.config.settings().lsp.enabled {
            let root = self.workspace_root.clone();
            let clients: Vec<_> = self
                .tabs
                .iter()
                .filter_map(|tab| {
                    let r = tab.read(cx);
                    if r.has_lsp() || r.path().is_none() {
                        return None;
                    }
                    let lang_id = r.lsp_language_id()?;
                    self.lsp_manager
                        .client_for(lang_id, &root)
                        .map(|c| (tab.clone(), c))
                })
                .collect();
            for (tab, client) in clients {
                tab.update(cx, |ed, _| ed.set_lsp_client(Some(client)));
            }
        }

        // File listing flags drive the explorer tree.
        self.rebuild_tree();

        // Keep the Settings view's TOML inspector in step with the store.
        self.settings_view
            .update(cx, |sv, cx| sv.sync_from_store(&self.config, cx));

        // Re-resolve the Python interpreter/project context for the panel.
        self.refresh_python_context(cx);

        cx.notify();
    }

    /// Re-detect the Python interpreter & project and push them to the panel.
    fn refresh_python_context(&mut self, cx: &mut Context<Self>) {
        let configured = self.config.settings().python.interpreter.clone();
        let interpreter =
            python::detect_interpreter(&self.workspace_root, configured.as_deref());
        let project = python::detect_project(&self.workspace_root);
        self.python_interpreter = interpreter.clone();
        self.python_project = project.clone();
        self.python_view
            .update(cx, |v, cx| v.set_context(interpreter, project, cx));
    }

    /// Switches the whole shell to a different workspace root (Open Folder / Workspace).
    fn switch_workspace(&mut self, raw: PathBuf, cx: &mut Context<Self>) {
        let root = if raw.is_dir() {
            std::fs::canonicalize(&raw).unwrap_or(raw)
        } else {
            self.push_notification(
                format!("Not a directory: {}", raw.display()),
                NotificationLevel::Error,
                cx,
            );
            return;
        };
        // A new workspace starts with a clean tree filter.
        self.tree_query.clear();
        self.tree_filter.update(cx, |inp, cx| inp.clear(cx));
        if root == self.workspace_root {
            self.push_notification(
                "This folder is already the active workspace".into(),
                NotificationLevel::Info,
                cx,
            );
            return;
        }

        self.workspace_root = root.clone();

        // Layered config follows the new root (user-level settings carry over).
        self.config = ConfigStore::load(Some(&root));

        // Theme + scale declared by the new workspace.
        let theme_name = self.config.settings().ui.theme.clone();
        let scale = self.config.settings().ui.ui_scale.clamp(0.75, 1.75);
        let mut resolved = cx.global::<ThemeRegistry>().resolve(&theme_name);
        resolved.ui_scale = scale;
        Theme::set_global(resolved, cx);

        // Directory tree.
        self.expanded_dirs.clear();
        self.expanded_dirs.insert(root.clone());
        self.rebuild_tree();

        // Views bound to the workspace root.
        self.file_finder
            .update(cx, |ff, cx| ff.set_roots(vec![root.clone()], cx));
        let lsp_manager = self.lsp_manager.clone();
        let lsp_root = root.clone();
        self.lsp_view = cx.new(move |cx| LspView::new(lsp_manager, &lsp_root, cx));
        self.terminal_view = None;
        self.terminal_visible = false;

        // Settings + extension host context.
        self.settings_view
            .update(cx, |sv, cx| sv.sync_from_store(&self.config, cx));
        self.extension_host.set_context(EditorContext {
            workspace_root: Some(root.clone()),
            active_path: None,
            active_text: None,
            selection: None,
        });

        blur_workspace::persistence::push_recent(&root);

        self.django_hinted = false;
        self.maybe_hint_django(cx);

        self.mode = WorkspaceMode::Editor;
        self.refresh_python_context(cx);
        self.push_notification(
            format!("Opened workspace {}", root.display()),
            NotificationLevel::Success,
            cx,
        );
        cx.notify();
    }

    /// Resolves a typed path against the active workspace root (supports `~/`).
    fn resolve_workspace_path(&self, raw: &str) -> PathBuf {
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("~/") {
            if let Ok(home) = std::env::var("HOME") {
                return PathBuf::from(home).join(rest);
            }
        }
        let p = Path::new(trimmed);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.workspace_root.join(p)
        }
    }

    fn create_new_file(&mut self, raw_path: &str, cx: &mut Context<Self>) {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            let lr = self.lang_registry.clone();
            let ed_settings = self.config.settings().editor.clone();
            let inset = self.sidebar_inset();
            let entity = cx.new(|cx| EditorView::new(Buffer::new(), lr, ed_settings, cx));
            entity.update(cx, |ed, _| ed.set_left_inset(inset));
            self.subscribe_editor(&entity, cx);
            self.tabs.push(entity);
            self.active_tab = self.tabs.len() - 1;
            self.mode = WorkspaceMode::Editor;
            cx.notify();
            return;
        }

        let target = if Path::new(trimmed).is_absolute() {
            PathBuf::from(trimmed)
        } else {
            self.workspace_root.join(trimmed)
        };

        if let Some(parent) = target.parent() {
            if let Err(err) = std::fs::create_dir_all(parent) {
                self.push_notification(
                    format!("Failed to create directory: {err}"),
                    NotificationLevel::Error,
                    cx,
                );
                return;
            }
        }

        if !target.exists() {
            if let Err(err) = std::fs::File::create(&target) {
                self.push_notification(
                    format!("Failed to create file: {err}"),
                    NotificationLevel::Error,
                    cx,
                );
                return;
            }
        }

        self.rebuild_tree();
        self.open_path(target.clone(), None, cx);
        self.mode = WorkspaceMode::Editor;
        self.push_notification(
            format!("Opened {}", trimmed),
            NotificationLevel::Success,
            cx,
        );
    }

    fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_terminal_state(cx);
        if self.terminal_visible {
            if let Some(tv) = &self.terminal_view {
                tv.read(cx).focus(window);
            }
        }
        cx.notify();
    }

    /// Terminal toggle without a `Window`; focus is deferred to render.
    fn toggle_terminal_deferred(&mut self, cx: &mut Context<Self>) {
        self.toggle_terminal_state(cx);
        self.pending_terminal_focus = true;
        cx.notify();
    }

    fn toggle_terminal_state(&mut self, cx: &mut Context<Self>) {
        self.terminal_visible = !self.terminal_visible;
        if !self.terminal_visible {
            // Closing (via toggle or shortcut) releases the PTY so the next
            // open starts a clean shell instead of showing the old buffer.
            self.terminal_view = None;
        } else if self.terminal_view.is_none() {
            let root = self.workspace_root.clone();
            let profile = self.terminal_profile();
            let tv = cx.new(|cx| TerminalView::new(root, profile, cx));
            let font = self.terminal_font();
            let size = self.terminal_font_size();
            tv.update(cx, |t, cx| t.set_font(font, size, cx));
            cx.subscribe(&tv, |this, _, ev: &TerminalEvent, cx| match ev {
                TerminalEvent::GlobalShortcut { key, shift, alt, ctrl } => {
                    this.handle_global_shortcut(key, *shift, *alt, *ctrl, cx);
                }
            })
            .detach();
            self.terminal_view = Some(tv);
        }
    }

    // ── Python IDE actions ──────────────────────────────────────────────

    /// Dispatch a Python panel action to the matching runner.
    fn run_python_action(&mut self, action: PythonAction, cx: &mut Context<Self>) {
        match action {
            PythonAction::RunFile => self.python_run_file(cx),
            PythonAction::Repl => self.python_repl(cx),
            PythonAction::RuffCheck => self.python_ruff(cx, "check"),
            PythonAction::RuffFormat => self.python_ruff(cx, "format"),
            PythonAction::PipInstall => self.python_pip_install(cx),
        }
    }

    /// Path of the currently active editor tab, if it has one.
    fn active_editor_path(&self, cx: &mut Context<Self>) -> Option<PathBuf> {
        let ed = self.tabs.get(self.active_tab).cloned()?;
        ed.read(cx).path().map(Path::to_path_buf)
    }

    /// Ensure the terminal is open, write `command` to its PTY, and focus it.
    fn send_to_terminal(&mut self, command: &str, cx: &mut Context<Self>) {
        if !self.terminal_visible {
            self.toggle_terminal_state(cx);
        }
        if self.terminal_view.is_some() {
            if let Some(tv) = &self.terminal_view {
                tv.update(cx, |t, cx| {
                    t.write_command(command);
                    cx.notify();
                });
            }
            self.pending_terminal_focus = true;
        }
        cx.notify();
    }

    /// Run the active `.py` file with the resolved interpreter.
    fn python_run_file(&mut self, cx: &mut Context<Self>) {
        let Some(interp) = self.python_interpreter.clone() else {
            self.push_notification(
                "No Python interpreter found. Set one in Settings > Python.".to_string(),
                NotificationLevel::Warning,
                cx,
            );
            return;
        };
        let Some(path) = self.active_editor_path(cx) else {
            self.push_notification(
                "No active file to run.".to_string(),
                NotificationLevel::Warning,
                cx,
            );
            return;
        };
        if path.extension().and_then(|e| e.to_str()) != Some("py") {
            self.push_notification(
                format!("{} is not a Python file.", path.display()),
                NotificationLevel::Warning,
                cx,
            );
            return;
        }
        let mut cmd = shell_quote(&interp.path.to_string_lossy());
        for arg in &self.config.settings().python.run_args {
            cmd.push(' ');
            cmd.push_str(&shell_quote(arg));
        }
        cmd.push(' ');
        cmd.push_str(&shell_quote(&path.to_string_lossy()));
        // Clear the screen first for a clean run output.
        self.send_to_terminal(&format!("\x1b[2J\x1b[H{cmd}\n"), cx);
        self.push_notification(
            format!(
                "Running {}",
                path.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_else(|| path.to_string_lossy())
            ),
            NotificationLevel::Info,
            cx,
        );
    }

    /// Open an interactive Python REPL in the terminal.
    fn python_repl(&mut self, cx: &mut Context<Self>) {
        let Some(interp) = self.python_interpreter.clone() else {
            self.push_notification(
                "No Python interpreter found. Set one in Settings > Python.".to_string(),
                NotificationLevel::Warning,
                cx,
            );
            return;
        };
        let cmd = format!("{} -i\n", shell_quote(&interp.path.to_string_lossy()));
        self.send_to_terminal(&cmd, cx);
        self.push_notification(
            "Python REPL opened in the terminal.".to_string(),
            NotificationLevel::Info,
            cx,
        );
    }

    /// Run `ruff <subcommand>` on the active `.py` file or the workspace.
    fn python_ruff(&mut self, cx: &mut Context<Self>, subcommand: &str) {
        let target = self
            .active_editor_path(cx)
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("py"))
            .map(|p| shell_quote(&p.to_string_lossy()))
            .unwrap_or_else(|| ".".to_string());
        let cmd = format!("ruff {subcommand} {target}\n");
        self.send_to_terminal(&format!("\x1b[2J\x1b[H{cmd}"), cx);
        self.push_notification(
            format!("ruff {subcommand} {target}"),
            NotificationLevel::Info,
            cx,
        );
    }

    /// Start `pip install` with the resolved interpreter, leaving the prompt
    /// open so the user can type a package name and press Enter.
    fn python_pip_install(&mut self, cx: &mut Context<Self>) {
        let Some(interp) = self.python_interpreter.clone() else {
            self.push_notification(
                "No Python interpreter found. Set one in Settings > Python.".to_string(),
                NotificationLevel::Warning,
                cx,
            );
            return;
        };
        let cmd = format!("{} -m pip install ", shell_quote(&interp.path.to_string_lossy()));
        self.send_to_terminal(&cmd, cx);
        self.push_notification(
            "Type a package name and press Enter to install.".to_string(),
            NotificationLevel::Info,
            cx,
        );
    }

    fn open_overlay(&mut self, mode: OverlayMode, window: &mut Window, cx: &mut Context<Self>) {
        self.overlay = mode;
        self.palette_idx = 0;
        self.palette_input.update(cx, |inp, cx| inp.clear(cx));
        self.palette_input.read(cx).focus(window);
        cx.notify();
    }

    /// Overlay open without a `Window` (subscription callbacks can't access
    /// one). Focus is deferred to the next render pass.
    fn open_overlay_deferred(&mut self, mode: OverlayMode, cx: &mut Context<Self>) {
        self.overlay = mode;
        self.palette_idx = 0;
        self.palette_input.update(cx, |inp, cx| inp.clear(cx));
        self.pending_overlay_focus = true;
        cx.notify();
    }

    /// Cycle to the next (`next = true`) or previous open tab, wrapping
    /// around. Moves keyboard focus into the newly-active editor via the
    /// `pending_editor_focus` flag so the next keystroke edits it.
    fn cycle_tab(&mut self, next: bool, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        let len = self.tabs.len();
        self.active_tab = if next {
            (self.active_tab + 1) % len
        } else {
            (self.active_tab + len - 1) % len
        };
        self.pending_editor_focus = true;
        cx.notify();
    }

    /// Closes the tab at `idx`, saving it first when dirty. Shared by the
    /// `editor.close_tab` command, the tab bar's × button, and middle-click.
    fn close_tab_at(&mut self, idx: usize, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        if let Some(tab) = self.tabs.get(idx).cloned() {
            if tab.read(cx).is_dirty() {
                let _ = tab.update(cx, |ed, cx| ed.save(cx));
            }
        }
        self.tabs.remove(idx);
        if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len().saturating_sub(1);
        } else if self.active_tab > idx {
            self.active_tab -= 1;
        }
    }

    fn push_notification(
        &mut self,
        message: String,
        level: NotificationLevel,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_notif_id;
        self.next_notif_id += 1;
        self.notifications.push(NotificationItem { id, message, level });
        if self.notifications.len() > 4 {
            self.notifications.remove(0);
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(4))
                .await;
            let _ = this.update(cx, |shell, cx| {
                shell.notifications.retain(|n| n.id != id);
                cx.notify();
            });
        })
        .detach();
    }

    /// Delete a file or directory from the tree (context-menu action, Mac §8).
    /// Removes from disk, rebuilds the tree, and reports via toast.
    fn delete_path(&mut self, path: PathBuf, is_dir: bool, cx: &mut Context<Self>) {
        let result = if is_dir {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match result {
            Ok(()) => {
                self.rebuild_tree();
                self.push_notification(
                    format!("Deleted {}", path.display()),
                    NotificationLevel::Success,
                    cx,
                );
            }
            Err(err) => {
                self.push_notification(
                    format!("Delete failed: {err}"),
                    NotificationLevel::Error,
                    cx,
                );
            }
        }
    }

    fn execute_palette_selection(&mut self, cx: &mut Context<Self>) {
        let query = self.palette_input.read(cx).value().to_string();
        match self.overlay {
            OverlayMode::ThemeSwitcher => {
                let themes: Vec<String> = cx
                    .global::<ThemeRegistry>()
                    .list()
                    .iter()
                    .filter(|t| {
                        query.is_empty()
                            || t.name.to_lowercase().contains(&query.to_lowercase())
                    })
                    .map(|t| t.name.clone())
                    .collect();
                if let Some(name) = themes.get(self.palette_idx).cloned() {
                    self.apply_theme(&name, cx);
                }
                self.overlay = OverlayMode::None;
                cx.notify();
            }
            OverlayMode::CommandPalette => {
                let results = self.commands.fuzzy_search(&query);
                if let Some((cmd, _, _)) = results.get(self.palette_idx) {
                    let id = cmd.id.clone();
                    self.overlay = OverlayMode::None;
                    self.run_command(&id, cx);
                } else {
                    self.overlay = OverlayMode::None;
                }
                cx.notify();
            }
            OverlayMode::NewFile => {
                self.overlay = OverlayMode::None;
                self.create_new_file(&query, cx);
                cx.notify();
            }
            OverlayMode::OpenFile => {
                self.overlay = OverlayMode::None;
                let trimmed = query.trim().to_string();
                if trimmed.is_empty() {
                    self.push_notification(
                        "Type a file path to open (Enter to cancel)".into(),
                        NotificationLevel::Info,
                        cx,
                    );
                } else {
                    let path = self.resolve_workspace_path(&trimmed);
                    if path.is_file() {
                        self.open_path(path, None, cx);
                        self.mode = WorkspaceMode::Editor;
                    } else {
                        self.push_notification(
                            format!("No such file: {}", path.display()),
                            NotificationLevel::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            }
            OverlayMode::OpenFolder => {
                self.overlay = OverlayMode::None;
                let trimmed = query.trim().to_string();
                if trimmed.is_empty() {
                    self.push_notification(
                        "Type a folder path to open (Enter to cancel)".into(),
                        NotificationLevel::Info,
                        cx,
                    );
                } else {
                    let path = self.resolve_workspace_path(&trimmed);
                    self.switch_workspace(path, cx);
                }
                cx.notify();
            }
            OverlayMode::OpenWorkspace => {
                self.overlay = OverlayMode::None;
                let trimmed = query.trim().to_string();
                if trimmed.is_empty() {
                    // Empty query opens the most recent workspace.
                    if let Some(recent) = blur_workspace::persistence::recent_workspaces()
                        .into_iter()
                        .next()
                    {
                        self.switch_workspace(recent, cx);
                    } else {
                        self.push_notification(
                            "No recent workspaces — type a folder or .blur-workspace.json path"
                                .into(),
                            NotificationLevel::Info,
                            cx,
                        );
                    }
                } else {
                    let path = self.resolve_workspace_path(&trimmed);
                    if path.is_file()
                        && path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("json"))
                            .unwrap_or(false)
                    {
                        // Workspace file: JSON `WorkspaceState` with a `roots` list.
                        match std::fs::read_to_string(&path)
                            .map_err(|e| e.to_string())
                            .and_then(|raw| {
                                serde_json::from_str::<blur_workspace::persistence::WorkspaceState>(
                                    &raw,
                                )
                                .map_err(|e| e.to_string())
                            }) {
                            Ok(state) => {
                                if let Some(root) = state.roots.into_iter().next() {
                                    self.switch_workspace(root, cx);
                                } else {
                                    self.push_notification(
                                        "Workspace file declares no roots".into(),
                                        NotificationLevel::Error,
                                        cx,
                                    );
                                }
                            }
                            Err(err) => {
                                self.push_notification(
                                    format!("Invalid workspace file: {err}"),
                                    NotificationLevel::Error,
                                    cx,
                                );
                            }
                        }
                    } else {
                        self.switch_workspace(path, cx);
                    }
                }
                cx.notify();
            }
            OverlayMode::NewWorkspace => {
                self.overlay = OverlayMode::None;
                let trimmed = query.trim().to_string();
                if trimmed.is_empty() {
                    self.push_notification(
                        "Type a name or path for the new workspace".into(),
                        NotificationLevel::Info,
                        cx,
                    );
                } else {
                    let path = self.resolve_workspace_path(&trimmed);
                    if path.exists() && !path.is_dir() {
                        self.push_notification(
                            format!("{} already exists and is not a folder", path.display()),
                            NotificationLevel::Error,
                            cx,
                        );
                    } else {
                        match std::fs::create_dir_all(&path) {
                            Ok(()) => {
                                // Seed a workspace-level config so layered settings work.
                                let blur_dir = path.join(".blur");
                                let cfg = blur_dir.join("config.toml");
                                if !cfg.exists() {
                                    let _ = std::fs::create_dir_all(&blur_dir);
                                    let _ = std::fs::write(
                                        &cfg,
                                        "# Blur workspace configuration\n# Overrides ~/.config/blur/config.toml for this workspace.\n",
                                    );
                                }
                                self.switch_workspace(path, cx);
                            }
                            Err(err) => {
                                self.push_notification(
                                    format!("Failed to create workspace: {err}"),
                                    NotificationLevel::Error,
                                    cx,
                                );
                            }
                        }
                    }
                }
                cx.notify();
            }
            OverlayMode::None => {}
        }
    }

    /// One-shot workspace hint: Django projects need `django-stubs` for model
    /// field / ORM completion, and a Python language server on PATH to deliver it.
    fn maybe_hint_django(&mut self, cx: &mut Context<Self>) {
        if self.django_hinted {
            return;
        }
        let root = self.workspace_root.clone();
        if !blur_lsp::detect_django(&root) {
            return;
        }
        self.django_hinted = true;
        let has_server = blur_lsp::find_executable("basedpyright-langserver").is_some()
            || blur_lsp::find_executable("pyright-langserver").is_some();
        if !has_server {
            self.push_notification(
                "Django project detected — no Python language server on PATH. Run `pip install basedpyright` for model/ORM completion.".into(),
                NotificationLevel::Info,
                cx,
            );
            return;
        }
        let stubs_installed = blur_lsp::find_project_venv(&root)
            .map(|venv| blur_lsp::django_stubs_installed(&venv))
            .unwrap_or(false);
        if !stubs_installed {
            self.push_notification(
                "Django project detected — model and ORM types need django-stubs. Run 'Python: Install django-stubs' from the command palette.".into(),
                NotificationLevel::Info,
                cx,
            );
        }
    }

    /// Installs `django-stubs` into the project venv (or the user Python) and
    /// restarts any running Python language server so the stubs take effect.
    fn install_django_stubs(&mut self, cx: &mut Context<Self>) {
        let root = self.workspace_root.clone();
        if !blur_lsp::detect_django(&root) {
            self.push_notification(
                "No Django project detected in this workspace.".into(),
                NotificationLevel::Info,
                cx,
            );
            return;
        }
        let venv = blur_lsp::find_project_venv(&root);
        let python = match &venv {
            Some(v) if blur_lsp::venv_python(v).exists() => blur_lsp::venv_python(v),
            _ => PathBuf::from(if cfg!(windows) { "python" } else { "python3" }),
        };
        let target = match &venv {
            Some(v) if python.starts_with(v) => format!("the project venv ({})", v.display()),
            _ => "your Python environment".to_string(),
        };
        self.push_notification(
            format!("Installing django-stubs into {target}…"),
            NotificationLevel::Info,
            cx,
        );
        let handle = self.tokio_handle.clone();
        cx.spawn(async move |this, cx| {
            let result = handle
                .spawn(async move {
                    tokio::process::Command::new(&python)
                        .args([
                            "-m",
                            "pip",
                            "install",
                            "--upgrade",
                            "django-stubs",
                            "django-stubs-ext",
                        ])
                        .current_dir(&root)
                        .output()
                        .await
                })
                .await;
            let _ = this.update(cx, |shell, cx| match result {
                Ok(Ok(out)) if out.status.success() => {
                    shell.push_notification(
                        "django-stubs installed — restarting the Python language server.".into(),
                        NotificationLevel::Success,
                        cx,
                    );
                    for name in ["basedpyright", "pyright"] {
                        shell.lsp_manager.restart(name);
                    }
                }
                Ok(Ok(out)) => {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let lines: Vec<&str> = stderr.lines().rev().take(3).collect();
                    let tail: Vec<&str> = lines.into_iter().rev().collect();
                    shell.push_notification(
                        format!("pip install failed: {}", tail.join(" · ")),
                        NotificationLevel::Error,
                        cx,
                    );
                }
                Ok(Err(err)) => shell.push_notification(
                    format!("pip failed to start: {err}"),
                    NotificationLevel::Error,
                    cx,
                ),
                Err(err) => shell.push_notification(
                    format!("pip task failed: {err}"),
                    NotificationLevel::Error,
                    cx,
                ),
            });
        })
        .detach();
    }

    fn run_command(&mut self, id: &str, cx: &mut Context<Self>) {
        match id {
            "workspace.new_file" => {
                self.overlay = OverlayMode::NewFile;
                self.palette_idx = 0;
                self.palette_input.update(cx, |inp, cx| inp.clear(cx));
            }
            "workspace.command_palette" => {
                self.overlay = OverlayMode::CommandPalette;
                self.palette_idx = 0;
                self.palette_input.update(cx, |inp, cx| inp.clear(cx));
            }
            "workspace.open_file" => {
                self.overlay = OverlayMode::OpenFile;
                self.palette_idx = 0;
                self.palette_input.update(cx, |inp, cx| inp.clear(cx));
            }
            "workspace.open_folder" => {
                self.overlay = OverlayMode::OpenFolder;
                self.palette_idx = 0;
                self.palette_input.update(cx, |inp, cx| inp.clear(cx));
            }
            "workspace.open_workspace" => {
                self.overlay = OverlayMode::OpenWorkspace;
                self.palette_idx = 0;
                self.palette_input.update(cx, |inp, cx| inp.clear(cx));
            }
            "workspace.new_workspace" => {
                self.overlay = OverlayMode::NewWorkspace;
                self.palette_idx = 0;
                self.palette_input.update(cx, |inp, cx| inp.clear(cx));
            }
            "workspace.toggle_sidebar" => {
                let next = !self.sidebar_visible;
                self.set_sidebar_visible(next, cx);
            }
            "workspace.toggle_terminal" | "workspace.toggle_panel" => {
                self.terminal_visible = !self.terminal_visible;
                if self.terminal_visible && self.terminal_view.is_none() {
                    let root = self.workspace_root.clone();
                    let profile = self.terminal_profile();
                    let tv = cx.new(|cx| TerminalView::new(root, profile, cx));
                    let font = self.terminal_font();
                    let size = self.terminal_font_size();
                    tv.update(cx, |t, cx| t.set_font(font, size, cx));
                    self.terminal_view = Some(tv);
                }
            }
            "workspace.zen_mode" => {
                self.zen_mode = !self.zen_mode;
                let next = !self.zen_mode;
                self.set_sidebar_visible(next, cx);
            }
            "workspace.theme_selector" => {
                self.overlay = OverlayMode::ThemeSwitcher;
                self.palette_idx = 0;
            }
            "workspace.view_editor" => self.mode = WorkspaceMode::Editor,
            "workspace.view_python" => self.mode = WorkspaceMode::Python,
            "workspace.file_finder" => {
                self.mode = WorkspaceMode::FileFinder;
                self.file_finder.update(cx, |ff, cx| {
                    ff.set_mode_no_focus(FinderMode::Files, cx)
                });
                self.pending_finder_focus = true;
            }
            "workspace.project_search" => {
                self.mode = WorkspaceMode::FileFinder;
                self.file_finder.update(cx, |ff, cx| {
                    ff.set_mode_no_focus(FinderMode::ProjectSearch, cx)
                });
                self.pending_finder_focus = true;
            }
            "workspace.view_lsp" => self.mode = WorkspaceMode::ProtocolsLsp,
            "workspace.view_utilities" => self.mode = WorkspaceMode::Utilities,
            "workspace.view_settings" | "workspace.open_settings" => {
                self.mode = WorkspaceMode::Settings;
            }
            "editor.markdown_preview" => {
                self.preview_visible = !self.preview_visible;
            }
            "editor.save" => {
                if let Some(tab) = self.tabs.get(self.active_tab).cloned() {
                    let _ = tab.update(cx, |ed, cx| ed.save(cx));
                }
            }
            "editor.save_all" => {
                let tabs = self.tabs.clone();
                for tab in tabs {
                    let _ = tab.update(cx, |ed, cx| ed.save(cx));
                }
            }
            "editor.close_tab" => self.close_tab_at(self.active_tab, cx),
            "editor.next_tab" => {
                if !self.tabs.is_empty() {
                    self.active_tab = (self.active_tab + 1) % self.tabs.len();
                }
            }
            "editor.prev_tab" => {
                if !self.tabs.is_empty() {
                    self.active_tab = (self.active_tab + self.tabs.len() - 1) % self.tabs.len();
                }
            }
            "editor.find" => {
                if let Some(tab) = self.tabs.get(self.active_tab).cloned() {
                    tab.update(cx, |ed, cx| ed.toggle_find(cx));
                }
            }
            "editor.replace" => {
                if let Some(tab) = self.tabs.get(self.active_tab).cloned() {
                    tab.update(cx, |ed, cx| ed.open_replace(cx));
                }
            }
            "editor.goto_line" => {
                if let Some(tab) = self.tabs.get(self.active_tab).cloned() {
                    tab.update(cx, |ed, cx| ed.open_goto_line(cx));
                }
            }
            "editor.format" => {
                if let Some(tab) = self.tabs.get(self.active_tab).cloned() {
                    tab.update(cx, |ed, cx| ed.trigger_format(cx));
                }
            }
            "editor.increase_font_size" => {
                let cur = self.config.settings().editor.font_size;
                self.set_font_size(cur + 0.5, cx);
            }
            "editor.decrease_font_size" => {
                let cur = self.config.settings().editor.font_size;
                self.set_font_size(cur - 0.5, cx);
            }
            "editor.reset_font_size" => self.set_font_size(13.5, cx),
            "workspace.quit" => cx.quit(),
            "python.view" => {
                self.mode = WorkspaceMode::Python;
                cx.notify();
            }
            "python.run_file" => self.python_run_file(cx),
            "python.repl" => self.python_repl(cx),
            "python.ruff_check" => self.python_ruff(cx, "check"),
            "python.ruff_format" => self.python_ruff(cx, "format"),
            "python.pip_install" => self.python_pip_install(cx),
            "python.install_django_stubs" => {
                self.install_django_stubs(cx);
            }
            other => {
                // Delegate to Lua extension host if registered by an extension
                if let Err(err) = self.extension_host.run_command(other) {
                    // Core commands the shell does not dispatch (editor-internal
                    // actions like copy/undo, view-level git ops) must not surface
                    // as errors — they either run in-editor or are display-only.
                    let is_core = ["editor.", "git.", "task.", "workspace."]
                        .iter()
                        .any(|p| other.starts_with(p));
                    if !is_core {
                        self.push_notification(
                            format!("Command `{other}`: {err}"),
                            NotificationLevel::Warning,
                            cx,
                        );
                    }
                } else {
                    for req in self.extension_host.drain_requests() {
                        if let HostRequest::Notify { message, .. } = req {
                            self.push_notification(message, NotificationLevel::Info, cx);
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let primary = ks.modifiers.control || ks.modifiers.platform;
        let shift = ks.modifiers.shift;

        // Escape closes a right-click context menu before anything else.
        if ks.key == "escape" && self.ctx_menu.is_some() {
            self.ctx_menu = None;
            cx.notify();
            return;
        }

        if ks.key == "escape" && self.overlay != OverlayMode::None {
            self.overlay = OverlayMode::None;
            // The palette input held focus; hand it back to the shell so the
            // next shortcut keystroke still reaches on_key_down.
            window.focus(&self.focus_handle);
            cx.notify();
            return;
        }

        // Settings is a full-screen view mode, not an overlay, so it needs an
        // explicit exit: Escape returns to the editor.
        if ks.key == "escape" && self.mode == WorkspaceMode::Settings {
            self.mode = WorkspaceMode::Editor;
            window.focus(&self.focus_handle);
            cx.notify();
            return;
        }

        if primary {
            self.handle_global_shortcut(ks.key.as_str(), shift, ks.modifiers.alt, primary, cx);
            return;
        }
        // Tab cycling from the shell itself (the editor forwards Tab via
        // GlobalShortcut, so this covers shell-focused contexts like the tab
        // strip / title bar): Tab → next, Shift+Tab → previous.
        if ks.key == "tab" {
            self.cycle_tab(!shift, cx);
        }
    }
}

impl AppShell {
    /// Runs the shell's primary-modifier shortcuts. Shared by the shell's own
    /// `on_key_down` and the `GlobalShortcut` events forwarded from the editor
    /// and terminal, so shortcuts work no matter which view holds focus.
    fn handle_global_shortcut(
        &mut self,
        key: &str,
        shift: bool,
        alt: bool,
        ctrl: bool,
        cx: &mut Context<Self>,
    ) {
        match key {
            "k" => {
                self.open_overlay_deferred(OverlayMode::CommandPalette, cx);
            }
            "n" if !shift => {
                self.open_overlay_deferred(OverlayMode::NewFile, cx);
            }
            "o" if !shift => {
                self.open_overlay_deferred(OverlayMode::OpenFolder, cx);
            }
            // Font size: Ctrl+= / Ctrl++ up, Ctrl+- down, Ctrl+0 reset.
            // Hold Alt for the UI scale equivalents (Ctrl+Alt+= / - / 0).
            "=" | "+" => {
                if alt {
                    let next = Theme::global(cx).ui_scale + 0.1;
                    self.set_ui_scale(next, cx);
                } else {
                    let cur = self.config.settings().editor.font_size;
                    self.set_font_size(cur + 0.5, cx);
                }
            }
            "-" => {
                if alt {
                    let next = Theme::global(cx).ui_scale - 0.1;
                    self.set_ui_scale(next, cx);
                } else {
                    let cur = self.config.settings().editor.font_size;
                    self.set_font_size(cur - 0.5, cx);
                }
            }
            "0" => {
                if alt {
                    self.set_ui_scale(1.0, cx);
                } else {
                    self.set_font_size(13.5, cx);
                }
            }
            "p" if shift => {
                self.open_overlay_deferred(OverlayMode::CommandPalette, cx);
            }
            "p" if !shift => {
                self.mode = WorkspaceMode::FileFinder;
                self.file_finder
                    .update(cx, |ff, cx| ff.set_mode_no_focus(FinderMode::Files, cx));
                self.pending_finder_focus = true;
                cx.notify();
            }
            "f" if shift => {
                self.mode = WorkspaceMode::FileFinder;
                self.file_finder
                    .update(cx, |ff, cx| ff.set_mode_no_focus(FinderMode::ProjectSearch, cx));
                self.pending_finder_focus = true;
                cx.notify();
            }
            "b" => {
                let next = !self.sidebar_visible;
                self.set_sidebar_visible(next, cx);
            }
            // Tab switching (reached from any focused view via forwarding):
            //   Tab            → next tab
            //   Shift+Tab      → previous tab
            //   Ctrl+Tab       → previous tab
            //   Ctrl+Shift+Tab → next tab
            "tab" if ctrl && shift => {
                self.cycle_tab(true, cx);
            }
            "tab" if ctrl => {
                self.cycle_tab(false, cx);
            }
            "tab" if shift => {
                self.cycle_tab(false, cx);
            }
            "tab" => {
                self.cycle_tab(true, cx);
            }
            "`" => {
                self.toggle_terminal_deferred(cx);
            }
            "," => {
                self.mode = WorkspaceMode::Settings;
                cx.notify();
            }
            // View switching (the dock used to provide these; keep them on
            // the keyboard now that the dock is gone):
            //   Ctrl+1 Editor · Ctrl+2 Python · Ctrl+3 LSP · Ctrl+4 Utilities · Ctrl+5 Settings
            "1" => {
                self.mode = WorkspaceMode::Editor;
                cx.notify();
            }
            "2" => {
                self.mode = WorkspaceMode::Python;
                cx.notify();
            }
            "3" => {
                self.mode = WorkspaceMode::ProtocolsLsp;
                cx.notify();
            }
            "4" => {
                self.mode = WorkspaceMode::Utilities;
                cx.notify();
            }
            "5" => {
                self.mode = WorkspaceMode::Settings;
                cx.notify();
            }
            // Ctrl+R runs the active Python file.
            "r" => {
                self.python_run_file(cx);
            }
            "q" => {
                cx.quit();
            }
            _ => {}
        }
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::global(cx).clone();
        window.set_rem_size(px(16.0 * theme.ui_scale));

        // ── Focus management ───────────────────────────────────────────────
        if !self.focus_bootstrapped {
            self.focus_bootstrapped = true;
            window.focus(&self.focus_handle);
        }
        if self.restore_focus {
            self.restore_focus = false;
            window.focus(&self.focus_handle);
        }
        if self.pending_overlay_focus {
            self.pending_overlay_focus = false;
            if self.overlay != OverlayMode::None {
                self.palette_input.read(cx).focus(window);
            }
        }
        if self.pending_terminal_focus {
            self.pending_terminal_focus = false;
            if self.terminal_visible {
                if let Some(tv) = &self.terminal_view {
                    tv.read(cx).focus(window);
                }
            }
        }
        if self.pending_finder_focus {
            self.pending_finder_focus = false;
            if self.mode == WorkspaceMode::FileFinder {
                self.file_finder.update(cx, |ff, cx| ff.focus_query(window, cx));
            }
        }
        if self.pending_editor_focus {
            self.pending_editor_focus = false;
            if self.mode == WorkspaceMode::Editor {
                if let Some(ed) = self.tabs.get(self.active_tab).cloned() {
                    ed.read(cx).focus(window);
                }
            }
        }
        let active_ed = self.tabs.get(self.active_tab).cloned();

        // ── Design tokens ──────────────────────────────────────────────────
        // Radius scale: 4 controls · 6 panels · 8 rail/floating.
        let r_ctrl = px(4.0);
        let r_panel = px(6.0);
        let r_rail = px(8.0);

        // ── Derived chrome data ───────────────────────────────────────────
        let (active_lang, active_mode_label, _active_dirty) = if let Some(ed) = &active_ed {
            let r = ed.read(cx);
            (
                r.language_name().to_string(),
                r.mode_label(),
                r.is_dirty(),
            )
        } else {
            ("plain".into(), "NORMAL", false)
        };
        // In the Python panel, surface the panel as the active mode label.
        let active_mode_label = if self.mode == WorkspaceMode::Python {
            "PYTHON".to_string()
        } else {
            active_mode_label.to_string()
        };

        let ui_cfg = self.config.settings().ui.clone();
        let workspace_name = self
            .workspace_root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace")
            .to_string();

        let active_path = active_ed
            .as_ref()
            .and_then(|e| e.read(cx).path().map(Path::to_path_buf));

        let breadcrumb = active_ed
            .as_ref()
            .and_then(|ed| ed.read(cx).path())
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("no file")
            .to_string();
        let (diag_errors, diag_warnings) = active_ed
            .as_ref()
            .map(|ed| ed.read(cx).diagnostic_counts())
            .unwrap_or((0, 0));
        let file_count = self.tree_nodes.iter().filter(|n| !n.is_dir).count();
        let cursor_pos_text = format!("Ln {}, Col {}", self.cursor_line + 1, self.cursor_col + 1);

        // ── Activity rail (vertical icon navigation) ─────────────────────
        // A slim always-visible rail on the far left. Each icon is a primary
        // nav target; the active icon is tinted with the accent and gets a
        // soft highlight, inactive icons are muted with a hover state.
        let rail_active_files = self.sidebar_visible && self.mode == WorkspaceMode::Editor;
        let rail_active_python = self.mode == WorkspaceMode::Python;
        let rail_active_search = self.mode == WorkspaceMode::FileFinder;
        let rail_active_terminal = self.terminal_visible;
        let rail_active_settings = self.mode == WorkspaceMode::Settings;

        let rail_btn = |id: &'static str, icon_name: &str, active: bool, color: gpui::Hsla| {
            div()
                .id(id)
                .w(theme.scaled(32.0))
                .h(theme.scaled(32.0))
                .rounded(r_rail)
                .flex()
                .items_center()
                .justify_center()
                .bg(if active {
                    Theme::with_alpha(theme.accent, 0.14)
                } else {
                    gpui::transparent_black()
                })
                .hover(|s| s.bg(theme.surface_hover))
                .cursor_pointer()
                .child(icon(icon_name, 18.0, if active { theme.accent } else { color }))
        };

        let activity_rail = div()
            .id("activity-rail")
            .w(theme.scaled(48.0))
            .h_full()
            .bg(theme.surface)
            .border_r_1()
            .border_color(theme.border)
            .flex()
            .flex_col()
            .items_center()
            .py(theme.scaled(10.0))
            .gap(theme.scaled(6.0))
            .child(
                rail_btn("rail-files", "file-text", rail_active_files, theme.text_muted)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.set_sidebar_visible(true, cx);
                        if this.mode != WorkspaceMode::Editor {
                            this.mode = WorkspaceMode::Editor;
                        }
                        cx.notify();
                    })),
            )
            .child(
                rail_btn("rail-python", "play", rail_active_python, theme.success)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.mode = WorkspaceMode::Python;
                        cx.notify();
                    })),
            )
            .child(
                rail_btn("rail-search", "search", rail_active_search, theme.text_muted)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.mode = WorkspaceMode::FileFinder;
                        this.pending_finder_focus = true;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                rail_btn("rail-terminal", "terminal", rail_active_terminal, theme.text_muted)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                        this.toggle_terminal(window, cx);
                    })),
            )
            .child(
                rail_btn("rail-settings", "settings", rail_active_settings, theme.text_muted)
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                        this.mode = WorkspaceMode::Settings;
                        cx.notify();
                    })),
            )
            .into_any_element();

        // ── Tab strip ──────────────────────────────────────────────────────
        let tab_strip_el: Option<gpui::AnyElement> = if self.tabs.is_empty() {
            None
        } else {
            let mut tab_els: Vec<_> = Vec::new();
            for (i, tab) in self.tabs.iter().enumerate() {
                let r = tab.read(cx);
                let title = r.title();
                let dirty = r.is_dirty();
                let active = i == self.active_tab;
                let close_idx = i;
                let pressed_close = Arc::new(AtomicBool::new(false));
                let flag_for_activate = pressed_close.clone();
                tab_els.push(
                    div()
                        .id(("file-tab", i))
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .px(px(11.0))
                        .h(px(32.0))
                        .min_w(px(120.0))
                        .rounded(r_ctrl)
                        .border_1()
                        .border_color(if active {
                            theme.accent
                        } else {
                            gpui::transparent_black()
                        })
                        .bg(if active {
                            Theme::with_alpha(theme.accent, 0.12)
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|s| s.bg(theme.surface_hover))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, _cx| {
                                if !flag_for_activate.load(Ordering::Relaxed) {
                                    if i < this.tabs.len() {
                                        this.active_tab = i;
                                    }
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Middle,
                            cx.listener(move |this, _, _, cx| {
                                this.close_tab_at(close_idx, cx);
                            }),
                        )
                        .child(render_file_icon(&title, active, &theme).flex_shrink_0())
                        .child(
                            div()
                                .flex_1()
                                .text_size(px(11.5))
                                .text_color(if active {
                                    theme.text
                                } else {
                                    theme.text_secondary
                                })
                                .child(if title.chars().count() > 28 {
                                    format!(
                                        "{}\u{2026}",
                                        title.chars().take(27).collect::<String>()
                                    )
                                } else {
                                    title
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .px(px(2.0))
                                .cursor_pointer()
                                .opacity(if dirty { 1.0 } else { 0.45 })
                                .child(
                                    div()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                pressed_close.store(true, Ordering::Relaxed);
                                                this.close_tab_at(close_idx, cx);
                                            }),
                                        )
                                        .child(if dirty {
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded(px(3.0))
                                                .bg(theme.warning)
                                        } else {
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(theme.text_muted)
                                                .child("\u{00d7}")
                                        }),
                                ),
                        ),
                );
            }
            Some(
                div()
                    .w_full()
                    .px(px(8.0))
                    .pt(px(4.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .children(tab_els)
                    .into_any_element(),
            )
        };

        // ── Sidebar tree rows (with right-click context menu) ─────────────
        let filter_q = self.tree_query.trim().to_lowercase();
        let visible_nodes: Vec<&TreeNode> = if filter_q.is_empty() {
            self.tree_nodes.iter().collect()
        } else {
            let mut keep: HashSet<PathBuf> = HashSet::new();
            let mut match_dirs: Vec<PathBuf> = Vec::new();
            for n in &self.tree_nodes {
                if n.path.to_string_lossy().to_lowercase().contains(&filter_q) {
                    keep.insert(n.path.clone());
                    for a in n.path.ancestors() {
                        keep.insert(a.to_path_buf());
                    }
                    if n.is_dir {
                        match_dirs.push(n.path.clone());
                    }
                }
            }
            for n in &self.tree_nodes {
                if match_dirs.iter().any(|d| n.path.starts_with(d)) {
                    keep.insert(n.path.clone());
                }
            }
            self.tree_nodes
                .iter()
                .filter(|n| keep.contains(&n.path))
                .collect()
        };
        let mut tree_rows: Vec<_> = visible_nodes
            .into_iter()
            .enumerate()
            .map(|(i, node)| {
                let is_active = active_path.as_ref() == Some(&node.path);
                let is_expanded = self.expanded_dirs.contains(&node.path);
                let path = node.path.clone();
                let is_dir = node.is_dir;
                let ctx_path = path.clone();
                let indent = node.depth as f32 * 14.0;
                let icon_el = if is_dir {
                    render_folder_icon(is_expanded, &theme)
                } else {
                    render_file_icon(&node.name, is_active, &theme)
                };

                list_row(("tree-node", i), is_active, &theme)
                    .flex_shrink_0()
                    .h(theme.scaled(28.0))
                    .pl(px(10.0 + indent))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if is_dir {
                                if !this.expanded_dirs.remove(&path) {
                                    this.expanded_dirs.insert(path.clone());
                                }
                                this.rebuild_tree();
                                cx.notify();
                            } else {
                                this.open_path(path.clone(), None, cx);
                                this.mode = WorkspaceMode::Editor;
                            }
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .child(
                                div()
                                    .w(px(10.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .child(if is_dir {
                                        icon(
                                            if is_expanded {
                                                "chevron-down"
                                            } else {
                                                "chevron-right"
                                            },
                                            10.0,
                                            Theme::with_alpha(theme.text_muted, 0.7),
                                        )
                                        .into_any_element()
                                    } else {
                                        div().into_any_element()
                                    }),
                            )
                            .child(icon_el.flex_shrink_0())
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(theme.scaled(12.5))
                                    .font_weight(if is_active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if is_active {
                                        theme.accent
                                    } else if is_dir {
                                        theme.text_secondary
                                    } else {
                                        Theme::with_alpha(theme.text_muted, 0.85)
                                    })
                                    .child(node.name.clone()),
                            ),
                    )
                    .when(is_active, |d| {
                        d.child(badge("mod", BadgeTone::Success, &theme))
                    })
                    // Right-click context menu. MouseDownEvent.position is in
                    // window coordinates, so the popover lands at the cursor.
                    .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.ctx_menu = Some(CtxMenu {
                            pos_x: f32::from(event.position.x),
                            pos_y: f32::from(event.position.y),
                            path: ctx_path.clone(),
                            is_dir,
                        });
                        cx.notify();
                    }))
            })
            .collect();
        if tree_rows.is_empty() && !filter_q.is_empty() {
            tree_rows.push(
                div()
                    .id("tree-no-match")
                    .px(px(10.0))
                    .py(px(8.0))
                    .text_size(theme.scaled(11.5))
                    .text_color(theme.text_muted)
                    .child("No files match the filter"),
            );
        }

        // ── Explorer panel (file tree) ────────────────────────────────────
        // A docked column beside the editor, shown when the Files rail target
        // is active. Header carries the workspace name + new/collapse actions;
        // a filter narrows the tree; the footer shows the sidebar shortcut.
        let explorer_panel: Option<gpui::AnyElement> =
            if self.sidebar_visible && self.mode == WorkspaceMode::Editor {
                Some(
                    div()
                        .w(theme.scaled(240.0))
                        .h_full()
                        .bg(Theme::with_alpha(theme.surface_panel, 0.86))
                        .border_r_1()
                        .border_color(theme.border)
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(
                            div()
                                .px(theme.scaled(14.0))
                                .pt(theme.scaled(12.0))
                                .pb(theme.scaled(6.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(section_label("EXPLORER", &theme))
                                .child(
                                    div()
                                        .text_size(theme.scaled(10.5))
                                        .text_color(theme.text_muted)
                                        .child(format!("{} files", file_count)),
                                ),
                        )
                        .child(
                            div()
                                .p(theme.scaled(12.0))
                                .flex()
                                .flex_col()
                                .gap(theme.scaled(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(theme.scaled(7.0))
                                                .text_size(theme.scaled(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_muted)
                                                .child(
                                                    div().child(icon("folder", 12.0, theme.text_muted)),
                                                )
                                                .child(workspace_name.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(theme.scaled(2.0))
                                                .child(
                                                    div()
                                                        .id("new-file-sidebar")
                                                        .px(theme.scaled(6.0))
                                                        .py(theme.scaled(3.0))
                                                        .rounded(r_ctrl)
                                                        .hover(|s| s.bg(theme.surface_hover))
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, window, cx| {
                                                                this.open_overlay(
                                                                    OverlayMode::NewFile,
                                                                    window,
                                                                    cx,
                                                                );
                                                            }),
                                                        )
                                                        .child(icon("file-plus", 13.0, theme.text_secondary)),
                                                )
                                                .child(
                                                    div()
                                                        .id("collapse-sidebar")
                                                        .px(theme.scaled(6.0))
                                                        .py(theme.scaled(3.0))
                                                        .rounded(r_ctrl)
                                                        .hover(|s| s.bg(theme.surface_hover))
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(|this, _, _, cx| {
                                                                this.set_sidebar_visible(false, cx);
                                                            }),
                                                        )
                                                        .child(icon("chevron-right", 14.0, theme.text_secondary)),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("sidebar-tree-filter")
                                        .rounded(r_ctrl)
                                        .bg(theme.surface)
                                        .border_1()
                                        .border_color(theme.border)
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .child(self.tree_filter.clone()),
                                )
                                .child(
                                    div()
                                        .id("sidebar-tree-scroll")
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_hidden()
                                        .track_scroll(&self.tree_handle)
                                        .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                                            let dy = match event.delta {
                                                ScrollDelta::Lines(pt) => pt.y * 24.0,
                                                ScrollDelta::Pixels(pt) => f32::from(pt.y),
                                            };
                                            let cur = this.tree_handle.offset();
                                            this.tree_handle.set_offset(gpui::Point {
                                                x: cur.x,
                                                y: cur.y + px(dy),
                                            });
                                            cx.notify();
                                        }))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .children(tree_rows),
                                ),
                        )
                        .child(
                            div()
                                .px(theme.scaled(12.0))
                                .py(theme.scaled(9.0))
                                .border_t_1()
                                .border_color(theme.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(theme.scaled(10.5))
                                .text_color(theme.text_muted)
                                .child("Explorer")
                                .child(kbd("\u{2318}B", &theme)),
                        )
                        .into_any_element(),
                )
            } else {
                None
            };

        // ── Editor / center view ──────────────────────────────────────────
        let editor_view: gpui::AnyElement = {
                let preview_el = if self.preview_visible {
                    active_ed.as_ref().map(|ed| {
                        let r = ed.read(cx);
                        let ext = r
                            .path()
                            .and_then(|p| p.extension())
                            .and_then(|e| e.to_str())
                            .unwrap_or("md");
                        viewer_pane::render_preview(ext, &r.text(), &theme)
                    })
                } else {
                    None
                };

                div()
                    .flex_1()
                    .h_full()
                    .bg(theme.surface)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    // Breadcrumb bar: active file path under the tabs.
                    .child(
                        div()
                            .w_full()
                            .h(theme.scaled(26.0))
                            .px(theme.scaled(12.0))
                            .bg(theme.surface_panel)
                            .border_b_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .gap(theme.scaled(6.0))
                            .text_size(theme.scaled(11.0))
                            .text_color(theme.text_muted)
                            .child(icon("file", 12.0, theme.text_muted).flex_shrink_0())
                            .child(breadcrumb.clone()),
                    )
                    // Slim contextual action bar: only on-demand toggles.
                    .child(
                        div()
                            .w_full()
                            .h(theme.scaled(34.0))
                            .px(theme.scaled(8.0))
                            .bg(theme.surface_panel)
                            .border_b_1()
                            .border_color(theme.border)
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(theme.scaled(4.0))
                            .child(
                                button(
                                    "ed-toggle-preview",
                                    "Preview",
                                    if self.preview_visible {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    },
                                    &theme,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.preview_visible = !this.preview_visible;
                                    cx.notify();
                                })),
                            )
                            .child(
                                button(
                                    "ed-toggle-term",
                                    "Terminal",
                                    if self.terminal_visible {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    },
                                    &theme,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_terminal(window, cx);
                                })),
                            ),
                    )
                    .when_some(tab_strip_el, |d, el| d.child(el))
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .flex()
                            .overflow_hidden()
                            .when_some(active_ed.clone(), |d, ed| {
                                d.child(div().flex_1().h_full().overflow_hidden().child(ed))
                            })
                            .when_some(preview_el, |d, prev| {
                                d.child(
                                    div()
                                        .w(px(460.0))
                                        .h_full()
                                        .bg(theme.surface_panel)
                                        .overflow_hidden()
                                        .child(prev),
                                )
                            }),
                    )
                    .into_any_element()
        };
        let center_view = match self.mode {
            WorkspaceMode::Editor | WorkspaceMode::FileFinder => editor_view,
            WorkspaceMode::Python => self.python_view.clone().into_any_element(),
            WorkspaceMode::ProtocolsLsp => self.lsp_view.clone().into_any_element(),
            WorkspaceMode::Utilities => self.utilities_view.clone().into_any_element(),
            WorkspaceMode::Theme => self.theme_studio_view.clone().into_any_element(),
            WorkspaceMode::Settings => self.settings_view.clone().into_any_element(),
        };

        // ── Overlay modal ───────────────────────────────────────────────────
        let overlay_el = match self.overlay {
            OverlayMode::None => None,
            OverlayMode::CommandPalette => {
                let q = self.palette_input.read(cx).value().to_string();
                let matches = self.commands.fuzzy_search(&q);
                let nav_mode = self.config.settings().editor.navigation_mode;
                let mac = cfg!(target_os = "macos");
                let mut key_hints: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                for spec in blur_core::keymap::default_bindings_for_platform(nav_mode, mac) {
                    key_hints
                        .entry(spec.command)
                        .or_insert_with(|| blur_core::keymap::display_keys(&spec.keys, mac));
                }
                let mut items: Vec<_> = Vec::new();
                let mut seen: std::collections::HashSet<String> =
                    std::collections::HashSet::new();
                items.extend(
                    matches
                        .iter()
                        .take(12)
                        .enumerate()
                        .flat_map(|(i, (cmd, _, _))| {
                            let active = i == self.palette_idx;
                            let cmd_id = cmd.id.clone();
                            let (icon_name, icon_color) =
                                command_icon(&cmd.id, &cmd.category, &theme);
                            let hint = key_hints.get(&cmd.id).cloned();
                            let row_bg = theme.surface_elevated;
                            let mut out: Vec<gpui::Stateful<gpui::Div>> = Vec::new();
                            if seen.insert(cmd.category.clone()) {
                                out.push(
                                    div()
                                        .id(("pal-cat", i))
                                        .px(theme.scaled(10.0))
                                        .pt(theme.scaled(8.0))
                                        .pb(theme.scaled(3.0))
                                        .text_size(theme.scaled(10.0))
                                        .text_color(theme.text_muted)
                                        .child(cmd.category.clone()),
                                );
                            }
                            out.push(
                                div()
                                    .id(("pal-cmd", i))
                                    .h(px(30.0))
                                    .px(px(10.0))
                                    .rounded(r_ctrl)
                                    .flex()
                                    .items_center()
                                    .gap(px(9.0))
                                    .bg(if active { row_bg } else { gpui::transparent_black() })
                                    .border_1()
                                    .border_color(if active {
                                        Theme::with_alpha(theme.accent, 0.20)
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(move |s| s.bg(row_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            this.overlay = OverlayMode::None;
                                            window.focus(&this.focus_handle);
                                            this.run_command(&cmd_id, cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(3.0))
                                            .h(px(12.0))
                                            .rounded(px(1.5))
                                            .bg(if active {
                                                theme.accent
                                            } else {
                                                gpui::transparent_black()
                                            }),
                                    )
                                    .child(icon(
                                        icon_name,
                                        15.0,
                                        if active { theme.accent } else { icon_color },
                                    )
                                    .flex_shrink_0())
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(px(12.5))
                                            .text_color(if active {
                                                theme.text
                                            } else {
                                                theme.text_secondary
                                            })
                                            .child(cmd.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(theme.text_muted)
                                            .child(cmd.id.clone()),
                                    )
                                    .child(div().when_some(hint, |d, k| d.child(kbd(&k, &theme)))),
                            );
                            out
                        }),
                );

                Some(render_modal_shell(
                    ">",
                    self.palette_input.clone(),
                    items,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        this.overlay = OverlayMode::None;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    }),
                ))
            }
            OverlayMode::ThemeSwitcher => {
                let q = self.palette_input.read(cx).value().to_lowercase();
                let registry = cx.global::<ThemeRegistry>().clone();
                let current_name = theme.name.clone();
                let items: Vec<_> = registry
                    .list()
                    .iter()
                    .filter(|t| q.is_empty() || t.name.to_lowercase().contains(&q))
                    .enumerate()
                    .map(|(i, def)| {
                        let active = i == self.palette_idx;
                        let is_current = def.name.eq_ignore_ascii_case(&current_name);
                        let name = def.name.clone();
                        let swatches = def.preview_swatches.iter().map(|hex| {
                            div()
                                .w(px(12.0))
                                .h(px(12.0))
                                .rounded(px(6.0))
                                .bg(blur_theme::parse_hex(hex))
                        });

                        list_row(("pal-theme", i), active, &theme)
                            .h(px(48.0))
                            .px(px(12.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    this.apply_theme(&name, cx);
                                    this.overlay = OverlayMode::None;
                                    window.focus(&this.focus_handle);
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text)
                                                    .child(def.name.clone()),
                                            )
                                            .when(is_current, |d| {
                                                d.child(badge("ACTIVE", BadgeTone::Accent, &theme))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme.text_muted)
                                            .child(def.description.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .children(swatches),
                            )
                    })
                    .collect();

                Some(render_modal_shell(
                    "> theme",
                    self.palette_input.clone(),
                    items,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        this.overlay = OverlayMode::None;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    }),
                ))
            }
            OverlayMode::NewFile => {
                let q = self.palette_input.read(cx).value().trim().to_string();
                let preview = if q.is_empty() {
                    "Type a relative path (e.g. src/new_file.rs) or press Enter for an untitled buffer"
                        .to_string()
                } else {
                    format!("Create and open: {}", self.workspace_root.join(&q).display())
                };
                let rows = vec![list_row("new-file-hint", true, &theme)
                    .h(px(36.0))
                    .child(
                        div()
                            .text_size(theme.scaled(12.0))
                            .text_color(theme.text_secondary)
                            .child(preview),
                    )];
                Some(render_modal_shell(
                    "New File:",
                    self.palette_input.clone(),
                    rows,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        this.overlay = OverlayMode::None;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    }),
                ))
            }
            OverlayMode::OpenFile => {
                let q = self.palette_input.read(cx).value().trim().to_string();
                let preview = if q.is_empty() {
                    "Type a file path (absolute, ~/…, or workspace-relative) and press Enter"
                        .to_string()
                } else {
                    format!("Open: {}", self.resolve_workspace_path(&q).display())
                };
                let rows = vec![list_row("open-file-hint", true, &theme)
                    .h(px(36.0))
                    .child(
                        div()
                            .text_size(theme.scaled(12.0))
                            .text_color(theme.text_secondary)
                            .child(preview),
                    )];
                Some(render_modal_shell(
                    "Open File:",
                    self.palette_input.clone(),
                    rows,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        this.overlay = OverlayMode::None;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    }),
                ))
            }
            OverlayMode::OpenFolder => {
                let q = self.palette_input.read(cx).value().trim().to_string();
                let preview = if q.is_empty() {
                    "Type a folder path and press Enter to open it as the workspace".to_string()
                } else {
                    format!("Open folder: {}", self.resolve_workspace_path(&q).display())
                };
                let rows = vec![list_row("open-folder-hint", true, &theme)
                    .h(px(36.0))
                    .child(
                        div()
                            .text_size(theme.scaled(12.0))
                            .text_color(theme.text_secondary)
                            .child(preview),
                    )];
                Some(render_modal_shell(
                    "Open Folder:",
                    self.palette_input.clone(),
                    rows,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        this.overlay = OverlayMode::None;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    }),
                ))
            }
            OverlayMode::OpenWorkspace => {
                let q = self.palette_input.read(cx).value().trim().to_string();
                let recents = blur_workspace::persistence::recent_workspaces();
                let preview = if q.is_empty() {
                    "Type a folder or .blur-workspace.json path · Enter opens the most recent"
                        .to_string()
                } else {
                    format!("Open: {}", self.resolve_workspace_path(&q).display())
                };
                let mut rows: Vec<gpui::Stateful<gpui::Div>> = Vec::new();
                rows.push(
                    list_row("open-ws-hint", q.is_empty(), &theme)
                        .h(px(32.0))
                        .child(
                            div()
                                .text_size(theme.scaled(12.0))
                                .text_color(theme.text_secondary)
                                .child(preview),
                        ),
                );
                for (i, recent) in recents.iter().take(6).enumerate() {
                    let path = recent.clone();
                    rows.push(
                        list_row(("recent-ws", i), false, &theme)
                            .h(px(30.0))
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                this.overlay = OverlayMode::None;
                                this.switch_workspace(path.clone(), cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        icon("chevron-right", 11.0, theme.warning)
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_size(theme.scaled(12.0))
                                            .text_color(theme.text_secondary)
                                            .child(recent.display().to_string()),
                                    ),
                            ),
                    );
                }
                Some(render_modal_shell(
                    "Open Workspace:",
                    self.palette_input.clone(),
                    rows,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        this.overlay = OverlayMode::None;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    }),
                ))
            }
            OverlayMode::NewWorkspace => {
                let q = self.palette_input.read(cx).value().trim().to_string();
                let preview = if q.is_empty() {
                    "Type a name or path (e.g. my-project) and press Enter to create + open it"
                        .to_string()
                } else {
                    format!(
                        "Create workspace: {} (with .blur/config.toml)",
                        self.resolve_workspace_path(&q).display()
                    )
                };
                let rows = vec![list_row("new-ws-hint", true, &theme)
                    .h(px(36.0))
                    .child(
                        div()
                            .text_size(theme.scaled(12.0))
                            .text_color(theme.text_secondary)
                            .child(preview),
                    )];
                Some(render_modal_shell(
                    "New Workspace:",
                    self.palette_input.clone(),
                    rows,
                    &theme,
                    cx.listener(|this, _, window, cx| {
                        this.overlay = OverlayMode::None;
                        window.focus(&this.focus_handle);
                        cx.notify();
                    }),
                ))
            }
        };

        // ── Title bar (slim, top) ─────────────────────────────────────────
        // Workspace name + active-file breadcrumb on the left; command palette
        // and theme switcher on the right. Navigation now lives in the rail.
        let toolbar_el = div()
            .id("toolbar")
            .w_full()
            .h(theme.scaled(36.0))
            .bg(Theme::with_alpha(theme.surface_panel, 0.72))
            .border_b_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .px(theme.scaled(12.0))
            .gap(theme.scaled(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.scaled(7.0))
                    .min_w(px(0.0))
                    .child(icon("folder", 13.0, theme.text_muted).flex_shrink_0())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .text_size(theme.scaled(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text)
                                    .child(workspace_name.clone()),
                            )
                            .when(ui_cfg.top_bar_breadcrumb, |d| {
                                d.child(
                                    div()
                                        .text_size(theme.scaled(10.5))
                                        .text_color(theme.text_muted)
                                        .child(breadcrumb),
                                )
                            }),
                    ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.scaled(4.0))
                    .child(
                        toolbar_icon_btn("toolbar-palette", "command", theme.accent, &theme)
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                this.open_overlay_deferred(OverlayMode::CommandPalette, cx);
                            })),
                    )
                    .child(
                        toolbar_icon_btn("toolbar-theme", "palette", theme.accent_secondary, &theme)
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                this.open_overlay_deferred(OverlayMode::ThemeSwitcher, cx);
                            })),
                    ),
            )
            .into_any_element();

        // ── Status bar ─────────────────────────────────────────────────────
        // Python context chip: interpreter + project when a Python project is
        // detected (or an interpreter is available), shown in the status bar.
        let python_status: Option<(String, gpui::Hsla)> = match (
            &self.python_interpreter,
            &self.python_project,
        ) {
            (Some(interp), Some(proj)) => Some((
                format!("\u{1f40d} {} \u{00b7} {}", interp.display_name(), proj.name),
                theme.success,
            )),
            (Some(interp), None) => Some((
                format!("\u{1f40d} {}", interp.display_name()),
                theme.accent_secondary,
            )),
            _ => None,
        };

        let status_bar_el = div()
            .id("status-bar")
            .w_full()
            .h(theme.scaled(22.0))
            .bg(Theme::with_alpha(theme.surface_panel, 0.85))
            .border_t_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .px(theme.scaled(12.0))
            .gap(theme.scaled(14.0))
            .text_size(theme.scaled(11.0))
            .child(status_item(active_mode_label.clone(), theme.text_secondary))
            .child(status_item(active_lang.clone(), theme.text_muted))
            .child(status_item(cursor_pos_text.clone(), theme.text_muted))
            .children(
                python_status
                    .map(|(text, color)| status_item(text, color))
                    .into_iter()
                    .collect::<Vec<_>>(),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(theme.scaled(14.0))
                    .child(
                        if diag_errors > 0 {
                            status_item(format!("\u{2715} {} errors", diag_errors), theme.error)
                        } else if diag_warnings > 0 {
                            status_item(format!("\u{26a0} {} warnings", diag_warnings), theme.warning)
                        } else {
                            status_item("\u{2713} no problems", theme.success)
                        },
                    )
                    .child(status_item(format!("{} files", file_count), theme.text_muted)),
            )
            .into_any_element();

        // ── Right-click context menu popover ──────────────────────────────
        let ctx_menu_el: Option<gpui::AnyElement> = self.ctx_menu.as_ref().map(|menu| {
            let path = menu.path.clone();
            let is_dir = menu.is_dir;
            let p_open = path.clone();
            let p_copy = path.clone();
            let p_del = path.clone();
            div()
                .id("ctx-menu-scrim")
                .absolute()
                .inset_0()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.ctx_menu = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("ctx-menu-popover")
                        .absolute()
                        .left(px(menu.pos_x))
                        .top(px(menu.pos_y))
                        .w(theme.scaled(180.0))
                        .bg(theme.surface_elevated)
                        .border_1()
                        .border_color(theme.border_strong)
                        .rounded(r_panel)
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation()
                        })
                        .child(
                            ctx_menu_item("ctx-open", "Open", false, &theme)
                                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                    this.ctx_menu = None;
                                    this.open_path(p_open.clone(), None, cx);
                                    this.mode = WorkspaceMode::Editor;
                                    cx.notify();
                                })),
                        )
                        .when(is_dir, |d| {
                            d.child(
                                ctx_menu_item("ctx-new-file", "New File", false, &theme)
                                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| {
                                        this.ctx_menu = None;
                                        this.open_overlay(OverlayMode::NewFile, window, cx);
                                    })),
                            )
                        })
                        .child(
                            ctx_menu_item("ctx-copy-path", "Copy Path", false, &theme)
                                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                    this.ctx_menu = None;
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        p_copy.display().to_string(),
                                    ));
                                    cx.notify();
                                })),
                        )
                        .child(
                            ctx_menu_item("ctx-delete", "Delete", true, &theme)
                                .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                                    this.ctx_menu = None;
                                    this.delete_path(p_del.clone(), is_dir, cx);
                                })),
                        ),
                )
                .into_any_element()
        });

        // ── Root assembly ──────────────────────────────────────────────────
        // Layout: [activity rail] [explorer panel] [title bar + editor] [status bar]
        // The rail is always present; the explorer panel sits beside the editor.
        div()
            .relative()
            .size_full()
            .bg(theme.canvas)
            .text_color(theme.text)
            .flex()
            .flex_col()
            .when(!ui_cfg.ui_font_family.trim().is_empty(), |d| {
                d.font_family(ui_cfg.ui_font_family.trim().to_string())
            })
            .text_size(px(ui_cfg.ui_font_size))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .overflow_hidden()
            // Title bar spans the full width above the rail + content.
            .child(toolbar_el)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(activity_rail)
                    .child(
                        match explorer_panel {
                            Some(ep) => div()
                                .flex()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .overflow_hidden()
                                .child(ep)
                                .child(center_view)
                                .into_any_element(),
                            None => div()
                                .flex()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .overflow_hidden()
                                .child(center_view)
                                .into_any_element(),
                        },
                    )
                    .into_any_element(),
            )
            .child(status_bar_el)
            // File picker overlay: floats over the live editor (no dark canvas).
            .when(self.mode == WorkspaceMode::FileFinder, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .child(self.file_finder.clone().into_any_element()),
                )
            })
            // Terminal slide-up (bottom), above the status bar.
            .when(self.terminal_visible, |d| {
                d.child(
                    div()
                    .absolute()
                    .left(px(12.0))
                    .right(px(12.0))
                    .bottom(theme.scaled(34.0))
                    .h(theme.scaled(230.0))
                    .bg(theme.surface_panel)
                    .border_1()
                    .border_color(theme.border_strong)
                    .rounded(r_rail)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(
                        div()
                            .w_full()
                            .h(theme.scaled(30.0))
                            .px(theme.scaled(14.0))
                            .bg(theme.surface)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(section_label("TERMINAL \u{00b7} PTY", &theme))
                            .child(
                                button(
                                    "term-close",
                                    "Hide",
                                    ButtonVariant::Ghost,
                                    &theme,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.terminal_visible = false;
                                    this.terminal_view = None;
                                    cx.notify();
                                })),
                            ),
                    )
                    .when_some(self.terminal_view.clone(), |d, tv| {
                        d.child(div().flex_1().overflow_hidden().child(tv))
                    }),
                )
            })
            // Floating modal overlay.
            .when_some(overlay_el, |d, el| {
                let s = self.config.settings();
                let font = if s.editor.font_family.trim().is_empty() {
                    theme.mono_font.clone()
                } else {
                    s.editor.font_family.clone()
                };
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .font_family(font)
                        .child(el),
                )
            })
            .when_some(ctx_menu_el, |d, el| d.child(el))
            // Toast notification stack.
            .when(!self.notifications.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(14.0))
                        .bottom(px(14.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .children(
                            self.notifications
                                .iter()
                                .map(|n| notification_toast(n, &theme)),
                        ),
                )
            })
    }
}

/// Glyph + tint for a command-palette row (icon-per-command treatment).
/// Lucide icon name (see `crates/blur/assets/icons`) + tint for a command.
fn command_icon(id: &str, category: &str, theme: &Theme) -> (&'static str, gpui::Hsla) {
    match id {
        "workspace.new_file" | "workspace.open_file" => ("file-plus", theme.accent),
        "workspace.file_finder" | "workspace.project_search" => ("search", theme.accent),
        "workspace.open_folder" => ("folder-open", theme.warning),
        "workspace.open_workspace" | "workspace.new_workspace" => ("layout-dashboard", theme.warning),
        "workspace.theme_selector" => ("palette", theme.accent_secondary),
        "workspace.command_palette" => ("command", theme.accent),
        "workspace.toggle_sidebar" | "workspace.toggle_panel" => ("panel-left", theme.text_secondary),
        "workspace.toggle_terminal" | "workspace.new_terminal" => ("terminal", theme.success),
        "workspace.open_settings" | "workspace.view_settings" => ("settings", theme.text_muted),
        "workspace.zen_mode" => ("focus", theme.text_secondary),
        "workspace.view_editor" => ("code", theme.accent),
        "workspace.view_python" => ("play", theme.success),
        "workspace.view_lsp" => ("plug", theme.success),
        "workspace.view_utilities" => ("wrench", theme.warning),
        "workspace.quit" => ("x", theme.error),
        "python.run_file" | "python.repl" => ("play", theme.success),
        "python.ruff_check" | "python.ruff_format" => ("braces", theme.accent_secondary),
        "python.pip_install" => ("file-plus", theme.accent_secondary),
        "python.install_django_stubs" => ("plug", theme.warning),
        "python.view" => ("play", theme.success),
        "editor.increase_font_size" | "editor.decrease_font_size" | "editor.reset_font_size" => {
            ("type", theme.accent)
        }
        _ if id.starts_with("editor.") => ("pencil", theme.accent),
        _ if id.starts_with("task.") => ("play", theme.warning),
        _ if id.starts_with("workspace.") => ("layout-dashboard", theme.accent),
        _ => match category {
            "Editor" => ("file-text", theme.accent),
            "Tasks" => ("play", theme.warning),
            "Workspace" => ("layout-dashboard", theme.accent),
            _ => ("command", theme.text_muted),
        },
    }
}

fn render_folder_icon(expanded: bool, theme: &Theme) -> gpui::Svg {
    let color = if expanded {
        theme.accent
    } else {
        Theme::with_alpha(theme.text_muted, 0.75)
    };
    icon(
        if expanded { "folder-open" } else { "folder" },
        13.0,
        color,
    )
}

fn render_file_icon(name: &str, active: bool, theme: &Theme) -> gpui::Svg {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let color = if active {
        theme.accent
    } else {
        match ext {
            "rs" => theme.warning,
            "toml" | "yaml" | "yml" | "json" => theme.accent_secondary,
            "md" | "txt" => theme.text_secondary,
            "ts" | "tsx" | "js" | "jsx" => theme.syn_function,
            "py" => theme.success,
            _ => Theme::with_alpha(theme.text_muted, 0.7),
        }
    };
    let glyph = match ext {
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" => "file-code",
        "toml" | "yaml" | "yml" | "json" => "braces",
        "md" | "txt" => "file-text",
        _ => "file",
    };
    icon(glyph, 12.0, color)
}

/// A compact square icon button for the title bar.
/// Hover state is information — every toolbar control responds.
fn toolbar_icon_btn(
    id: impl Into<gpui::ElementId>,
    icon_name: &str,
    color: gpui::Hsla,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(theme.scaled(30.0))
        .h(theme.scaled(30.0))
        .rounded(px(7.0))
        .flex()
        .items_center()
        .justify_center()
        .hover(|s| s.bg(theme.surface_hover))
        .cursor_pointer()
        .child(icon(icon_name, 15.0, color))
}

/// A single row in a right-click context menu.
/// Destructive items render in the error tone and sit last.
/// Returns a styled stateful row; the caller attaches the click handler.
fn ctx_menu_item(
    id: impl Into<gpui::ElementId>,
    label: &str,
    destructive: bool,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let fg = if destructive {
        theme.error
    } else {
        theme.text
    };
    div()
        .id(id)
        .h(theme.scaled(30.0))
        .px(theme.scaled(12.0))
        .flex()
        .items_center()
        .text_size(theme.scaled(12.5))
        .text_color(fg)
        .hover(|s| s.bg(theme.surface_hover))
        .cursor_pointer()
        .child(label.to_string())
}

fn render_modal_shell(
    prefix: &str,
    input: Entity<TextInput>,
    rows: Vec<gpui::Stateful<gpui::Div>>,
    theme: &Theme,
    on_dismiss: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let row_count = rows.len();
    let r_dialog = theme.scaled(10.0);
    div()
        .id("modal-scrim")
        .absolute()
        .inset_0()
        .bg(theme.scrim)
        .flex()
        .justify_center()
        .pt(theme.scaled(96.0))
        .on_mouse_down(MouseButton::Left, on_dismiss)
        .child(
            div()
                .id("modal-box")
                .relative()
                .w(theme.scaled(640.0))
                .max_h(theme.scaled(460.0))
                .rounded(r_dialog)
                .bg(theme.surface)
                .border_1()
                .border_color(theme.border)
                .flex()
                .flex_col()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .h(theme.scaled(46.0))
                        .px(theme.scaled(14.0))
                        .bg(theme.surface)
                        .border_b_1()
                        .border_color(theme.border)
                        .flex()
                        .items_center()
                        .gap(theme.scaled(10.0))
                        .child(
                            div()
                                .text_size(theme.scaled(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_secondary)
                                .child(prefix.to_string()),
                        )
                        .child(div().flex_1().child(input))
                        .child(kbd("esc", theme)),
                )
                .child(
                    div()
                        .flex_1()
                        .p(theme.scaled(6.0))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .gap(theme.scaled(1.0))
                        .children(rows),
                )
                .child(
                    div()
                        .h(theme.scaled(30.0))
                        .px(theme.scaled(14.0))
                        .bg(theme.surface)
                        .border_t_1()
                        .border_color(theme.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(theme.scaled(11.0))
                        .text_color(theme.text_muted)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(theme.scaled(8.0))
                                .child(kbd("\u{2191}\u{2193}", theme))
                                .child("navigate")
                                .child(kbd("\u{21a9}", theme))
                                .child("select")
                                .child(kbd("esc", theme))
                                .child("dismiss"),
                        )
                                .child(format!("{} actions", row_count)),
                ),
        )
}

/// Quote a string for safe use in a POSIX shell command line.
///
/// Wraps in single quotes and escapes embedded single quotes when the value
/// contains characters that the shell would otherwise interpret.
fn shell_quote(s: &str) -> String {
    if s.chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '$' | '`' | '\\' | '|' | '&' | ';' | '<' | '>'))
    {
        format!("'{}'", s.replace('\'', "'\\''"))
    } else {
        s.to_string()
    }
}
