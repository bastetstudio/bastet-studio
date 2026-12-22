//! Recording picker: the floating toolbar Screen Studio shows at launch.
//!
//! ```text
//! ( × │ [Display] [Window] [Area] [Device] │ No camera  No microphone  No system audio │ 📁 ⚙▾ )
//! ```
//! The window is frameless and transparent; the pill is painted by us.

use std::path::PathBuf;

use egui::{pos2, vec2, Align2, CornerRadius, FontId, RichText, Sense, Stroke, Ui};

use crate::app::Prefs;
use crate::theme;
use crate::widgets;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Display,
    Window,
    Area,
    Device,
}

#[derive(Debug, Clone, Default)]
pub struct InputDevice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct WindowEntry {
    pub id: u32,
    pub pid: i32,
    pub app: String,
    pub title: String,
    /// Global screen points, top-left origin.
    pub bounds: sf_project::schema::common::Rect,
    pub on_screen: bool,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct DisplayEntry {
    pub id: u32,
    pub name: String,
    pub bounds: sf_project::schema::common::Rect,
    pub is_main: bool,
}

/// Capture sources available on this machine (filled by the recorder crate).
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct Inputs {
    pub cameras: Vec<InputDevice>,
    /// iPhones and iPads connected by cable.
    pub phones: Vec<InputDevice>,
    pub microphones: Vec<InputDevice>,
    pub displays: Vec<DisplayEntry>,
    pub windows: Vec<WindowEntry>,
    pub system_audio_supported: bool,
}

impl Inputs {
    /// Take the device lists (cameras, microphones, windows) from a background discovery.
    pub fn merge_devices(&mut self, d: Inputs) {
        self.cameras = d.cameras;
        self.phones = d.phones;
        self.microphones = d.microphones;
        self.windows = d.windows;
    }
}

/// Theme preference stored in prefs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    /// ScreenForge dark: the website's dark colours (the default).
    #[default]
    #[serde(rename = "screenforge")]
    ScreenForge,
    /// ScreenForge light: the website's light colours.
    #[serde(rename = "screenforge-light")]
    ScreenForgeLight,
    /// ScreenForge light or dark, with the system.
    System,
    /// Solarized Light.
    Light,
    /// Catppuccin Mocha.
    Dark,
    /// Dark, with the Osaka Jade palette.
    #[serde(rename = "osaka-jade")]
    OsakaJade,
}

