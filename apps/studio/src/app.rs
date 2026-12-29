use std::path::PathBuf;
use std::sync::Arc;

use eframe::CreationContext;
use sf_render::Gpu;

use crate::editor::Editor;
use crate::picker::{Picker, PickerAction};
use crate::recorder::{RecordingOutcome, RecordingScreen};

pub enum Screen {
    /// Starting up: syncing with the backend (floating window, centred).
    Splash(crate::splash::Splash),
    /// Floating recording toolbar (frameless window).
    Picker(Picker),
    /// Countdown / recording HUD in the floating window.
    Recording(RecordingScreen),
    Editor(Box<Editor>),
    /// The editor window is up and shows "Opening …" while the project loads on a background
    /// thread (the spinner keeps turning however long the load takes).
    /// Loading a project; the progress is filled while a Screen Studio project is imported.
    Opening(PathBuf, std::sync::mpsc::Receiver<anyhow::Result<sf_session::Session>>, std::sync::Arc<sf_project::ImportProgress>),
    /// A new, empty project: drop a screencast or video in (or choose one) to start it.
    Blank,
    /// The recent projects and the templates (main window).
    Projects(Box<crate::projects::Projects>),
}

pub struct App {
    pub gpu: Gpu,
    pub screen: Screen,
    pub error: Option<String>,
    pub prefs: Prefs,
    window_mode: WindowMode,
    picker_height: f32,
    placed_once: bool,
    tray: Option<crate::tray::Tray>,
    tray_tried: bool,
    /// Area selection overlay in progress, with the request to start once a rect is chosen.
    area_select: Option<(crate::area_select::AreaSelect, crate::picker::RecordRequest)>,
    window_select: Option<(crate::window_select::WindowSelect, crate::picker::RecordRequest)>,
    /// Frames to wait before restyling the native title bar after `Decorations(true)`.
    titlebar_fix: u8,
    /// Project passed on the command line (`screenforge My.screenforge`), opened on the first frame.
    pending_open: Option<PathBuf>,
    /// The Opening screen is adding a video or another project to the project it reopens
    /// (not importing one).
    appending: bool,
    /// Why adding to the project failed (it reopens as it was), shown once it has.
    append_failed: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// The keep-or-trash question was asked on the way to the projects, not to the toolbar.
    close_to_projects: bool,
    /// SF_START_NEW or SF_SHOW_TEMPLATES was handled.
    started_new: bool,
    /// A file dialog open on its own thread (see `ask`), answering with the pick or `None`.
    picking: Option<std::sync::mpsc::Receiver<Option<PathBuf>>>,
    /// First-launch permissions window.
    perm_setup: Option<crate::permissions::PermissionsSetup>,
    #[cfg(target_os = "macos")]
    about: Option<crate::about::About>,
    /// Closing a just-recorded project: ask keep / move to Trash. `true` = quit afterwards.
    confirm_close: Option<bool>,
    /// Set when the user chose Quit (toolbar or menu bar icon); any other window close in
    /// the editor goes back to the recording toolbar instead of quitting.
    quitting: bool,
    /// Path of the project opened right after recording (marks the editor as fresh).
    fresh_open: Option<PathBuf>,
    /// Toolbar window size and pointer position as of the last frame (`raw_input_hook`).
    last_size: Option<egui::Vec2>,
    last_pointer: Option<egui::Pos2>,
    /// X11: the toolbar window stays at `PICKER_FIXED_H` and takes clicks only on the bar
    /// (plus menus and panels while open) instead of resizing.
    #[cfg(target_os = "linux")]
    input_region: Option<crate::os::InputRegion>,
    /// Windows: the toolbar window is clipped to the pill and whatever is open above it.
    #[cfg(target_os = "windows")]
    window_shape: Option<crate::os::WindowShape>,
    /// Cloud share links being made (rendered and uploaded in the background); a finished one
    /// copies its link and sends a notification, then leaves the list.
    shares: Vec<crate::share::ShareJob>,
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum WindowMode {
    Picker,
    Editor,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    pub recent: Vec<PathBuf>,
    #[serde(default)]
    pub appearance: crate::picker::Appearance,
    /// Look for a newer GitHub release on launch (at most daily).
    #[serde(default = "yes")]
    pub check_updates: bool,
    /// Unix seconds of the last automatic update check.
    #[serde(default)]
    pub last_update_check: Option<u64>,
}

fn yes() -> bool {
    true
}

impl Default for Prefs {
    /// Same as an empty prefs file, so the serde defaults (update check on) apply to new installs.
    fn default() -> Self {
        serde_json::from_str("{\"recent\": []}").expect("prefs defaults")
    }
}

impl Prefs {
    fn path() -> Option<PathBuf> {
        directories::ProjectDirs::from("dev", "screenforge", "ScreenForge").map(|d| d.config_dir().join("prefs.json"))
    }
    pub fn load() -> Self {
        Self::path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        if let Some(p) = Self::path() {
            let _ = std::fs::create_dir_all(p.parent().unwrap());
            let _ = std::fs::write(p, serde_json::to_string_pretty(self).unwrap_or_default());
        }
    }
    pub fn touch(&mut self, path: &std::path::Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(12);
        self.save();
    }
}

pub const EDITOR_SIZE: [f32; 2] = [1440.0, 900.0];
/// Gap between the picker bar and the bottom of the screen (clears the Dock).
pub const PICKER_BOTTOM_GAP: f32 = 96.0;
pub const PICKER_SIZE: [f32; 2] = [1200.0, crate::picker::BAR_WINDOW_H];
/// Toolbar window height when it does not resize (X11): tall enough for any menu or panel.
#[cfg(any(target_os = "linux", target_os = "windows"))]
const PICKER_FIXED_H: f32 = crate::picker::MENU_WINDOW_H;

impl App {
    pub fn new(cc: &CreationContext<'_>) -> Self {
        crate::theme::install_fonts(&cc.egui_ctx);
        crate::theme::apply(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        // the ElevenLabs voices the backend offers, for the Narration panel and the agent
        crate::narration::load_cloud_voices();
        crate::my_voice::load_studio();
        let rs = cc.wgpu_render_state.as_ref().expect("wgpu renderer required");
        let gpu = Gpu::from_parts(Arc::new(rs.device.clone()), Arc::new(rs.queue.clone()));
        let mut prefs = Prefs::load();
        prefs.appearance.apply(&cc.egui_ctx);
        let now = crate::update::now_secs();
        // SF_FAKE_VERSION (testing) checks on every launch
        if prefs.check_updates && (crate::update::due(prefs.last_update_check, now) || std::env::var_os("SF_FAKE_VERSION").is_some()) {
            crate::update::check(&cc.egui_ctx);
            prefs.last_update_check = Some(now);
            prefs.save();
        }
        crate::theme::apply(&cc.egui_ctx);
        let splash = crate::splash::Splash::start(&cc.egui_ctx);
        let perm_setup = (crate::permissions::PermissionsSetup::needed() || std::env::var_os("SF_SHOW_PERMISSIONS").is_some()).then(crate::permissions::PermissionsSetup::start);
        let app = App { gpu, screen: Screen::Splash(splash), error: None, prefs, window_mode: WindowMode::Picker, picker_height: crate::picker::BAR_WINDOW_H, placed_once: false, tray: None, tray_tried: false, area_select: None, window_select: None, titlebar_fix: 0, perm_setup, #[cfg(target_os = "macos")] about: None, confirm_close: None, close_to_projects: false, quitting: false, fresh_open: None, last_size: None, last_pointer: None, #[cfg(target_os = "linux")] input_region: crate::os::InputRegion::new(cc), #[cfg(target_os = "windows")] window_shape: crate::os::WindowShape::new(cc), appending: false, shares: Vec::new(), append_failed: Default::default(), started_new: false, picking: None, pending_open: std::env::args().nth(1).map(PathBuf::from).filter(|p| p.is_dir() || sf_recording::import::is_video(p) || p.extension().is_some_and(|e| e == sf_project::PACKAGE_EXTENSION || e == sf_project::SCREEN_STUDIO_EXTENSION)) };
        crate::open_docs::set_context(&cc.egui_ctx);
        #[cfg(target_os = "macos")]
        crate::about::install(&cc.egui_ctx);
        // a project on the command line opens on the first frame (`pending_open`)
        app
    }

    fn set_window_mode(&mut self, ctx: &egui::Context, mode: WindowMode) {
        if self.window_mode == mode {
            return;
        }
        self.window_mode = mode;
        match mode {
            WindowMode::Editor => {
                crate::vibrancy::set(None, 0.0, 0.0);
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
                // winit keeps the fixed-size window's limits and restores them on Resizable(true)
                #[cfg(target_os = "linux")]
                {
                    ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(egui::Vec2::ZERO));
                    ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize(egui::Vec2::INFINITY));
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Resizable(true));
                // size the window to fit the screen and centre it explicitly (the generic
                // centre helper would use the picker's old size)
                let mon = ctx.input(|i| i.viewport().monitor_size).unwrap_or(egui::vec2(1920.0, 1080.0));
                let w = EDITOR_SIZE[0].min(mon.x - 40.0);
                let h = EDITOR_SIZE[1].min(mon.y - 80.0);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize([w, h].into()));
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition([((mon.x - w) / 2.0).max(0.0), ((mon.y - h) / 2.0 - 10.0).max(0.0)].into()));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.titlebar_fix = 3;
            }
            WindowMode::Picker => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Resizable(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("Bastet Studio".into()));
                Self::place_picker(ctx, PICKER_SIZE[0], self.picker_window_h(self.picker_height));
            }
        }
    }

    /// Size the floating window and pin its bottom edge above the Dock, centred horizontally.
    pub fn place_picker(ctx: &egui::Context, width: f32, height: f32) {
        Self::set_fixed_size(ctx, width, height);
        if let Some(mon) = ctx.input(|i| i.viewport().monitor_size) {
            let x = ((mon.x - width) / 2.0).max(0.0);
            let y = (mon.y - height - PICKER_BOTTOM_GAP).max(0.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition([x, y].into()));
        }
    }

    /// Toolbar window height for a toolbar that wants `wanted` (its bar plus any open menu).
    fn picker_window_h(&self, wanted: f32) -> f32 {
        Self::window_h(self.fixed_picker(), wanted)
    }

    fn window_h(fixed: bool, wanted: f32) -> f32 {
        #[cfg(any(target_os = "linux", target_os = "windows"))]
        if fixed {
            return PICKER_FIXED_H.max(wanted);
        }
        let _ = fixed;
        wanted
    }

    /// The toolbar window keeps one height (see `input_region`).
    fn fixed_picker(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.input_region.is_some();
        // Windows: resizing the window while the clip region still fits the old size flashes a
        // dark box, so the window keeps one height and only the region changes
        #[cfg(target_os = "windows")]
        return self.window_shape.is_some();
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        false
    }

    /// Clicks reach the toolbar window only on the bar while nothing is open above it; every
    /// other screen takes them everywhere.
    #[cfg(target_os = "linux")]
    fn update_input_region(&mut self, ctx: &egui::Context) {
        let Some(region) = self.input_region.as_mut() else { return };
        let rect = match &self.screen {
            Screen::Picker(p) if self.window_mode == WindowMode::Picker && self.error.is_none() && p.wanted_height <= crate::picker::BAR_WINDOW_H + 0.5 => Some(p.bar_rect),
            _ => None,
        };
        region.set(rect, ctx.pixels_per_point());
    }

    /// Windows: clip the floating window to the pill plus every visible egui area (menus,
    /// panels, dialogs) while the toolbar or HUD is shown; the editor gets the whole window.
    #[cfg(target_os = "windows")]
    fn update_window_shape(&mut self, ctx: &egui::Context) {
        let Some(shape) = self.window_shape.as_mut() else { return };
        let base = match &self.screen {
            Screen::Picker(p) if self.window_mode == WindowMode::Picker => Some((p.bar_rect, crate::picker::PILL_RADIUS)),
            Screen::Recording(r) if self.window_mode == WindowMode::Picker => Some((r.hud_rect, crate::picker::PILL_RADIUS)),
            _ => None,
        };
        let rects = base.map(|(bar, radius)| {
            let mut v = vec![(bar, radius)];
            // menus, popups, tooltips and dialogs are egui areas above the background layer
            ctx.memory(|m| {
                for layer in m.areas().visible_layer_ids() {
                    if layer.order != egui::Order::Background {
                        if let Some(r) = m.area_rect(layer.id) {
                            v.push((r.expand(1.0), 0.0));
                        }
                    }
                }
            });
            v
        });
        shape.set(rects.as_deref(), ctx.pixels_per_point());
    }

    /// Resize a window that is not user-resizable. On X11, winit pins the min/max size hints
    /// to the window's size when it stops being resizable, and the window manager then ignores
    /// any other size; move the hints along with the size.
    pub fn set_fixed_size(ctx: &egui::Context, width: f32, height: f32) {
        #[cfg(target_os = "linux")]
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize([width, height].into()));
            ctx.send_viewport_cmd(egui::ViewportCommand::MaxInnerSize([width, height].into()));
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize([width, height].into()));
    }

    /// Show `dialog` and hand its pick to `open_request`. On Linux the dialog belongs to the
    /// desktop portal (another process) and the call only waits on D-Bus, so it runs on a thread
    /// of its own: waiting here would stop the event loop, freeze the window and have the desktop
    /// offer to force-quit the app. macOS and Windows run the native panel's own modal loop,
    /// which keeps the window alive while it is up.
    fn ask(&mut self, ctx: &egui::Context, dialog: fn() -> Option<PathBuf>, open_request: &mut Option<PathBuf>) {
        if cfg!(target_os = "linux") {
            if self.picking.is_some() {
                return;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let repaint = ctx.clone();
            std::thread::Builder::new()
                .name("file-dialog".into())
                .spawn(move || {
                    let _ = tx.send(dialog());
                    repaint.request_repaint();
                })
                .expect("spawn file dialog");
            self.picking = Some(rx);
        } else if let Some(p) = dialog() {
            *open_request = Some(p);
        }
    }

    /// The answer from a dialog started by `ask`, once it is in (it waits while a recording runs,
    /// like a project opened from the file manager).
    fn poll_dialog(&mut self, open_request: &mut Option<PathBuf>) {
        if matches!(self.screen, Screen::Recording(_)) {
            return;
        }
        let Some(rx) = &self.picking else { return };
        match rx.try_recv() {
            Ok(pick) => {
                self.picking = None;
                if let Some(p) = pick {
                    *open_request = Some(p);
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.picking = None,
        }
    }

    fn tray_tick(&mut self, ctx: &egui::Context, open_request: &mut Option<PathBuf>) {
        // The status item is created on the first frame, after the app has finished launching:
        // creating it inside the launch callback crashed inside ImageIO on some systems.
        if !self.tray_tried {
            self.tray_tried = true;
            if std::env::var_os("SF_NO_TRAY").is_none() {
                self.tray = crate::tray::Tray::new();
            }
        }
        // menu bar icon: events and the recording timer
        if let Some(tray) = self.tray.as_mut() {
            let title = match &self.screen {
                Screen::Recording(r) => match &r.phase {
                    crate::recorder::Phase::Recording(rec) => {
                        let secs = (rec.elapsed_ms() / 1000.0) as u64;
                        Some(format!("● {}:{:02}", secs / 60, secs % 60))
                    }
                    _ => None,
                },
                _ => None,
            };
            tray.set_title(title);
            for a in tray.poll() {
                match a {
                    crate::tray::TrayAction::ShowPicker => {
                        if !matches!(self.screen, Screen::Recording(_)) {
                            self.show_picker(ctx);
                        }
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    }
                    crate::tray::TrayAction::OpenProject => self.ask(ctx, pick_project, open_request),
                    crate::tray::TrayAction::Quit => {
                        self.quitting = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            // tray events arrive outside egui's input loop: keep polling at a low rate
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Switch to the editor window and show "Opening …" while the project loads in the
    /// background; `open_project` finishes once it has.
    /// Add the video or project `dropped` to the end of the open project: saved, extended on a
    /// background thread ([`append_to_project`], new clips after the last one), reopened. When
    /// that fails the project reopens as it was and says why.
    fn begin_append(&mut self, dropped: PathBuf, ctx: &egui::Context) {
        let Screen::Editor(ed) = &mut self.screen else { return };
        if same_path(&dropped, &ed.path) {
            self.error = Some("That is the project open here. Drop another project to add it to the end of this one.".into());
            return;
        }
        ed.save_if_dirty();
        let project = ed.path.clone();
        let source_ms = ed.session.source.duration_ms;
        let (tx, rx) = std::sync::mpsc::channel();
        let (gpu, add, repaint, failed) = (self.gpu.clone(), dropped.clone(), ctx.clone(), self.append_failed.clone());
        let progress = std::sync::Arc::new(sf_project::ImportProgress::default());
        let shared = progress.clone();
        std::thread::Builder::new()
            .name("append-to-project".into())
            .spawn(move || {
                let loaded = match append_to_project(&project, &add, source_ms, &shared) {
                    Ok(p) => Editor::load_session(&p, gpu),
                    Err(e) => {
                        if !shared.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                            *failed.lock().unwrap_or_else(|p| p.into_inner()) = Some(format!("{e:#}"));
                        }
                        // a recording joined before the failure is no clip's, so it goes again
                        drop_unused_appended(&project);
                        Editor::load_session(&project, gpu)
                    }
                };
                let _ = tx.send(loaded);
                repaint.request_repaint();
            })
            .expect("spawn project appender");
        self.appending = true;
        self.screen = Screen::Opening(dropped, rx, progress);
        ctx.request_repaint();
    }

    /// Render and upload `project` for a share link in the background (one job per project:
    /// a newer request replaces a running one).
    fn start_share(&mut self, project: PathBuf, source: crate::share::Source, details: Option<sf_engine::details::Details>, ctx: &egui::Context) {
        for job in self.shares.iter().filter(|j| j.project == project) {
            job.cancel();
        }
        self.shares.retain(|j| j.project != project);
        // the page shows the export's details: its title, description (with the chapters) and
        // tags; without them, the project's name
        let meta = match details {
            Some(d) => crate::share::Meta { title: d.title.clone(), description: d.description.clone(), tags: d.tags.clone() },
            None => crate::share::Meta { title: ed_name(&project), ..Default::default() },
        };
        self.shares.push(crate::share::ShareJob::start(project, meta, source, ctx.clone()));
    }

    /// Follow the share jobs: a finished one copies its link and says so in a notification
    /// (the app may be in the background by then), and in the editor's status line.
    fn poll_shares(&mut self, ctx: &egui::Context) {
        if let Screen::Editor(ed) = &mut self.screen {
            // Cancel in the export dialog
            if std::mem::take(&mut ed.export.share_cancel) {
                for job in self.shares.iter().filter(|j| j.project == ed.path) {
                    job.cancel();
                }
            }
            if let Some(s) = ed.export.share_request.take() {
                let path = ed.path.clone();
                let details = ed.export.share_details.take();
                ed.save();
                self.start_share(path, s, details, ctx);
            }
        }
        let mut finished = Vec::new();
        for job in &mut self.shares {
            if job.poll() {
                finished.push(job.project.clone());
            }
        }
        let editor = match &mut self.screen {
            Screen::Editor(ed) => Some(ed),
            _ => None,
        };
        let editor_path = editor.as_ref().map(|ed| ed.path.clone());
        let mut status: Option<String> = None;
        let mut last_link: Option<Result<crate::share::Shared, String>> = None;
        for job in &self.shares {
            let mine = editor_path.as_ref() == Some(&job.project);
            match &job.result {
                Some(Ok(shared)) if finished.contains(&job.project) => {
                    let url = &shared.url;
                    ctx.copy_text(url.clone());
                    crate::os::notify("Your share link is ready", &format!("“{}” is uploaded. The link is on your clipboard: {url}", job.title));
                    if mine {
                        status = Some(format!("Share link copied: {url}"));
                        last_link = Some(Ok(shared.clone()));
                    }
                }
                Some(Err(e)) if finished.contains(&job.project) && !crate::share::is_cancel(e) => {
                    crate::os::notify("Share link failed", &format!("“{}”: {e}", job.title));
                    if mine {
                        status = Some(format!("Share link failed: {e}"));
                        last_link = Some(Err(e.clone()));
                    }
                }
                _ => {}
            }
        }
        if let Some(ed) = editor {
            ed.export.share_running = self.shares.iter().find(|j| Some(&j.project) == editor_path.as_ref() && j.is_running()).map(|j| (j.fraction(), j.label()));
            if let Some(l) = last_link {
                ed.export.last_link = Some(l);
            }
            if let Some(s) = status {
                ed.set_status(s);
            }
        }
        self.shares.retain(|j| j.is_running());
        if !self.shares.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(500));
        }
    }

    fn begin_open(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.appending = false;
        self.leave_editor();
        let (tx, rx) = std::sync::mpsc::channel();
        let (gpu, load_path, repaint) = (self.gpu.clone(), path.clone(), ctx.clone());
        let progress = std::sync::Arc::new(sf_project::ImportProgress::default());
        let import = progress.clone();
        std::thread::Builder::new()
            .name("open-project".into())
            .spawn(move || {
                // a `.screenstudio` package or a video file becomes a `.screenforge` package first
                let loaded = open_or_import(&load_path, &import).and_then(|p| {
                    drop_unused_appended(&p);
                    Editor::load_session(&p, gpu)
                });
                let _ = tx.send(loaded);
                repaint.request_repaint();
            })
            .expect("spawn project loader");
        self.screen = Screen::Opening(path, rx, progress);
        self.set_window_mode(ctx, WindowMode::Editor);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(String::new()));
        ctx.request_repaint();
    }

    fn open_project(&mut self, path: PathBuf, loaded: anyhow::Result<sf_session::Session>, ctx: &egui::Context) {
        // an imported project opens from its new `.screenforge` package
        let opened = loaded.as_ref().map(|s| s.pkg.path.clone()).unwrap_or_else(|_| path.clone());
        match loaded.map(|session| Editor::with_session(&opened, session, self.gpu.clone())) {
            Ok(mut ed) => {
                ed.fresh_recording = self.fresh_open.take().is_some_and(|f| f == path);
                // a project started from a template is kept only if the user says so on closing
                ed.fresh_template = ed.fresh_recording && (template_of(&path).is_some() || user_template_of(&path).is_some());
                if opened != path {
                    self.prefs.recent.retain(|r| r.exists());
                }
                self.prefs.touch(&opened);
                self.screen = Screen::Editor(Box::new(ed));
                self.set_window_mode(ctx, WindowMode::Editor);
                // the editor paints its own centred title like Screen Studio
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(String::new()));
                let _ = ed_name(&path);
                if let Some(why) = self.append_failed.lock().ok().and_then(|mut f| f.take()) {
                    self.error = Some(format!("Could not add {} to this project:\n{why}", path.display()));
                }
            }
            Err(e) => {
                if matches!(self.screen, Screen::Opening(..)) {
                    self.show_picker(ctx);
                }
                let project_err = |want: fn(&sf_project::Error) -> bool| e.chain().any(|c| c.downcast_ref::<sf_project::Error>().is_some_and(want));
                if project_err(|e| matches!(e, sf_project::Error::Cancelled)) {
                    if let Screen::Picker(p) = &mut self.screen {
                        p.set_status(format!("Import of “{}” cancelled", ed_name(&path)));
                    }
                } else if project_err(|e| matches!(e, sf_project::Error::NotAPackage(_))) {
                    // a folder named like a project with no project inside (an empty leftover):
                    // a short notice over the bar, not an error dialog
                    if let Screen::Picker(p) = &mut self.screen {
                        p.set_status(format!("“{}” has no recording in it", ed_name(&path)));
                    }
                } else {
                    self.error = Some(format!("Could not open {}:\n{e:#}", path.display()));
                }
            }
        }
    }

    /// Save the open project's unsaved changes before the editor is replaced or the app quits.
    fn leave_editor(&mut self) {
        if let Screen::Editor(ed) = &mut self.screen {
            ed.save_if_dirty();
        }
    }

    /// Move a project the editor just released to the Trash. Its ffmpeg readers may take a
    /// moment to exit, so a refusal is retried briefly.
    fn trash_project(&mut self, path: &std::path::Path) -> Result<(), String> {
        let mut last = Ok(());
        for attempt in 0..30 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            last = crate::os::move_to_trash(path);
            if last.is_ok() {
                self.prefs.recent.retain(|r| r != path);
                self.prefs.save();
                break;
            }
        }
        last
    }

    /// The projects (or the templates) in the main window.
    fn show_projects(&mut self, ctx: &egui::Context, templates: bool) {
        self.leave_editor();
        self.screen = Screen::Projects(Box::new(crate::projects::Projects::new(templates)));
        self.set_window_mode(ctx, WindowMode::Editor);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title("Projects".into()));
    }

    fn show_picker(&mut self, ctx: &egui::Context) {
        self.leave_editor();
        let mut picker = Picker::default();
        picker.load_inputs();
        self.screen = Screen::Picker(picker);
        self.picker_height = crate::picker::BAR_WINDOW_H;
        self.set_window_mode(ctx, WindowMode::Picker);
        // coming back from the (smaller) recording HUD keeps the picker mode, so re-place explicitly
        Self::place_picker(ctx, PICKER_SIZE[0], self.picker_window_h(crate::picker::BAR_WINDOW_H));
    }
}

