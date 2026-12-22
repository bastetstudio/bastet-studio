//! The window shown while the app starts: the logo, and models, prices and this computer's
//! export allowance brought up to date from the backend into the local database. It never holds
//! the app up: offline or on a slow connection the toolbar comes up with what was saved last
//! time, and a sync still running finishes in the background.

use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use sf_license::Sync;

use crate::theme;

pub const SIZE: [f32; 2] = [360.0, 230.0];
/// Shown at least this long, so it does not flash by.
const MIN_SHOWN: Duration = Duration::from_millis(900);
/// The longest it waits for the backend.
const MAX_WAIT: Duration = Duration::from_millis(3500);
const LOGO: f32 = 72.0;

pub struct Splash {
    started: Instant,
    rx: Receiver<Sync>,
    result: Option<Sync>,
    placed: bool,
    logo: Option<egui::TextureHandle>,
    /// It has been shown; what comes next may appear.
    pub over: bool,
    /// Its window was moved out of the way of the Welcome window.
    pub parked: bool,
}

/// The splash is over: the sync is done (or given up on) and it has been seen.
fn finished(shown: Duration, synced: bool) -> bool {
    shown >= MIN_SHOWN && (synced || shown >= MAX_WAIT)
}

fn line(result: Option<Sync>) -> &'static str {
    match result {
        None => "Getting things ready…",
        Some(Sync::Done) => "Ready",
        Some(Sync::Offline) => "You're offline. Starting with what's on this computer.",
        // not something the user can act on: the saved data is used
        Some(Sync::Failed) => "Starting…",
    }
}

impl Splash {
    pub fn start(ctx: &egui::Context) -> Self {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(sf_license::sync());
            ctx.request_repaint();
        });
        Splash { started: Instant::now(), rx, result: None, placed: false, logo: None, over: false, parked: false }
    }

    /// Draw it; true once the app should go on.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let ctx = ui.ctx().clone();
        if !self.placed {
            if let Some(mon) = ctx.input(|i| i.viewport().monitor_size) {
                self.placed = true;
                let pos = [((mon.x - SIZE[0]) / 2.0).max(0.0), ((mon.y - SIZE[1]) / 2.0).max(0.0)];
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos.into()));
            }
        }
        if self.result.is_none() {
            match self.rx.try_recv() {
                Ok(r) => self.result = Some(r),
                Err(TryRecvError::Disconnected) => self.result = Some(Sync::Failed),
                Err(TryRecvError::Empty) => {}
            }
        }
        let pal = theme::p();
        let rect = ui.max_rect();
        // the window has no transparency on Windows, so it is filled to its corners there
        let radius = if cfg!(target_os = "windows") { 0 } else { 10 };
        ui.painter().rect(rect, egui::CornerRadius::same(radius), pal.bg, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        let logo = self.logo.get_or_insert_with(|| {
            let px = (LOGO * 2.0) as u32;
            let img = image::load_from_memory(include_bytes!("../assets/icon-256.png")).expect("app icon").resize_exact(px, px, image::imageops::FilterType::Lanczos3).to_rgba8();
            ctx.load_texture("splash-logo", egui::ColorImage::from_rgba_unmultiplied([px as usize; 2], img.as_raw()), egui::TextureOptions::LINEAR)
        });
        let x = rect.center().x;
        let at = |y: f32| egui::pos2(x, rect.top() + y);
        egui::Image::new((logo.id(), egui::vec2(LOGO, LOGO))).paint_at(ui, egui::Rect::from_center_size(at(70.0), egui::vec2(LOGO, LOGO)));
        let p = ui.painter();
        p.text(at(130.0), egui::Align2::CENTER_CENTER, "ScreenForge", egui::FontId::proportional(20.0), pal.text);
        p.text(at(156.0), egui::Align2::CENTER_CENTER, format!("Version {}", env!("CARGO_PKG_VERSION")), egui::FontId::proportional(11.5), pal.text_faint);
        p.text(at(196.0), egui::Align2::CENTER_CENTER, line(self.result), egui::FontId::proportional(12.5), pal.text_dim);
        if self.result.is_none() {
            egui::Spinner::new().size(14.0).color(pal.text_dim).paint_at(ui, egui::Rect::from_center_size(at(177.0), egui::vec2(14.0, 14.0)));
        }
        ctx.request_repaint_after(Duration::from_millis(100));
        // reading "You're offline" takes a moment longer
        let shown = self.started.elapsed();
        finished(shown, self.result.is_some_and(|r| r != Sync::Offline || shown >= MIN_SHOWN * 2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_seen_but_never_waits_long() {
        assert!(!finished(Duration::from_millis(100), true));
        assert!(finished(MIN_SHOWN, true));
        assert!(!finished(MIN_SHOWN, false));
        assert!(finished(MAX_WAIT, false), "a server that does not answer cannot keep the app from starting");
    }
}