impl Appearance {
    /// Every choice with its name, in menu order.
    pub const ALL: [(Appearance, &'static str); 6] = [
        (Appearance::ScreenForge, "ScreenForge Dark"),
        (Appearance::ScreenForgeLight, "ScreenForge Light"),
        (Appearance::System, "Match system"),
        (Appearance::Dark, "Catppuccin Mocha"),
        (Appearance::Light, "Solarized Light"),
        (Appearance::OsakaJade, "Osaka Jade"),
    ];

    /// The choices as menu rows, `self` ticked; returns the one picked.
    pub fn menu(self, ui: &mut Ui) -> Option<Appearance> {
        let mut picked = None;
        for (choice, name) in Self::ALL {
            if widgets::menu_item(ui, self == choice, name).clicked() {
                picked = Some(choice);
            }
        }
        picked
    }

    pub fn preference(self) -> egui::ThemePreference {
        match self {
            Appearance::System => egui::ThemePreference::System,
            Appearance::Light | Appearance::ScreenForgeLight => egui::ThemePreference::Light,
            Appearance::ScreenForge | Appearance::Dark | Appearance::OsakaJade => egui::ThemePreference::Dark,
        }
    }

    /// Make the theme module use this preference's dark palette, then set egui's theme.
    pub fn apply(self, ctx: &egui::Context) {
        use crate::theme::{DARK, FORGE_DARK, FORGE_LIGHT, LIGHT, OSAKA_JADE};
        let (dark, light) = match self {
            Appearance::ScreenForge | Appearance::ScreenForgeLight | Appearance::System => (FORGE_DARK, FORGE_LIGHT),
            Appearance::OsakaJade => (OSAKA_JADE, LIGHT),
            Appearance::Light | Appearance::Dark => (DARK, LIGHT),
        };
        crate::theme::set_palettes(dark, light);
        ctx.set_theme(self.preference());
        crate::theme::sync(ctx);
    }
}

/// What the user asked the picker to do.
#[derive(Debug, Clone)]
pub enum PickerAction {
    OpenProject(PathBuf),
    OpenProjectDialog,
    /// An empty project window to drop a video into.
    NewProject,
    /// A project from the template with this key (a video without a recording), with stand-in
    /// titles and cards to change in the editor.
    NewFromTemplate(String),
    /// A project from a template the user saved (its package's path).
    NewFromUserTemplate(PathBuf),
    /// Move a template the user saved to the Trash.
    RemoveTemplate(PathBuf),
    StartRecording(RecordRequest),
    /// Open the drag-to-select overlay; the app starts the recording with the chosen rect.
    SelectArea(RecordRequest),
    /// Open the click-a-window overlay; the app starts the recording with the chosen window.
    SelectWindow(RecordRequest),
    SetAppearance(Appearance),
    /// Turn the automatic update check on or off.
    SetCheckUpdates(bool),
    /// Check for a newer release now.
    CheckUpdates,
    /// The projects and templates, in the main window.
    ShowProjects,
    /// Back to the recording toolbar.
    ShowToolbar,
    /// Move a recent project to the Trash and forget it.
    RemoveProject(PathBuf),
    Quit,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct RecordRequest {
    pub mode: Mode,
    pub display_id: Option<String>,
    pub window_id: Option<String>,
    /// Region to record in global screen points (Area and Window modes).
    pub area: Option<sf_project::schema::common::Rect>,
    pub camera: Option<String>,
    pub microphone: Option<String>,
    pub system_audio: bool,
    pub countdown_ms: u64,
    /// Capture cursor + keystrokes (needs Input Monitoring; set by the permission check).
    pub capture_input: bool,
    /// Device mode: the iPhone or iPad to record (`sf_recording::device::DeviceInfo::id`).
    pub device: Option<String>,
}

pub struct Picker {
    pub inputs: Inputs,
    pub mode: Option<Mode>,
    pub camera: Option<String>,
    pub microphone: Option<String>,
    /// Live level of the selected microphone (fills the microphone icon on the picker).
    mic_meter: Option<crate::mic_meter::MicMeter>,
    /// Bar width that fits its contents (measured each frame; long device names widen it).
    bar_w: f32,
    pub system_audio: bool,
    pub countdown_ms: u64,
    /// Short notice above the bar ("Moved … to the Trash") and when it was shown; it fades
    /// out after [`STATUS_FOR`].
    status: Option<(String, std::time::Instant)>,
    /// The bar, in window points (last frame).
    pub bar_rect: egui::Rect,
    /// Height the window should have this frame (bar only, or bar + open panel/menu).
    pub wanted_height: f32,
    /// Cameras, microphones and windows being listed on a background thread.
    devices_rx: Option<std::sync::mpsc::Receiver<Inputs>>,
    /// Menu text has been laid out once (glyphs are in the font atlas).
    menus_warm: bool,
    /// Settings → AI agents: whether Claude Code has the MCP server.
    agents: crate::agents::Agents,
}

impl Default for Picker {
    fn default() -> Self {
        Picker { inputs: Inputs::default(), mode: None, camera: None, microphone: None, mic_meter: None, bar_w: PILL_SIZE.x, system_audio: false, countdown_ms: 5000, status: None, bar_rect: egui::Rect::NOTHING, wanted_height: BAR_WINDOW_H, devices_rx: None, menus_warm: false, agents: Default::default() }
    }
}

pub const PILL_SIZE: egui::Vec2 = vec2(950.0, 62.0);
pub const PILL_MARGIN: f32 = 10.0;
/// Window height when only the bar is shown (no transparent dead zone that would eat clicks).
pub const BAR_WINDOW_H: f32 = PILL_SIZE.y + PILL_MARGIN * 2.0;
/// Height of the status notice above the bar, plus its gap.
const STATUS_H: f32 = 28.0 + 8.0;
/// Window height that fits the bar and a status notice.
const STATUS_WINDOW_H: f32 = BAR_WINDOW_H + STATUS_H;
/// How long a status notice stays up.
const STATUS_FOR: std::time::Duration = std::time::Duration::from_secs(4);
/// Window height while a menu is open: tall enough for the settings menu above the bar
/// (its AI agents section included).
pub const MENU_WINDOW_H: f32 = 720.0;
pub const PILL_RADIUS: f32 = 10.0;

impl Picker {
    /// Fill `inputs`: displays now (cheap), the rest from a background thread so the toolbar
    /// appears without waiting for device listing (cameras run ffmpeg).
    pub fn load_inputs(&mut self) {
        self.inputs = crate::recorder::display_inputs();
        self.load_device_inputs();
    }