/// Open dialog for Bastet Studio projects, starting in the projects folder; Screen Studio projects
/// are imported when opened.
fn project_dialog() -> rfd::FileDialog {
    let dialog = rfd::FileDialog::new();
    // macOS shows projects as packages the filter can match. Elsewhere a project is a plain
    // folder: a filter there hides every other folder (no way to browse to it), and Explorer
    // opens a folder on double-click, so the pick is resolved with `pick_project` instead.
    let dialog = if cfg!(target_os = "macos") { dialog.add_filter("Bastet Studio or Screen Studio project", &[sf_project::PACKAGE_EXTENSION, sf_project::SCREEN_STUDIO_EXTENSION]) } else { dialog.set_title("Open a Bastet Studio or Screen Studio project") };
    let folder = sf_session::create::default_projects_folder();
    if folder.is_dir() { dialog.set_directory(folder) } else { dialog }
}

/// Ask for a project. macOS lists projects as packages (files: a folder picker greys them out);
/// elsewhere they are folders, and one picked inside a project (after opening it in Explorer or
/// the Linux file chooser) resolves to the project that holds it.
/// An "open" path that stands for a new project from a template (`template:<key>`), as a
/// pasted Loom link stands for its import.
const TEMPLATE_SCHEME: &str = "template:";

