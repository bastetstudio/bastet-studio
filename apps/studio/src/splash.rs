//! The window shown while the app starts: the logo with the name beside it and a progress bar
//! along the bottom, while models, prices and this computer's
//! export allowance brought up to date from the backend into the local database. It never holds
//! the app up: offline or on a slow connection the toolbar comes up with what was saved last
//! time, and a sync still running finishes in the background.

use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use sf_license::Sync;

use crate::theme;

pub const SIZE: [f32; 2] = [560.0, 260.0];
/// Shown at least this long, so it does not flash by.
const MIN_SHOWN: Duration = Duration::from_millis(900);
/// The longest it waits for the backend.
const MAX_WAIT: Duration = Duration::from_millis(3500);
const LOGO: f32 = 112.0;
const MARGIN: f32 = 40.0;

pub struct Splash {
    started: Instant,
    rx: Receiver<Sync>,
    result: Option<Sync>,
    placed: bool,
    logo: Option<egui::TextureHandle>,
    /// The bar as drawn, 0 to 1; it only moves forward.
    bar: f32,
    /// It has been shown; what comes next may appear.
    pub over: bool,
    /// Its window was moved out of the way of the Welcome window.
    pub parked: bool,
}

/// The splash is over: the sync is done (or given up on) and it has been seen, up to a full bar.
fn finished(shown: Duration, synced: bool, bar: f32) -> bool {
    shown >= MIN_SHOWN && (synced && bar > 0.98 || shown >= MAX_WAIT)
}

/// How far the bar should be. How long the backend takes is not known, so it slows down on the
/// way and only an answer fills it.
fn progress(shown: Duration, synced: bool) -> f32 {
    let t = shown.as_secs_f32();
    if synced { (t / (MIN_SHOWN.as_secs_f32() - 0.2)).min(1.0) } else { 0.9 * (1.0 - (-t / 1.2).exp()) }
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
        Splash { started: Instant::now(), rx, result: None, placed: false, logo: None, bar: 0.0, over: false, parked: false }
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
        let shown = self.started.elapsed();
        // reading "You're offline" takes a moment longer
        let synced = self.result.is_some_and(|r| r != Sync::Offline || shown >= MIN_SHOWN * 2);
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.bar = self.bar.max(egui::lerp(self.bar..=progress(shown, synced), (dt * 12.0).min(1.0)));

        // the logo on the left (its image has a tenth of clear space around it, which hangs out so
        // it lines up with the bar), the name beside it
        let mid = rect.top() + 108.0;
        let tile = egui::Rect::from_min_size(egui::pos2(rect.left() + MARGIN - LOGO * 0.1, mid - LOGO / 2.0), egui::vec2(LOGO, LOGO));
        egui::Image::new((logo.id(), tile.size())).paint_at(ui, tile);
        let p = ui.painter();
        let x = tile.right() + 28.0;
        p.text(egui::pos2(x, mid - 12.0), egui::Align2::LEFT_CENTER, "ScreenForge", egui::FontId::proportional(38.0), pal.text);
        p.text(egui::pos2(x + 2.0, mid + 24.0), egui::Align2::LEFT_CENTER, format!("Version {}", env!("CARGO_PKG_VERSION")), egui::FontId::proportional(13.0), pal.text_faint);
        // what it is doing, over the progress bar
        let track = egui::Rect::from_min_max(egui::pos2(rect.left() + MARGIN, rect.bottom() - 35.0), egui::pos2(rect.right() - MARGIN, rect.bottom() - 32.0));
        p.text(egui::pos2(track.left(), track.top() - 10.0), egui::Align2::LEFT_BOTTOM, line(self.result), egui::FontId::proportional(12.5), pal.text_dim);
        p.rect_filled(track, 1.0, pal.card_3);
        p.rect_filled(track.with_max_x(track.left() + track.width() * self.bar), 1.0, pal.accent);
        ctx.request_repaint();
        finished(shown, synced, self.bar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_seen_but_never_waits_long() {
        assert!(!finished(Duration::from_millis(100), true, 1.0));
        assert!(finished(MIN_SHOWN, true, 1.0));
        assert!(!finished(MIN_SHOWN, true, 0.5), "the bar fills first");
        assert!(!finished(MIN_SHOWN, false, 0.5));
        assert!(finished(MAX_WAIT, false, 0.8), "a server that does not answer cannot keep the app from starting");
    }

    #[test]
    fn only_an_answer_fills_the_bar() {
        assert!(progress(MAX_WAIT, false) < 0.9);
        assert_eq!(progress(MIN_SHOWN, true), 1.0);
    }
}