    /// List cameras, microphones, windows and connected iPhones/iPads on a background thread.
    fn load_device_inputs(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::recorder::device_inputs());
        });
        self.devices_rx = Some(rx);
        self.menus_warm = false;
    }

    /// Lay out the menus' text once so its glyphs are rasterized before a menu first opens (a new glyph or size rebuilds the font atlas mid-frame).
    fn warm_menu_text(&self, ui: &Ui) {
        let color = theme::p().on_glass;
        let fonts = [egui::TextStyle::Body.resolve(ui.style()), egui::TextStyle::Button.resolve(ui.style()), egui::TextStyle::Small.resolve(ui.style()), FontId::proportional(11.0), FontId::proportional(12.0), FontId::proportional(13.0)];
        let mut texts: Vec<String> = [
            "Don't record camera", "Don't record microphone", "Don't record system audio", "Record system audio from all apps",
            "Recording countdown", "None", "3 seconds", "5 seconds", "10 seconds", "Appearance", "Match system", "Light", "Dark", "Osaka Jade", "Quit ScreenForge",
        ]
        .map(String::from)
        .to_vec();
        texts.extend(self.inputs.cameras.iter().chain(&self.inputs.microphones).map(|d| d.name.clone()));
        ui.fonts_mut(|f| {
            for t in &texts {
                for font in &fonts {
                    let _ = f.layout(t.clone(), font.clone(), color, f32::INFINITY);
                }
            }
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, prefs: &Prefs) -> Option<PickerAction> {
        let mut action = None;
        if let Some(rx) = &self.devices_rx {
            match rx.try_recv() {
                Ok(d) => {
                    self.inputs.merge_devices(d);
                    self.devices_rx = None;
                    self.menus_warm = false;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(30)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.devices_rx = None,
            }
        }
        if !self.menus_warm {
            self.warm_menu_text(ui);
            self.menus_warm = true;
        }
        let full = ui.max_rect();
        // transparent window anchored to the bottom of the screen: the pill sits at the
        // bottom, menus open upwards
        let pill = egui::Rect::from_center_size(pos2(full.center().x, full.bottom() - PILL_MARGIN - PILL_SIZE.y / 2.0), vec2(self.bar_w.min(full.width() - 2.0 * PILL_MARGIN), PILL_SIZE.y));
        self.bar_rect = pill;
        crate::vibrancy::set(Some([pill.left(), pill.top(), pill.width(), pill.height()]), full.height(), PILL_RADIUS);
        let pal = theme::p();
        let tint = if crate::vibrancy::is_active() { pal.glass } else { pal.glass_solid };
        let painter = ui.painter();
        painter.rect(pill, CornerRadius::same(PILL_RADIUS as u8), tint, Stroke::new(1.0, pal.glass_border), egui::StrokeKind::Inside);

        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(pill.shrink2(vec2(14.0, 8.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 10.0;

        // close
        let (r, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.painter().circle_filled(r.center(), 13.0, pal.glass_button);
        widgets::paint_icon(ui.painter(), egui::Rect::from_center_size(r.center(), vec2(11.0, 11.0)), widgets::Icon::Close, pal.glass_button_fg);
        if resp.clicked() {
            action = Some(PickerAction::Quit);
        }
        divider(ui);

        for (mode, icon, label) in [(Mode::Display, widgets::Icon::Display, "Display"), (Mode::Window, widgets::Icon::Window, "Window"), (Mode::Area, widgets::Icon::Area, "Area"), (Mode::Device, widgets::Icon::Device, "Device")] {
            if mode == Mode::Device {
                let tip = "Record an iPhone or iPad connected by cable";
                let b = mode_button(ui, icon, label, self.mode == Some(mode)).on_hover_text(tip);
                // several devices: choose one from a menu; one: record it; none: say how
                if self.inputs.phones.len() > 1 {
                    let phones = self.inputs.phones.clone();
                    egui::Popup::menu(&b).show(|ui| {
                        for p in &phones {
                            if ui.button(&p.name).clicked() {
                                action = Some(self.record_device(p));
                            }
                        }
                    });
                } else if b.clicked() {
                    match self.inputs.phones.first().cloned() {
                        Some(p) => action = Some(self.record_device(&p)),
                        None => {
                            self.set_status("Connect an iPhone or iPad with a cable, unlock it and tap Trust, then click Device again");
                            // list again: the device appears once connected and trusted
                            if self.devices_rx.is_none() {
                                self.load_device_inputs();
                            }
                        }
                    }
                }
                continue;
            }
            let b = mode_button(ui, icon, label, self.mode == Some(mode));
            if b.clicked() {
                self.mode = Some(mode);
                action = self.start(mode);
            }
        }
        divider(ui);

        // inputs
        let cam_label = self.camera.as_ref().and_then(|id| self.inputs.cameras.iter().find(|c| &c.id == id)).map(|c| c.name.clone()).unwrap_or_else(|| "No camera".into());
        let cam_menu = input_menu(ui, widgets::Icon::Camera, &cam_label, self.camera.is_some(), |ui| {
            if crate::widgets::menu_item(ui, self.camera.is_none(), "Don't record camera").clicked() {
                self.camera = None;
            }
            for c in &self.inputs.cameras {
                if crate::widgets::menu_item(ui, self.camera.as_deref() == Some(&c.id), &c.name).clicked() {
                    self.camera = Some(c.id.clone());
                    // ask now so the system prompt is answered before the recording starts
                    let _ = sf_recording::permissions::request_camera();
                }
            }
        });
        let mic_label = self.microphone.as_ref().and_then(|id| self.inputs.microphones.iter().find(|c| &c.id == id)).map(|c| c.name.clone()).unwrap_or_else(|| "No microphone".into());
        if self.microphone.is_none() {
            // SF_TEST_MIC=<device name substring>: UI tests preselect a microphone
            if let Ok(want) = std::env::var("SF_TEST_MIC") {
                self.microphone = self.inputs.microphones.iter().find(|c| c.name.contains(&want)).map(|c| c.id.clone());
            }
        }
        // the meter opens the device by id (unique) and the name is kept for the hover label
        let mic_name = self.microphone.as_ref().filter(|id| self.inputs.microphones.iter().any(|c| &c.id == *id)).cloned();
        match (&mic_name, &self.mic_meter) {
            (Some(n), Some(m)) if &m.device_name == n => {}
            (Some(n), _) => self.mic_meter = crate::mic_meter::MicMeter::start(n),
            (None, Some(_)) => self.mic_meter = None,
            _ => {}
        }
        let mic_level = self.mic_meter.as_ref().map(|m| m.level());
        if mic_level.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        let mic_menu = input_menu_level(ui, widgets::Icon::Mic, &mic_label, self.microphone.is_some(), mic_level, |ui| {
            if crate::widgets::menu_item(ui, self.microphone.is_none(), "Don't record microphone").clicked() {
                self.microphone = None;
            }
            for c in &self.inputs.microphones {
                if crate::widgets::menu_item(ui, self.microphone.as_deref() == Some(&c.id), &c.name).clicked() {
                    self.microphone = Some(c.id.clone());
                    // voice-overs of this recording start from the same microphone
                    crate::voice_over::choose(Some(sf_recording::discover::AudioDevice { id: c.id.clone(), name: c.name.clone(), is_default: false }));
                }
            }
        });
        let sys_label = if self.system_audio { "System audio" } else { "No system audio" };
        let sys_menu = input_menu(ui, widgets::Icon::Audio, sys_label, self.system_audio, |ui| {
            if crate::widgets::menu_item(ui, !self.system_audio, "Don't record system audio").clicked() {
                self.system_audio = false;
            }
            let supported = self.inputs.system_audio_supported;
            let r = ui.add_enabled_ui(supported, |ui| crate::widgets::menu_item(ui, self.system_audio, "Record system audio from all apps")).inner;
            if r.clicked() {
                self.system_audio = true;
            }
        });
        divider(ui);

        // the projects open in the main window, like a new project
        if widgets::icon_button_tinted(ui, widgets::Icon::Folder, 18.0, "Projects", theme::p().accent).clicked() {
            action = Some(PickerAction::ShowProjects);
        }
        // settings (a dot when a newer release is out)
        let update = crate::update::current();
        let gear = widgets::icon_text_button(ui, Some(widgets::Icon::Gear), "", true);
        if update.has_update() {
            ui.painter().circle_filled(pos2(gear.rect.left() + 20.0, gear.rect.top() + 7.0), 3.0, theme::p().accent_hover);
        }
        // fit the bar to what it holds (14 px inner margin each side)
        let fit = (gear.rect.right() - pill.left() + 14.0).ceil();
        if (fit - self.bar_w).abs() > 0.5 {
            self.bar_w = fit;
            ui.ctx().request_repaint();
        }
        bar_menu(&gear, egui::RectAlign::TOP_END, |ui| {
            menu_section(ui, "Recording countdown", true);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.add_space(6.0);
                for (ms, l) in [(0u64, "Off"), (3000, "3s"), (5000, "5s"), (10000, "10s")] {
                    if menu_chip(ui, self.countdown_ms == ms, l).clicked() {
                        self.countdown_ms = ms;
                    }
                }
            });
            menu_section(ui, "Appearance", false);
            if let Some(choice) = prefs.appearance.menu(ui) {
                action = Some(PickerAction::SetAppearance(choice));
            }
            menu_section(ui, "Auto zoom", false);
            let typing = sf_recording::permissions::accessibility().is_granted();
            let r = crate::widgets::menu_item(ui, typing, if typing { "Zooms follow typing" } else { "Let zooms follow typing…" });
            if !typing && r.on_hover_text("Allow Accessibility so automatic zooms follow the text caret while you type").clicked() {
                if sf_recording::permissions::request_accessibility() != sf_recording::PermissionStatus::Granted {
                    let _ = sf_recording::permissions::open_settings(sf_recording::Permission::Accessibility);
                }
            }
            if let Some(sf) = crate::agents::cli_path() {
                use crate::agents::Claude;
                menu_section(ui, "AI agents", false);
                self.agents.check();
                self.agents.poll(ui.ctx());
                const WHAT: &str = "Your agent can record the screen and edit projects with ScreenForge's tools (an MCP server on this computer; ScreenForge spends no AI tokens of its own)";
                match self.agents.claude.clone() {
                    Claude::Connected => {
                        crate::widgets::menu_item(ui, true, "Connected to Claude Code").on_hover_text(format!("{WHAT}. Ask Claude Code to record or edit a video; restart sessions that were already open."));
                    }
                    Claude::Unknown | Claude::Working => menu_note(ui, "Looking for Claude Code…"),
                    Claude::Missing => menu_note(ui, "Claude Code not found: copy the command below"),
                    Claude::NotConnected | Claude::Failed(_) => {
                        let failed = match &self.agents.claude {
                            Claude::Failed(e) => format!(" (last try: {e})"),
                            _ => String::new(),
                        };
                        if crate::widgets::menu_item(ui, false, "Add to Claude Code").on_hover_text(format!("{WHAT}. Runs claude mcp add for all your projects{failed}")).clicked() {
                            self.agents.add(sf.clone());
                        }
                    }
                }
                if crate::widgets::menu_item(ui, false, "Add to Cursor").on_hover_text(format!("{WHAT}. Opens Cursor to confirm")).clicked() {
                    crate::os::open(crate::agents::cursor_link(&sf));
                }
                if crate::widgets::menu_item(ui, false, "Add to VS Code").on_hover_text(format!("{WHAT}. Opens VS Code to confirm")).clicked() {
                    crate::os::open(crate::agents::vscode_link(&sf));
                }
                if crate::widgets::menu_item(ui, false, "Copy MCP command").on_hover_text("For Codex, Gemini CLI and other agents: the server is this command, run over stdio").clicked() {
                    ui.ctx().copy_text(crate::agents::claude_command(&sf));
                    self.status = Some(("Copied the Claude Code command; other agents run the same program with the argument mcp".into(), std::time::Instant::now()));
                }
            }
            menu_section(ui, &format!("Updates · v{}", crate::update::version()), false);
            match &update {
                crate::update::State::Available { version, url } => {
                    if crate::widgets::menu_item(ui, false, format!("Update to v{version}…")).on_hover_text("Open the release page to download it").clicked() {
                        crate::os::open(url);
                    }
                }
                crate::update::State::Downloading { version, done, total } => {
                    let pct = if *total > 0 { format!(" {}%", done * 100 / total) } else { String::new() };
                    menu_note(ui, &format!("Downloading v{version}…{pct}"));
                }
                crate::update::State::Ready { version } => {
                    if crate::widgets::menu_item(ui, false, format!("Restart to update to v{version}")).on_hover_text("Quit, install the new version and open it again").clicked() {
                        crate::update::restart();
                    }
                }
                crate::update::State::InstallFailed { version, url, error } => {
                    if crate::widgets::menu_item(ui, false, format!("Update to v{version}…")).on_hover_text(format!("The update could not be installed ({error}). Open the release page to download it")).clicked() {
                        crate::os::open(url);
                    }
                }
                crate::update::State::Checking => menu_note(ui, "Checking…"),
                crate::update::State::UpToDate => menu_note(ui, "ScreenForge is up to date"),
                crate::update::State::Failed(_) => menu_note(ui, "Could not reach GitHub"),
                crate::update::State::Idle => {}
            }
            if !matches!(update, crate::update::State::Checking) && crate::widgets::menu_item(ui, false, "Check for updates now").clicked() {
                action = Some(PickerAction::CheckUpdates);
            }
            if crate::widgets::menu_item(ui, prefs.check_updates, "Check automatically").on_hover_text("Once a day at launch: one request to GitHub's public releases API, nothing about you is sent. A newer version downloads in the background and installs when you restart").clicked() {
                action = Some(PickerAction::SetCheckUpdates(!prefs.check_updates));
            }
            menu_rule(ui);
            if crate::widgets::menu_item(ui, false, "Quit ScreenForge").clicked() {
                action = Some(PickerAction::Quit);
            }
        });

        // Menus open above the bar, so the window must be tall first. Grow it while the pointer
        // is on a menu button: a click then opens the menu at once instead of waiting a few
        // frames for the window to resize. Tested against this frame's button rects: egui's
        // hover state uses last frame's layout, which is off by the resize just made.
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let menu_hover = pointer.is_some_and(|p| [&cam_menu, &mic_menu, &sys_menu, &gear].iter().any(|r| r.rect.contains(p)));
        let any_menu = egui::Popup::is_any_open(ui.ctx()) || menu_hover;
        // the status notice expires on its own
        if self.status.as_ref().is_some_and(|(_, at)| at.elapsed() >= STATUS_FOR) {
            self.status = None;
        }
        let status_h = if self.status.is_some() { STATUS_WINDOW_H } else { 0.0 };
        let menu_h = if any_menu { MENU_WINDOW_H } else { 0.0 };
        let wanted = menu_h.max(status_h).max(BAR_WINDOW_H);
        // never shrink mid-click: resizing moves the bar in window coordinates, and the release
        // would land somewhere else and lose the click
        self.wanted_height = if ui.input(|i| i.pointer.any_down()) { wanted.max(self.wanted_height) } else { wanted };
        if let Some((s, at)) = &self.status {
            let w = 520.0;
            let r = egui::Rect::from_center_size(pos2(pill.center().x, pill.top() - 8.0 - 14.0), vec2(w, 28.0));
            ui.painter().rect_filled(r, CornerRadius::same(8), theme::p().glass_solid);
            ui.painter().text(r.center(), Align2::CENTER_CENTER, s, FontId::proportional(13.0), theme::p().text_dim);
            ui.ctx().request_repaint_after(STATUS_FOR.saturating_sub(at.elapsed()));
        }
        action
    }

    /// Show a short notice above the bar; it goes away on its own.
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), std::time::Instant::now()));
    }

    /// Build a request for `mode` with the current input choices.
    pub fn request(&self, mode: Mode, area: Option<sf_project::schema::common::Rect>, window_id: Option<String>) -> RecordRequest {
        let display_id = area
            .and_then(|a| self.inputs.displays.iter().find(|d| a.x + a.width / 2.0 >= d.bounds.x && a.x + a.width / 2.0 < d.bounds.x + d.bounds.width && a.y + a.height / 2.0 >= d.bounds.y && a.y + a.height / 2.0 < d.bounds.y + d.bounds.height))
            .or_else(|| self.inputs.displays.iter().find(|d| d.is_main))
            .or_else(|| self.inputs.displays.first())
            .map(|d| d.id.to_string());
        RecordRequest {
            mode,
            display_id,
            window_id,
            area,
            camera: self.camera.clone(),
            microphone: self.microphone.clone(),
            system_audio: self.system_audio,
            countdown_ms: self.countdown_ms,
            capture_input: true,
            device: None,
        }
    }

    fn record_device(&mut self, phone: &InputDevice) -> PickerAction {
        self.mode = Some(Mode::Device);
        let mut req = self.request(Mode::Device, None, None);
        req.device = Some(phone.id.clone());
        PickerAction::StartRecording(req)
    }

    fn start(&mut self, mode: Mode) -> Option<PickerAction> {
        match mode {
            Mode::Display => Some(PickerAction::StartRecording(self.request(Mode::Display, None, None))),
            Mode::Area => Some(PickerAction::SelectArea(self.request(Mode::Area, None, None))),
            Mode::Window => Some(PickerAction::SelectWindow(self.request(Mode::Window, None, None))),
            Mode::Device => None,
        }
    }

}