/// An "open" path that stands for a new project from a template the user saved
/// (`template-file:<the template's path>`).
const USER_TEMPLATE_SCHEME: &str = "template-file:";

/// The saved template an "open" path stands for.
fn user_template_of(path: &std::path::Path) -> Option<PathBuf> {
    path.to_str().and_then(|s| s.strip_prefix(USER_TEMPLATE_SCHEME)).map(PathBuf::from)
}

/// The template an "open" path stands for.
fn template_of(path: &std::path::Path) -> Option<&'static sf_services::templates::Template> {
    path.to_str().and_then(|s| s.strip_prefix(TEMPLATE_SCHEME)).and_then(sf_services::templates::find)
}

/// Start a project from `template` with the `bs` tool that ships with the app, which reports
/// each part as it is laid out; the project's path.
fn project_from_template(template: &sf_services::templates::Template, progress: &sf_project::ImportProgress) -> anyhow::Result<PathBuf> {
    use std::io::BufRead;
    use std::sync::atomic::Ordering;
    let sf = crate::agents::cli_path().ok_or_else(|| anyhow::anyhow!("The sf tool that makes template projects is not next to the app."))?;
    // something to show at once: the tool takes a moment to start
    progress.total.store(100, Ordering::Relaxed);
    let mut child = std::process::Command::new(sf).args(["template", template.key, "--progress"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()?;
    let mut made = None;
    for line in std::io::BufReader::new(child.stdout.take().expect("piped")).lines().map_while(Result::ok) {
        if progress.cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(sf_project::Error::Cancelled.into());
        }
        let mut words = line.split_whitespace();
        match (words.next(), words.next().and_then(|d| d.parse::<u64>().ok()), words.next().and_then(|t| t.parse::<u64>().ok())) {
            // kept just short of done: the project is still to be read
            (Some("progress"), Some(done), Some(total)) if total > 0 => progress.done.store((done * 100 / total).min(99), Ordering::Relaxed),
            _ => made = Some(PathBuf::from(line.trim())),
        }
    }
    let out = child.wait_with_output()?;
    progress.done.store(100, Ordering::Relaxed);
    match made.filter(|p| out.status.success() && p.is_dir()) {
        Some(p) => Ok(p),
        None => Err(anyhow::anyhow!("The template could not be made into a project. {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or_default())),
    }
}

fn pick_project() -> Option<PathBuf> {
    let picked = if cfg!(target_os = "macos") { project_dialog().pick_file() } else { project_dialog().pick_folder() };
    picked.map(project_root)
}

/// Ask for a video to start a new project from.
fn pick_video() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("Video", &sf_recording::import::VIDEO_EXTENSIONS).pick_file()
}

/// `path` or its nearest ancestor that is a Bastet Studio or Screen Studio project; `path` itself
/// when none is, so opening it reports what is wrong.
fn project_root(path: PathBuf) -> PathBuf {
    let is_project = |p: &std::path::Path| p.extension().is_some_and(|e| e == sf_project::PACKAGE_EXTENSION || e == sf_project::SCREEN_STUDIO_EXTENSION);
    path.ancestors().find(|p| is_project(p)).map(|p| p.to_path_buf()).unwrap_or(path)
}

/// Placeholder while a project loads: its name and a spinner, centred on the editor background.
/// While a Screen Studio project is copied in, an import dialog with progress and Cancel instead.
/// Add the video or project `dropped` to the end of the project at `project` (its recording is
/// `source_ms` long); returns the project to reopen. A video becomes one new clip. A project
/// comes with its clips, zooms, cursor, captions, titles and voice-overs, styled like this one
/// (`sf_recording::merge`, `sf_project::merge`); the dropped project is only read.
fn append_to_project(project: &std::path::Path, dropped: &std::path::Path, source_ms: f64, progress: &sf_project::ImportProgress) -> anyhow::Result<PathBuf> {
    use std::sync::atomic::Ordering;
    if !sf_recording::import::is_video(dropped) {
        let other_ms = sf_project::ProjectPackage::open(dropped)?.recording.map_or(0.0, |r| r.duration_ms());
        progress.total.store((source_ms + other_ms).max(1.0) as u64, Ordering::Relaxed);
        sf_recording::merge::join_projects(project, dropped, |ms| progress.done.store(ms as u64, Ordering::Relaxed), &progress.cancel)?;
        return Ok(project.to_path_buf());
    }
    let video = dropped;
    let added = sf_recording::import::probe(video)?;
    progress.total.store((source_ms + added.duration_ms).max(1.0) as u64, Ordering::Relaxed);
    let mut pkg = sf_project::ProjectPackage::open(project)?;
    let (start, len) = sf_recording::import::append_video(&pkg.recording_dir(), video, |ms| progress.done.store(ms as u64, Ordering::Relaxed), &progress.cancel)?;
    pkg.project.scenes[0].slices.push(sf_project::v4::Slice::new(start, start + len));
    pkg.save()?;
    Ok(project.to_path_buf())
}

/// Take videos appended to the project's recording out of it once no clip uses them (they
/// were deleted). Done as the project opens rather than on delete, so the delete can still be
/// undone while the project is open; a failure only leaves the recording as it was.
fn drop_unused_appended(project: &std::path::Path) {
    let Ok(pkg) = sf_project::ProjectPackage::open(project) else { return };
    if let Some(keep_ms) = pkg.unused_appended_tail() {
        match sf_recording::import::trim_recording(&pkg.recording_dir(), keep_ms) {
            Ok(()) => tracing::info!("took unused appended video out of {} (kept {keep_ms:.0} ms)", project.display()),
            Err(e) => tracing::warn!("could not take unused appended video out of {}: {e}", project.display()),
        }
    }
}

/// The package to open for `path`: a project as it is, a Screen Studio project copied in, or a
/// video file (`.mov`, `.mp4`, `.m4v`) made into a new project (progress in ms of video).
fn open_or_import(path: &std::path::Path, progress: &sf_project::ImportProgress) -> anyhow::Result<PathBuf> {
    use std::sync::atomic::Ordering;
    if let Some(link) = loom_link(path) {
        return import_loom(&link, progress);
    }
    if let Some(template) = template_of(path) {
        return project_from_template(template, progress);
    }
    if let Some(template) = user_template_of(path) {
        return sf_services::templates::project_from_user_template(&template, &sf_session::create::default_projects_folder()).map_err(|e| anyhow::anyhow!(e));
    }
    if !sf_recording::import::is_video(path) {
        return sf_session::create::package_to_open(path, progress);
    }
    let probe = sf_recording::import::probe(path)?;
    progress.total.store(probe.duration_ms.max(1.0) as u64, Ordering::Relaxed);
    import_video_file(path, &probe, progress, |ms| ms as u64)
}

/// The Loom share link an "open" path stands for (`begin_open` takes a pasted link as a path).
pub(crate) fn loom_link(path: &std::path::Path) -> Option<String> {
    let s = path.to_string_lossy();
    sf_recording::loom::is_link(&s).then(|| s.trim().to_string())
}

/// Parts of a Loom import's progress (`ImportProgress` counts to [`LOOM_STEPS`]): the download
/// is the first half, turning the video into a project the second.
const LOOM_STEPS: u64 = 1000;

/// A Loom share link downloaded, then imported like a video file; the project takes the
/// video's title in Loom.
fn import_loom(link: &str, progress: &sf_project::ImportProgress) -> anyhow::Result<PathBuf> {
    use std::sync::atomic::Ordering;
    progress.total.store(LOOM_STEPS, Ordering::Relaxed);
    let half = LOOM_STEPS / 2;
    let tmp = crate::recorder::recordings_folder().join(format!("Loom download {}", chrono::Local::now().format("%Y-%m-%d %H.%M.%S")));
    let cancelled = || progress.cancel.load(Ordering::Relaxed);
    let result = (|| {
        let file = sf_recording::loom::download(link, &tmp, |f| progress.done.store((f * half as f64) as u64, Ordering::Relaxed), &progress.cancel)?;
        progress.done.store(half, Ordering::Relaxed);
        let probe = sf_recording::import::probe(&file)?;
        let total = probe.duration_ms.max(1.0);
        import_video_file(&file, &probe, progress, |ms| half + (ms / total * half as f64) as u64)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    match result {
        Err(_) if cancelled() => Err(sf_project::Error::Cancelled.into()),
        r => r,
    }
}

/// `path` (a video ffprobe read as `probe`) as a new project named after the file. `step`
/// turns ms of video converted into the progress count.
fn import_video_file(path: &std::path::Path, probe: &sf_recording::import::Probe, progress: &sf_project::ImportProgress, step: impl Fn(f64) -> u64) -> anyhow::Result<PathBuf> {
    use std::sync::atomic::Ordering;
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Video".into());
    let dir = crate::recorder::recordings_folder().join(format!("Import {} {}", name, chrono::Local::now().format("%Y-%m-%d %H.%M.%S")));
    sf_recording::import::import_video(path, &dir, |ms| progress.done.store(step(ms), Ordering::Relaxed), &progress.cancel)?;
    // a tall, phone-shaped video starts in a phone frame, like a Device recording
    let tall = probe.height as f64 >= probe.width as f64 * 1.6;
    let opts = sf_session::create::CreateOptions { name, projects_folder: sf_session::create::default_projects_folder(), default_config: None, create_automatic_zooms: false, markers_ms: vec![], device_mockup: tall };
    let pkg = sf_session::create::create_project_from_recording(&dir, opts)?;
    sf_session::preview::write_quicklook_preview_async(&pkg.path);
    Ok(pkg.path)
}

fn opening_ui(ui: &mut egui::Ui, path: &std::path::Path, progress: &sf_project::ImportProgress, appending: bool) {
    use std::sync::atomic::Ordering;
    let pal = crate::theme::p();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, pal.bg);
    let c = rect.center();
    let (done, total) = (progress.done.load(Ordering::Relaxed), progress.total.load(Ordering::Relaxed));
    if total > 0 && done < total {
        import_dialog(ui, path, progress, done, total, appending);
        return;
    }
    egui::Spinner::new().size(22.0).color(pal.text_dim).paint_at(ui, egui::Rect::from_center_size(egui::pos2(c.x, c.y - 22.0), egui::vec2(22.0, 22.0)));
    ui.painter().text(egui::pos2(c.x, c.y + 10.0), egui::Align2::CENTER_CENTER, format!("Opening {}", ed_name(path)), egui::FontId::proportional(14.0), pal.text_dim);
}

/// Modal shown while a Screen Studio project is copied in, framed like the export progress.
fn import_dialog(ui: &mut egui::Ui, path: &std::path::Path, progress: &sf_project::ImportProgress, done: u64, total: u64, appending: bool) {
    use crate::widgets::{self, Icon};
    use egui::{vec2, CornerRadius, RichText};
    use std::sync::atomic::Ordering;
    let pal = crate::theme::p();
    let ctx = ui.ctx().clone();
    let cancelling = progress.cancel.load(Ordering::Relaxed);
    let frac = (done as f64 / total as f64).clamp(0.0, 1.0);
    // remember when the copy started for the time estimate
    let started_id = egui::Id::new(("import_started", path));
    let started = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(started_id, std::time::Instant::now));
    let gb = |b: u64| b as f64 / 1e9;
    // a video (or a project being added) reports ms of video converted, an import bytes copied
    let loom = loom_link(path).is_some();
    let template = template_of(path);
    let video = appending || loom || sf_recording::import::is_video(path);
    let adding_video = appending && sf_recording::import::is_video(path);
    let clock = |ms: u64| short_duration(ms as f64 / 1000.0);

    let frame = egui::Frame::NONE.fill(pal.bg).stroke(egui::Stroke::new(1.0, pal.border)).corner_radius(crate::theme::RADIUS).inner_margin(egui::Margin::symmetric(22, 20)).shadow(ctx.global_style().visuals.window_shadow);
    egui::Modal::new(egui::Id::new("import_progress")).frame(frame).show(&ctx, |ui| {
        ui.set_width(crate::export::DIALOG_W - 40.0);
        ui.spacing_mut().item_spacing = vec2(10.0, 0.0);

        // header: icon tile, title and file name, percentage
        ui.horizontal(|ui| {
            let (tile, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
            ui.painter().rect_filled(tile, CornerRadius::same(crate::theme::RADIUS_SM), pal.card_2);
            widgets::paint_icon(ui.painter(), egui::Rect::from_center_size(tile.center(), vec2(18.0, 18.0)), Icon::Folder, pal.accent);
            ui.vertical(|ui| {
                ui.add_space(2.0);
                ui.label(RichText::new(if template.is_some() { "Making the video from the template" } else if loom { "Importing from Loom" } else if adding_video { "Adding video to project" } else if appending { "Adding project to the end" } else if video { "Importing video" } else { "Importing project" }).size(15.0).strong().color(pal.text));
                ui.add_space(3.0);
                let name = if let Some(t) = template { t.label.to_string() } else if loom { path.to_string_lossy().into_owned() } else { path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() };
                ui.add(egui::Label::new(RichText::new(name).size(12.5).color(pal.text_dim)).truncate());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{:.0}%", frac * 100.0)).size(15.0).strong().color(pal.text));
            });
        });
        ui.add_space(18.0);

        // progress bar, painted like the export dialog's
        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), egui::Sense::hover());
        ui.painter().rect_filled(bar, CornerRadius::same(2), pal.card_3);
        let fill = egui::Rect::from_min_size(bar.min, vec2(bar.width() * frac as f32, bar.height()));
        ui.painter().rect_filled(fill, CornerRadius::same(2), if cancelling { pal.text_faint } else { pal.accent });
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            let amount = if template.is_some() { (if done < 25 { "Drawing the background…" } else if done < 90 { "Laying out the titles and cards…" } else { "Saving the project…" }).to_string() } else if loom { (if done < LOOM_STEPS / 2 { "Downloading the video…" } else { "Making the project…" }).to_string() } else if video { format!("{} of {}", clock(done), clock(total)) } else { format!("{:.2} of {:.2} GB", gb(done), gb(total)) };
            ui.label(RichText::new(amount).size(12.5).color(pal.text_dim));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let el = started.elapsed().as_secs_f64();
                let eta = if cancelling { "Cancelling…".to_string() } else if frac > 0.02 && el > 1.0 { format!("About {}", short_duration(el / frac - el)) } else { "Estimating…".to_string() };
                ui.label(RichText::new(eta).size(12.5).color(pal.text_dim));
            });
        });
        ui.add_space(16.0);
        ui.separator();
        ui.add_space(14.0);

        // footer: what happens to the files, Cancel
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width() - 100.0);
                widgets::hint(ui, if template.is_some() { "A new project with stand-in titles and cards: change any of them in the editor. It is saved to ScreenForge Projects." } else if loom { "Your Loom video stays as it is. The new project is saved to ScreenForge Projects." } else if adding_video { "The video goes after the last clip on the timeline. Your video file stays as it is." } else if appending { "Its clips go after the last one on the timeline, in this project's background and style. The project you dropped stays as it is." } else if video { "Your video stays as it is. The new project is saved to ScreenForge Projects." } else { "Your original project stays as it is. The copy is saved to ScreenForge Projects." });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let cancel = ui.add_enabled_ui(!cancelling, |ui| widgets::secondary_button(ui, "Cancel").on_hover_text("Esc")).inner;
                if cancel.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    progress.cancel.store(true, Ordering::Relaxed);
                }
            });
        });
    });
    // the copy runs on the loader thread: keep the bar moving
    ctx.request_repaint_after(std::time::Duration::from_millis(100));
}

