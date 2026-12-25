//! The window shown while the app starts: the logo and name on the left, a progress line along
//! the bottom edge, while models, prices and this computer's
//! export allowance brought up to date from the backend into the local database. It never holds
//! the app up: offline or on a slow connection the toolbar comes up with what was saved last
//! time, and a sync still running finishes in the background.

use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use sf_license::Sync;

use crate::theme;

pub const SIZE: [f32; 2] = [640.0, 400.0];
/// Shown at least this long, so it does not flash by.
const MIN_SHOWN: Duration = Duration::from_millis(900);
/// The longest it waits for the backend.
const MAX_WAIT: Duration = Duration::from_millis(3500);
const LOGO: f32 = 88.0;
/// Height of the name's letters.
const NAME_H: f32 = 30.0;
const MARGIN: f32 = 44.0;
const BAR_H: f32 = 4.0;
const DESCRIPTION: &str = "Screen recorder with\nan integrated AI editor";

pub struct Splash {
    started: Instant,
    rx: Receiver<Sync>,
    result: Option<Sync>,
    placed: bool,
    look: Look,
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

/// What the window shows, also as About (`about.rs`): the pictures are loaded the first time.
#[derive(Default)]
pub struct Look {
    logo: Option<egui::TextureHandle>,
    /// "BASTET" and "STUDIO", white, to be tinted.
    name: Option<[egui::TextureHandle; 2]>,
    /// A faint glow and lens rings on the right, see-through so the theme's background shows.
    art: Option<egui::TextureHandle>,
}

impl Look {
    /// `foot` is the line at the bottom; `bar` how far the progress line goes, 0 to 1.
    pub fn draw(&mut self, ui: &mut egui::Ui, foot: &str, bar: f32) {
        let ctx = ui.ctx().clone();
        let pal = theme::p();
        let rect = ui.max_rect();
        // the window has no transparency on Windows, so it is filled to its corners there
        let radius = if cfg!(target_os = "windows") { 0 } else { 10 };
        let corners = egui::CornerRadius::same(radius);
        ui.painter().rect_filled(rect, corners, pal.bg);
        let art = self.art.get_or_insert_with(|| {
            let img = image::load_from_memory(include_bytes!("../assets/splash-art.png")).expect("splash art").to_rgba8();
            ctx.load_texture("splash-art", egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()), egui::TextureOptions::LINEAR)
        });
        egui::Image::new((art.id(), rect.size())).corner_radius(corners).paint_at(ui, rect);
        let logo = self.logo.get_or_insert_with(|| {
            let px = (LOGO * 2.0) as u32;
            let img = image::load_from_memory(include_bytes!("../assets/icon-256.png")).expect("app icon").resize_exact(px, px, image::imageops::FilterType::Lanczos3).to_rgba8();
            ctx.load_texture("splash-logo", egui::ColorImage::from_rgba_unmultiplied([px as usize; 2], img.as_raw()), egui::TextureOptions::LINEAR)
        });
        let name = self.name.get_or_insert_with(|| {
            [("bastet", include_bytes!("../assets/wordmark-bastet.png").as_slice()), ("studio", include_bytes!("../assets/wordmark-studio.png").as_slice())].map(|(key, png)| {
                let img = image::load_from_memory(png).expect("the name's lettering").to_rgba8();
                ctx.load_texture(format!("splash-name-{key}"), egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()), egui::TextureOptions::LINEAR)
            })
        });
        // the logo on the left (its image has a tenth of clear space around it, which hangs out so
        // it lines up with the text), the name under it
        let left = rect.left() + MARGIN;
        let tile = egui::Rect::from_min_size(egui::pos2(left - LOGO * 0.1, rect.top() + 72.0), egui::vec2(LOGO, LOGO));
        egui::Image::new((logo.id(), tile.size())).paint_at(ui, tile);
        let p = ui.painter();
        // the name as on the website: the drawn lettering, its first word in the accent colour
        for (part, colour) in name.iter().zip([pal.accent, pal.text]) {
            let size = part.size_vec2() * (NAME_H / part.size_vec2().y);
            p.image(part.id(), egui::Rect::from_min_size(egui::pos2(left, tile.bottom() + 36.0 - NAME_H / 2.0), size), egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), colour);
        }
        p.text(egui::pos2(left, tile.bottom() + 66.0), egui::Align2::LEFT_TOP, DESCRIPTION, egui::FontId::proportional(15.0), pal.text_dim);
        p.text(egui::pos2(left, tile.bottom() + 122.0), egui::Align2::LEFT_CENTER, format!("Version {}", env!("CARGO_PKG_VERSION")), egui::FontId::proportional(12.0), pal.text_faint);
        p.text(egui::pos2(left, rect.bottom() - 26.0), egui::Align2::LEFT_CENTER, foot, egui::FontId::proportional(12.0), pal.text_faint);
        // the progress line runs along the bottom edge, inside the window's round corners
        let clip = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - BAR_H), egui::pos2(rect.left() + rect.width() * bar, rect.bottom()));
        p.with_clip_rect(clip).rect_filled(rect, corners, pal.accent);
        p.rect_stroke(rect, corners, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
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
        Splash { started: Instant::now(), rx, result: None, placed: false, look: Look::default(), bar: 0.0, over: false, parked: false }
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
        let shown = self.started.elapsed();
        // reading "You're offline" takes a moment longer
        let synced = self.result.is_some_and(|r| r != Sync::Offline || shown >= MIN_SHOWN * 2);
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        self.bar = self.bar.max(egui::lerp(self.bar..=progress(shown, synced), (dt * 12.0).min(1.0)));

        self.look.draw(ui, line(self.result), self.bar);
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