/// A settings-menu group heading, with a hairline above it unless it is the first group.
fn menu_section(ui: &mut Ui, title: &str, first: bool) {
    if !first {
        menu_rule(ui);
    }
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(RichText::new(title.to_uppercase()).size(11.0).strong().color(theme::p().text_faint));
    });
    ui.add_space(2.0);
}

/// Hairline between settings-menu groups. Spans the menu's width without claiming any, so
/// the menu stays as narrow as its widest row.
fn menu_rule(ui: &mut Ui) {
    ui.add_space(3.0);
    let r = ui.allocate_space(vec2(0.0, 1.0)).1;
    let span = ui.max_rect().x_range().shrink(6.0);
    ui.painter().hline(span, r.center().y, Stroke::new(1.0, theme::glass_alpha(30)));
    ui.add_space(3.0);
}

/// One option of a compact segmented choice in the settings menu (the countdown).
fn menu_chip(ui: &mut Ui, selected: bool, text: &str) -> egui::Response {
    let pal = theme::p();
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.0), pal.on_glass);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, 24.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    if selected || resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(2), theme::glass_alpha(if selected { 44 } else { 24 }));
    }
    if selected {
        p.rect_stroke(rect, CornerRadius::same(2), Stroke::new(1.0, pal.accent_hover), egui::StrokeKind::Inside);
    }
    p.galley(rect.center() - galley.size() / 2.0, galley, pal.on_glass);
    resp
}