/// "12s left", "3 min left".
/// What the empty project window asks for.
enum BlankAction {
    Choose,
    Home,
    /// A Loom share link to import.
    Loom(String),
}

/// The new, empty project: a drop zone for a screencast or video, or a file to choose.
fn blank_ui(ui: &mut egui::Ui) -> Option<BlankAction> {
    use crate::widgets;
    use egui::{pos2, vec2, Align, Align2, FontId, Layout, Rect, UiBuilder};
    let pal = crate::theme::p();
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, pal.bg);
    let zone = Rect::from_center_size(rect.center(), vec2((rect.width() - 120.0).min(640.0), (rect.height() - 120.0).min(440.0)));
    // a dashed outline, like a drop target
    let dash = |a: egui::Pos2, b: egui::Pos2| ui.painter().extend(egui::Shape::dashed_line(&[a, b], egui::Stroke::new(1.5, pal.border), 8.0, 6.0));
    dash(zone.left_top(), zone.right_top());
    dash(zone.right_top(), zone.right_bottom());
    dash(zone.right_bottom(), zone.left_bottom());
    dash(zone.left_bottom(), zone.left_top());

    // one column, everything lined up on its edges: the drop target, its two buttons, then
    // "or import from Loom" with the link field and Import under it
    let w = 400.0_f32.min(zone.width() - 48.0);
    let h = widgets::BUTTON_H.max(36.0);
    let total = 34.0 + 18.0 + 22.0 + 10.0 + 16.0 + 24.0 + h + 30.0 + 14.0 + 16.0 + h + 10.0 + 16.0;
    let (cx, mut y) = (zone.center().x, zone.center().y - total / 2.0);
    let left = cx - w / 2.0;
    let painter = ui.painter().clone();
    widgets::paint_icon(&painter, Rect::from_center_size(pos2(cx, y + 17.0), vec2(34.0, 34.0)), widgets::Icon::Plus, pal.text_dim);
    y += 34.0 + 18.0;
    painter.text(pos2(cx, y + 11.0), Align2::CENTER_CENTER, "Drop a screencast or video here", FontId::proportional(18.0), pal.text);
    y += 22.0 + 10.0;
    painter.text(pos2(cx, y + 8.0), Align2::CENTER_CENTER, "A .mov, .mp4 or .m4v becomes a new project you can edit", FontId::proportional(13.0), pal.text_dim);
    y += 16.0 + 24.0;

    let mut action = None;
    // a box of `width` at `x` on this row, its button stretched to fill it
    let cell = |ui: &mut egui::Ui, x: f32, y: f32, width: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
        ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(pos2(x, y), vec2(width, h))).layout(Layout::top_down_justified(Align::Center)), |ui| {
            ui.spacing_mut().interact_size.y = h;
            add(ui)
        });
    };
    let half = (w - 8.0) / 2.0;
    cell(ui, left, y, half, &mut |ui| {
        if widgets::accent_button(ui, "Choose a video…").clicked() {
            action = Some(BlankAction::Choose);
        }
    });
    cell(ui, left + half + 8.0, y, half, &mut |ui| {
        if widgets::secondary_button(ui, "Back to projects").clicked() {
            action = Some(BlankAction::Home);
        }
    });
    y += h + 30.0;

    // ── or import from Loom ──
    let label = painter.layout_no_wrap("or import from Loom".into(), FontId::proportional(12.5), pal.text_dim);
    let mid = y + 7.0;
    let gap = label.size().x / 2.0 + 10.0;
    painter.hline(left..=cx - gap, mid, egui::Stroke::new(1.0, pal.border));
    painter.hline(cx + gap..=left + w, mid, egui::Stroke::new(1.0, pal.border));
    painter.galley(pos2(cx - label.size().x / 2.0, mid - label.size().y / 2.0), label, pal.text_dim);
    y += 14.0 + 16.0;

    // the link (kept in the UI's memory while the window is open) and Import, one row
    let id = egui::Id::new("blank_loom_link");
    let mut link: String = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let ok = sf_recording::loom::is_link(&link);
    let import_w = 96.0;
    let mut submit = false;
    let field_w = w - import_w - 8.0;
    ui.scope_builder(UiBuilder::new().max_rect(Rect::from_min_size(pos2(left, y), vec2(field_w, h))).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.set_width(field_w);
        let field = widgets::text_field(ui, &mut link, "loom.com/share/…");
        submit |= widgets::submitted(ui, &field);
    });
    cell(ui, left + field_w + 8.0, y, import_w, &mut |ui| {
        if ui.add_enabled_ui(ok, |ui| widgets::secondary_button(ui, "Import")).inner.on_hover_text("Download the Loom video and make a project of it").clicked() {
            submit = true;
        }
    });
    y += h + 10.0;
    let typed = !link.trim().is_empty();
    let ok = sf_recording::loom::is_link(&link);
    let (note, color) = if typed && !ok { ("That is not a Loom video link. Copy it from Share in Loom.", pal.danger) } else { ("Public Loom videos only. Their camera bubble stays in the picture.", pal.text_faint) };
    let galley = painter.layout(note.to_string(), FontId::proportional(12.0), color, w);
    painter.galley(pos2(cx - galley.size().x / 2.0, y), galley, color);
    if submit && ok {
        action = Some(BlankAction::Loom(link.trim().to_string()));
        link.clear();
    }
    ui.data_mut(|d| d.insert_temp(id, link));
    action
}

/// A project that can be added to the end of the open one (ours, not Screen Studio's, which
/// is copied in first when opened).
fn can_join(p: &std::path::Path) -> bool {
    p.extension().is_some_and(|e| e == sf_project::PACKAGE_EXTENSION) && sf_project::ProjectPackage::is_package(p)
}

fn same_path(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// While files are dragged over the window: what dropping them does.
/// What a dropped file can be: a project (ours or Screen Studio's) or a video to import.
fn can_open(p: &std::path::Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    sf_recording::import::is_video(p) || ext == sf_project::PACKAGE_EXTENSION || ext == sf_project::SCREEN_STUDIO_EXTENSION
}

/// An image the agent can be shown.
fn is_image(p: &std::path::Path) -> bool {
    sf_project::tracks::MediaItem::kind_of(p) == Some(sf_project::tracks::MediaKind::Image)
}

fn drop_hint(ctx: &egui::Context, editing: bool, voice_form: bool, agent: bool) {
    let hovered: Vec<PathBuf> = ctx.input(|i| i.raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect());
    if hovered.is_empty() {
        return;
    }
    let pal = crate::theme::p();
    let video = hovered.iter().any(|p| sf_recording::import::is_video(p));
    let project = hovered.iter().any(|p| can_join(p));
    // audio is taken while the My voice form is open: recordings of the user's voice
    let voice = voice_form && hovered.iter().any(|p| crate::my_voice::is_audio(p));
    // images go with the agent's message while its page is open
    let image = agent && hovered.iter().any(|p| is_image(p));
    let refused = !voice && !image && !hovered.iter().any(|p| can_open(p));
    let text = match (video, editing) {
        _ if voice => "Drop to use the recording for My voice",
        (false, _) if image => "Drop to attach the image to your message to the agent",
        _ if refused => "Only projects and videos (MP4, MOV, M4V) can be opened here",
        (true, true) => "Drop to add the video to the end of this project",
        (true, false) => "Drop the video to make a project",
        (false, true) if project => "Drop to add the project to the end of this one",
        (false, _) => "Drop to open the project",
    };
    let rect = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("drop_hint")));
    painter.rect_filled(rect, 0.0, pal.bg.gamma_multiply(0.82));
    painter.rect_stroke(rect.shrink(10.0), egui::CornerRadius::same(crate::theme::RADIUS), egui::Stroke::new(2.0, pal.accent), egui::StrokeKind::Inside);
    // the longer refusal is a size smaller; every line wraps inside the frame, centred
    let size = if refused { 14.0 } else { 16.0 };
    let mut job = egui::text::LayoutJob::simple(text.to_string(), egui::FontId::proportional(size), pal.text, (rect.width() - 64.0).max(80.0));
    job.halign = egui::Align::Center;
    let galley = painter.layout_job(job);
    painter.galley(rect.center() - galley.rect.center().to_vec2(), galley, pal.text);
}