/// Quiet status line inside the settings menu, aligned with the row text.
fn menu_note(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(30.0);
        ui.label(RichText::new(text).size(12.0).color(theme::p().text_dim));
    });
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(1.0, 40.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, theme::glass_alpha(30));
}

fn mode_button(ui: &mut Ui, icon: widgets::Icon, label: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(66.0, 46.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    if resp.hovered() || selected {
        p.rect_filled(rect, CornerRadius::same(2), theme::glass_alpha(if selected { 44 } else { 24 }));
    }
    widgets::paint_icon(p, egui::Rect::from_center_size(pos2(rect.center().x, rect.top() + 16.0), vec2(22.0, 22.0)), icon, theme::p().on_glass);
    p.text(pos2(rect.center().x, rect.bottom() - 9.0), Align2::CENTER_CENTER, label, FontId::proportional(11.0), theme::p().text_dim);
    resp
}

/// Input picker pill on the bar: icon · label · chevron, with a subtle glass fill. `active`
/// (a device is selected) draws the icon in the accent colour.
fn input_menu(ui: &mut Ui, icon: widgets::Icon, label: &str, active: bool, add: impl FnOnce(&mut Ui)) -> egui::Response {
    input_menu_level(ui, icon, label, active, None, add)
}

/// `input_menu` with an optional live level (0..1) that fills the icon.
fn input_menu_level(ui: &mut Ui, icon: widgets::Icon, label: &str, active: bool, level: Option<f32>, add: impl FnOnce(&mut Ui)) -> egui::Response {
    let pal = theme::p();
    let font = FontId::proportional(13.0);
    // long device names end in "…" instead of being cut mid-letter
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_string(), font.clone(), pal.on_glass);
    job.wrap = egui::text::TextWrapping { max_width: 170.0, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let text_w = galley.size().x;
    let w = 12.0 + 16.0 + 8.0 + text_w + 6.0 + 10.0 + 10.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    if resp.hovered() || open {
        p.rect_filled(rect, CornerRadius::same(2), theme::glass_alpha(36));
    }
    let icon_color = if active { pal.accent_hover } else { pal.on_glass };
    let icon_rect = egui::Rect::from_center_size(pos2(rect.left() + 12.0 + 8.0, rect.center().y), vec2(16.0, 16.0));
    match level {
        // the microphone itself fills green as you talk
        Some(l) => widgets::paint_mic_level(p, icon_rect, l, icon_color, pal.meter),
        None => widgets::paint_icon(p, icon_rect, icon, icon_color),
    }
    let text_rect = egui::Rect::from_min_size(pos2(rect.left() + 12.0 + 16.0 + 8.0, rect.center().y - galley.size().y / 2.0), vec2(text_w, galley.size().y));
    p.with_clip_rect(text_rect.expand2(vec2(0.0, 4.0))).galley(text_rect.min, galley, pal.on_glass);
    widgets::paint_icon(p, egui::Rect::from_center_size(pos2(rect.right() - 10.0 - 5.0, rect.center().y + 1.0), vec2(10.0, 10.0)), widgets::Icon::ChevronDown, pal.text_dim);
    bar_menu(&resp, egui::RectAlign::TOP_START, |ui| {
        ui.set_min_width(260.0);
        add(ui);
    });
    resp
}

/// Popup menu styled like the bar: glass panel with 10 px corners, rows with 2 px corners, a
/// faint highlight on hover and accent text (not a filled block) for the current choice.
pub(crate) fn bar_menu(resp: &egui::Response, align: egui::RectAlign, add: impl FnOnce(&mut Ui)) {
    let pal = theme::p();
    let frame = egui::Frame::NONE
        .fill(pal.glass_solid)
        .stroke(Stroke::new(1.0, pal.glass_border))
        .corner_radius(CornerRadius::same(PILL_RADIUS as u8))
        .inner_margin(egui::Margin::same(6));
    egui::Popup::menu(resp).align(align).frame(frame).show(|ui| {
        let st = ui.style_mut();
        st.spacing.button_padding = vec2(10.0, 6.0);
        st.spacing.item_spacing.y = 2.0;
        let v = &mut st.visuals;
        v.selection.bg_fill = theme::glass_alpha(22);
        v.selection.stroke = Stroke::new(1.0, pal.accent_hover);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.corner_radius = CornerRadius::same(2);
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
        }
        v.widgets.hovered.weak_bg_fill = theme::glass_alpha(36);
        v.widgets.hovered.bg_fill = theme::glass_alpha(36);
        v.widgets.active.weak_bg_fill = theme::glass_alpha(48);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.on_glass);
        v.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.on_glass);
        add(ui);
    });
}