fn short_duration(secs: f64) -> String {
    if secs < 60.0 {
        format!("{:.0}s left", secs.max(1.0))
    } else {
        format!("{:.0} min left", (secs / 60.0).ceil())
    }
}

fn ed_name(p: &std::path::Path) -> String {
    if let Some(t) = template_of(p) {
        return t.label.to_string();
    }
    if let Some(t) = user_template_of(p) {
        return t.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    }
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

impl App {
    /// An error, or the steps to allow a macOS permission, over whatever is on screen.
    fn error_modal(&mut self, ctx: &egui::Context, err: &str) {
        use crate::widgets::{self, Icon};
        use egui::{vec2, CornerRadius, RichText};
        let pal = crate::theme::p();
        let help = crate::recorder::permission_help(err);
        let frame = egui::Frame::NONE.fill(pal.bg).stroke(egui::Stroke::new(1.0, pal.border)).corner_radius(crate::theme::RADIUS).inner_margin(egui::Margin::symmetric(22, 20)).shadow(ctx.global_style().visuals.window_shadow);
        // over the floating toolbar the window is see-through: no dimmed backdrop there
        let backdrop = if matches!(self.screen, Screen::Picker(_)) { egui::Color32::TRANSPARENT } else { pal.overlay };
        let mut close = false;
        let resp = egui::Modal::new(egui::Id::new("error_modal")).frame(frame).backdrop_color(backdrop).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
            let (icon, title) = match &help {
                Some(h) => (h.icon, h.title),
                None => (Icon::Close, "Something went wrong"),
            };
            ui.horizontal(|ui| {
                let (tile, _) = ui.allocate_exact_size(vec2(40.0, 40.0), egui::Sense::hover());
                ui.painter().rect_filled(tile, CornerRadius::same(crate::theme::RADIUS_SM), pal.card_2);
                widgets::paint_icon(ui.painter(), egui::Rect::from_center_size(tile.center(), vec2(18.0, 18.0)), icon, if help.is_some() { pal.accent } else { pal.danger });
                ui.vertical(|ui| {
                    ui.add_space(10.0);
                    ui.label(RichText::new(title).size(16.0).strong().color(pal.text));
                });
            });
            ui.add_space(14.0);
            match &help {
                Some(h) => {
                    ui.add(egui::Label::new(RichText::new(h.why).size(13.0).color(pal.text_dim)).wrap());
                    ui.add_space(14.0);
                    let steps = [format!("Open System Settings → Privacy & Security → {}.", h.pane), "Turn on Bastet Studio.".to_string(), h.then.to_string()];
                    for (i, step) in steps.iter().enumerate() {
                        ui.horizontal_top(|ui| {
                            let (dot, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 10.0, pal.card_2);
                            ui.painter().text(dot.center(), egui::Align2::CENTER_CENTER, (i + 1).to_string(), egui::FontId::proportional(11.5), pal.text);
                            ui.vertical(|ui| {
                                ui.add_space(2.0);
                                ui.add(egui::Label::new(RichText::new(step).size(13.0).color(pal.text)).wrap());
                            });
                        });
                        ui.add_space(8.0);
                    }
                    // a development build run from a terminal: macOS asks about the terminal
                    if cfg!(debug_assertions) {
                        ui.add(egui::Label::new(RichText::new("Development build: when run with cargo run, allow the terminal app instead.").size(11.5).color(pal.text_faint)).wrap());
                        ui.add_space(8.0);
                    }
                    ui.add_space(6.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::accent_button(ui, "Open System Settings").clicked() {
                            let _ = sf_recording::permissions::open_settings(h.permission);
                            close = true;
                        }
                        if widgets::secondary_button(ui, "Not now").clicked() {
                            close = true;
                        }
                    });
                }
                None => {
                    ui.add(egui::Label::new(RichText::new(err).size(13.0).color(pal.text_dim)).wrap());
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::accent_button(ui, "OK").clicked() {
                            close = true;
                        }
                    });
                }
            }
        });
        // Escape or a click outside
        if close || resp.should_close() {
            self.error = None;
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) {
        self.leave_editor();
    }

    /// The toolbar window grows and shrinks upwards from its bottom edge for menus,
    /// which moves the bar in window coordinates. macOS sends no pointer event for a
    /// resize, so egui would keep the old position: hover flips, the window resizes back and a
    /// click in between is lost. Shift the pointer by the height change instead.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        let size = raw.screen_rect.map(|r| r.size());
        let moved = raw.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_) | egui::Event::PointerGone));
        if let (WindowMode::Picker, false, Some(new), Some(old), Some(pos)) = (self.window_mode, moved, size, self.last_size, self.last_pointer) {
            if new.x == old.x && new.y != old.y {
                raw.events.insert(0, egui::Event::PointerMoved(pos + egui::vec2(0.0, new.y - old.y)));
            }
        }
        for e in &raw.events {
            match e {
                egui::Event::PointerMoved(p) => self.last_pointer = Some(*p),
                egui::Event::PointerGone => self.last_pointer = None,
                _ => {}
            }
        }
        if size.is_some() {
            self.last_size = size;
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        match self.window_mode {
            WindowMode::Picker => [0.0, 0.0, 0.0, 0.0],
            WindowMode::Editor => {
                let c = crate::theme::p().bg;
                [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, 1.0]
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let rs = frame.wgpu_render_state().expect("wgpu").clone();

        let mut open_request: Option<PathBuf> = self.pending_open.take();
        // projects opened from Finder wait while a recording is in progress
        if open_request.is_none() && !matches!(self.screen, Screen::Recording(_)) {
            open_request = crate::open_docs::take();
        }
        self.poll_dialog(&mut open_request);
        self.poll_shares(ctx);
        crate::theme::sync(ctx);
        // one thing at a time at launch: the splash, then Welcome (when permissions are missing),
        // then the toolbar and the menu bar icon
        let splashing = matches!(&self.screen, Screen::Splash(s) if !s.over);
        if let Some(setup) = self.perm_setup.as_mut().filter(|_| !splashing) {
            if setup.show(ctx) {
                self.perm_setup = None;
                if let Screen::Picker(p) = &mut self.screen {
                    p.load_inputs();
                }
            }
        }
        if self.titlebar_fix > 0 && self.window_mode == WindowMode::Editor {
            self.titlebar_fix -= 1;
            if self.titlebar_fix == 0 {
                crate::vibrancy::transparent_titlebar();
            }
            ctx.request_repaint();
        }
        if !splashing {
            self.tray_tick(ctx, &mut open_request);
            #[cfg(target_os = "macos")]
            crate::about::show(&mut self.about, ctx);
        }
        let editing = matches!(self.screen, Screen::Editor(_));
        let mut append_request: Option<PathBuf> = None;
        let voice_form = matches!(&self.screen, Screen::Editor(ed) if ed.my_voice.open);
        let mut voice_files: Vec<PathBuf> = vec![];
        let agent_open = matches!(&self.screen, Screen::Editor(ed) if ed.sidebar_open && ed.section == crate::sidebar::Section::Agent);
        let mut images: Vec<PathBuf> = vec![];
        ctx.input(|i| {
            for f in &i.raw.dropped_files {
                let p = f.path().to_path_buf();
                if voice_form && crate::my_voice::is_audio(&p) {
                    voice_files.push(p);
                    continue;
                }
                if agent_open && is_image(&p) {
                    images.push(p);
                    continue;
                }
                // anything else (a document, an image with another page open) is not taken
                if !can_open(&p) {
                    continue;
                }
                // a video or project dropped on an open project goes at the end of its timeline
                if editing && (sf_recording::import::is_video(&p) || can_join(&p)) {
                    append_request = Some(p);
                } else {
                    open_request = Some(p);
                }
            }
        });
        drop_hint(ctx, editing, voice_form, agent_open);
        if let (false, Screen::Editor(ed)) = (images.is_empty(), &mut self.screen) {
            ed.agent.add_files(&images);
            ed.agent.focus_input = true;
        }
        if let (false, Screen::Editor(ed)) = (voice_files.is_empty(), &mut self.screen) {
            ed.my_voice.add_files(&voice_files);
        }
        if let Some(v) = append_request {
            self.begin_append(v, ctx);
        }

        if !self.placed_once && matches!(self.screen, Screen::Picker(_)) {
            self.placed_once = true;
            Self::place_picker(ctx, PICKER_SIZE[0], self.picker_window_h(self.picker_height));
        }
        let fixed_picker = self.fixed_picker();
        let mut go_home = false;
        let mut to_projects = false;
        let mut action: Option<PickerAction> = None;
        let mut outcome: Option<RecordingOutcome> = None;
        let mut loaded: Option<(PathBuf, anyhow::Result<sf_session::Session>)> = None;
        let mut started = false;
        let welcoming = self.perm_setup.is_some();
        match &mut self.screen {
            // over: nothing is drawn any more, so the window can change into the toolbar unseen
            Screen::Splash(s) if s.over => {
                started = !welcoming;
                if welcoming && !s.parked {
                    // out of the way (it stays on top) until Welcome is closed
                    s.parked = true;
                    Self::place_picker(ctx, 1.0, 1.0);
                }
            }
            Screen::Splash(s) => {
                if s.ui(ui) {
                    s.over = true;
                    ctx.request_repaint();
                }
            }
            Screen::Picker(p) => {
                // allow dragging the frameless window by its background
                let resp = ui.interact(ui.max_rect(), ui.id().with("drag"), egui::Sense::drag());
                if resp.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                action = p.ui(ui, &self.prefs);
                if (p.wanted_height - self.picker_height).abs() > 0.5 {
                    let old = Self::window_h(fixed_picker, self.picker_height);
                    self.picker_height = p.wanted_height;
                    let new = Self::window_h(fixed_picker, p.wanted_height);
                    if (new - old).abs() > 0.5 {
                        Self::place_picker(ctx, PICKER_SIZE[0], new);
                    }
                }
            }
            Screen::Recording(r) => {
                let resp = ui.interact(ui.max_rect(), ui.id().with("drag"), egui::Sense::drag());
                if resp.drag_started() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                outcome = Some(r.ui(ui, ctx));
            }
            Screen::Editor(ed) => {
                if ed.ui(ui, &rs) {
                    if ed.fresh_recording {
                        self.confirm_close = Some(false);
                        self.close_to_projects = true;
                    } else {
                        to_projects = true;
                    }
                }
                if let Some(p) = ed.renamed_to.take() {
                    self.prefs.recent.retain(|r| r.exists());
                    self.prefs.touch(&p);
                }
            }
            Screen::Projects(p) => action = p.ui(ui, &self.prefs),
            Screen::Blank => match blank_ui(ui) {
                Some(BlankAction::Choose) => self.ask(ctx, pick_video, &mut open_request),
                Some(BlankAction::Home) => to_projects = true,
                Some(BlankAction::Loom(link)) => open_request = Some(PathBuf::from(link)),
                None => {}
            },
            Screen::Opening(path, rx, progress) => {
                opening_ui(ui, path, progress, self.appending);
                match rx.try_recv() {
                    Ok(r) => loaded = Some((path.clone(), r)),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => loaded = Some((path.clone(), Err(anyhow::anyhow!("the project loader stopped unexpectedly")))),
                }
            }
        }
        if started {
            self.show_picker(ctx);
        }
        // "Restart to update": the update helper waits for this process to exit
        if crate::update::take_quit() {
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Closing the main window (editor, projects, new project) goes back to the recording toolbar;
        // the app quits only from the toolbar or the menu bar icon.
        if !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            if let Screen::Editor(ed) = &self.screen {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if ed.export.is_busy() {
                    // keep the editor while an export runs
                } else if ed.fresh_recording {
                    self.confirm_close = Some(false);
                    self.close_to_projects = false;
                } else {
                    go_home = true;
                }
            } else if matches!(self.screen, Screen::Projects(_) | Screen::Blank) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                go_home = true;
            }
        }
        match outcome {
            Some(RecordingOutcome::Finished(p)) => {
                self.fresh_open = Some(p.clone());
                open_request = Some(p);
            }
            Some(RecordingOutcome::Cancelled(err)) => {
                self.show_picker(ctx);
                if let Some(e) = err {
                    self.error = Some(e);
                }
            }
            _ => {}
        }
        if let (Some(quit), Screen::Editor(ed)) = (self.confirm_close, &mut self.screen) {
            let mut choice: Option<bool> = None; // Some(true) = keep, Some(false) = delete
            let mut cancel = false;
            let (question, what) = if ed.fresh_template { ("Keep this project?", "was just made from a template") } else { ("Keep this recording?", "was just recorded") };
            egui::Window::new(question).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                ui.set_max_width(380.0);
                ui.label(egui::RichText::new(format!("“{}” {what}. Keep it in your projects, or move it to the Trash?", ed.session.pkg.project.name)).color(crate::theme::p().text));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if crate::widgets::accent_button(ui, "Keep").clicked() { choice = Some(true); }
                    if crate::widgets::secondary_button(ui, "Move to Trash").clicked() { choice = Some(false); }
                    if crate::widgets::secondary_button(ui, "Cancel").clicked() { cancel = true; }
                });
            });
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { cancel = true; }
            if cancel {
                self.confirm_close = None;
            } else if let Some(keep) = choice {
                self.confirm_close = None;
                if keep {
                    ed.save();
                } else {
                    // the editor holds the project's files open (Windows refuses to move the folder then)
                    let path = ed.path.clone();
                    self.leave_editor();
                    self.screen = Screen::Picker(Picker::default());
                    if let Err(e) = self.trash_project(&path) {
                        self.error = Some(format!("Could not move the recording to the Trash: {e}"));
                    }
                }
                if let Screen::Editor(ed) = &mut self.screen { ed.fresh_recording = false; }
                if quit {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else if self.close_to_projects {
                    to_projects = true;
                } else {
                    go_home = true;
                }
            }
        }
        // editor Trash button: confirm, move the package to the Trash, back to the toolbar
        let mut removed: Option<String> = None;
        let mut trash_request: Option<(PathBuf, String)> = None;
        if let Screen::Editor(ed) = &mut self.screen {
            if ed.remove_requested {
                let name = ed.session.pkg.project.name.clone();
                let (mut confirm, mut cancel) = (false, false);
                egui::Window::new("Move to Trash?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.set_max_width(380.0);
                    ui.label(egui::RichText::new(format!("“{name}” and its recording will be moved to the Trash. You can put it back from the Trash in Finder.")).color(crate::theme::p().text));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if crate::widgets::accent_button(ui, "Move to Trash").clicked() { confirm = true; }
                        if crate::widgets::secondary_button(ui, "Cancel").clicked() { cancel = true; }
                    });
                });
                if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { cancel = true; }
                if cancel {
                    ed.remove_requested = false;
                } else if confirm {
                    ed.remove_requested = false;
                    trash_request = Some((ed.path.clone(), name));
                    go_home = true;
                }
            }
        }
        if go_home {
            self.show_picker(ctx);
            if let Some((path, name)) = trash_request.take() {
                match self.trash_project(&path) {
                    Ok(()) => removed = Some(name),
                    Err(e) => self.error = Some(format!("Could not move “{name}” to the Trash: {e}")),
                }
            }
            if let (Some(name), Screen::Picker(p)) = (removed, &mut self.screen) {
                p.set_status(format!("Moved “{name}” to the Trash"));
            }
        }
        if to_projects && !go_home {
            self.show_projects(ctx, false);
        }
        // SF_START_NEW opens the empty project window and SF_SHOW_TEMPLATES the templates
        // straight away (for screenshots)
        if action.is_none() && !self.started_new && !splashing {
            self.started_new = true;
            if std::env::var_os("SF_START_NEW").is_some() {
                action = Some(PickerAction::NewProject);
            } else if std::env::var_os("SF_SHOW_TEMPLATES").is_some() {
                self.show_projects(ctx, true);
            }
        }
        match action {
            Some(PickerAction::OpenProject(p)) => open_request = Some(p),
            Some(PickerAction::NewProject) => {
                self.screen = Screen::Blank;
                self.set_window_mode(ctx, WindowMode::Editor);
                ctx.send_viewport_cmd(egui::ViewportCommand::Title("New project".into()));
            }
            Some(PickerAction::ShowProjects) => self.show_projects(ctx, false),
            Some(PickerAction::ShowToolbar) => self.show_picker(ctx),
            Some(PickerAction::OpenProjectDialog) => self.ask(ctx, pick_project, &mut open_request),
            // opened like an import: the editor window with the progress dialog, then the project
            Some(PickerAction::NewFromUserTemplate(template)) => {
                let request = PathBuf::from(format!("{USER_TEMPLATE_SCHEME}{}", template.display()));
                self.fresh_open = Some(request.clone());
                open_request = Some(request);
            }
            Some(PickerAction::RemoveTemplate(p)) => {
                let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                match crate::os::move_to_trash(&p) {
                    Ok(()) => {
                        if let Screen::Projects(pk) = &mut self.screen {
                            pk.reload_templates();
                            pk.set_status(format!("Moved the template “{name}” to the Trash"));
                        }
                    }
                    Err(e) => self.error = Some(format!("Could not move the template “{name}” to the Trash: {e}")),
                }
            }
            Some(PickerAction::NewFromTemplate(key)) => {
                let request = PathBuf::from(format!("{TEMPLATE_SCHEME}{key}"));
                self.fresh_open = Some(request.clone());
                open_request = Some(request);
            }
            Some(PickerAction::StartRecording(mut req)) => {
                if let Some(msg) = crate::recorder::check_permissions(&mut req) {
                    self.error = Some(msg);
                } else {
                    Self::place_picker(ctx, 520.0, 110.0);
                    self.screen = Screen::Recording(RecordingScreen::new(req));
                    crate::vibrancy::set(None, 0.0, 0.0);
                }
            }
            Some(PickerAction::SelectArea(mut req)) => {
                if let Some(msg) = crate::recorder::check_permissions(&mut req) {
                    self.error = Some(msg);
                } else {
                    let d = sf_recording::discover();
                    let display = d.main_display().or_else(|| d.displays.first());
                    if let Some(disp) = display {
                        let b = disp.bounds_points;
                        let screen = egui::Rect::from_min_size(egui::pos2(b.x as f32, b.y as f32), egui::vec2(b.width as f32, b.height as f32));
                        req.display_id = Some(disp.id.to_string());
                        self.area_select = Some((crate::area_select::AreaSelect::new(disp.id, screen), req));
                    }
                }
            }
            Some(PickerAction::SelectWindow(mut req)) => {
                if let Some(msg) = crate::recorder::check_permissions(&mut req) {
                    self.error = Some(msg);
                } else if crate::recorder::picks_window_in_portal() {
                    // Wayland: other windows cannot be listed; the screen-sharing dialog picks one
                    Self::place_picker(ctx, 520.0, 110.0);
                    self.screen = Screen::Recording(RecordingScreen::new(req));
                    crate::vibrancy::set(None, 0.0, 0.0);
                } else {
                    let d = sf_recording::discover();
                    if let Some(disp) = d.main_display().or_else(|| d.displays.first()) {
                        let b = disp.bounds_points;
                        let screen = egui::Rect::from_min_size(egui::pos2(b.x as f32, b.y as f32), egui::vec2(b.width as f32, b.height as f32));
                        req.display_id = Some(disp.id.to_string());
                        self.window_select = Some((crate::window_select::WindowSelect::new(screen), req));
                    }
                }
            }
            Some(PickerAction::SetAppearance(a)) => {
                self.prefs.appearance = a;
                self.prefs.save();
                a.apply(ctx);
            }
            Some(PickerAction::SetCheckUpdates(on)) => {
                self.prefs.check_updates = on;
                self.prefs.save();
            }
            Some(PickerAction::CheckUpdates) => crate::update::check(ctx),
            Some(PickerAction::RemoveProject(p)) => {
                let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                match crate::os::move_to_trash(&p) {
                    Ok(()) => {
                        self.prefs.recent.retain(|r| r != &p);
                        self.prefs.save();
                        if let Screen::Projects(pk) = &mut self.screen {
                            pk.set_status(format!("Moved “{name}” to the Trash"));
                        }
                    }
                    Err(e) => self.error = Some(format!("Could not move “{name}” to the Trash: {e}")),
                }
            }
            Some(PickerAction::Quit) => {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
        if let Some((sel, _)) = self.window_select.as_mut() {
            match sel.show(ctx) {
                crate::window_select::WindowOutcome::Pending => {}
                crate::window_select::WindowOutcome::Cancelled => self.window_select = None,
                crate::window_select::WindowOutcome::Done(w) => {
                    let (_, mut req) = self.window_select.take().unwrap();
                    let bounds = crate::recorder::activate_and_locate(w.pid, w.id).unwrap_or(w.bounds);
                    req.area = Some(bounds);
                    req.window_id = Some(w.id.to_string());
                    Self::place_picker(ctx, 520.0, 110.0);
                    self.screen = Screen::Recording(RecordingScreen::new(req));
                    crate::vibrancy::set(None, 0.0, 0.0);
                }
            }
        }
        if let Some((sel, _)) = self.area_select.as_mut() {
            match sel.show(ctx) {
                crate::area_select::AreaOutcome::Pending => {}
                crate::area_select::AreaOutcome::Cancelled => self.area_select = None,
                crate::area_select::AreaOutcome::Done(r) => {
                    let (_, mut req) = self.area_select.take().unwrap();
                    let area = sf_project::schema::common::Rect { x: r.min.x as f64, y: r.min.y as f64, width: r.width() as f64, height: r.height() as f64 };
                    req.area = Some(area);
                    Self::place_picker(ctx, 520.0, 110.0);
                    self.screen = Screen::Recording(RecordingScreen::new(req));
                    crate::vibrancy::set(None, 0.0, 0.0);
                }
            }
        }
        if let Some((p, r)) = loaded {
            self.open_project(p, r, ctx);
        }
        if let Some(p) = open_request {
            self.begin_open(p, ctx);
        }

        if let Some(err) = self.error.clone() {
            self.error_modal(ctx, &err);
        }
        #[cfg(target_os = "linux")]
        self.update_input_region(ctx);
        #[cfg(target_os = "windows")]
        self.update_window_shape(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_installs_check_for_updates_in_screenforge_dark() {
        let p = Prefs::default();
        assert!(p.check_updates && p.last_update_check.is_none() && p.recent.is_empty());
        assert_eq!(p.appearance, crate::picker::Appearance::ScreenForge);
    }
}
