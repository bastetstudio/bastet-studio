//! The projects screen in the main window: the recent projects and the templates as a grid of
//! cards, with buttons for a new project, opening one from disk and a new recording.

use std::path::PathBuf;

use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, RichText, Sense, Stroke, Ui};

use crate::app::Prefs;
use crate::picker::PickerAction;
use crate::theme;
use crate::widgets;

/// Cards are at least this wide and share what is left of the row.
const CARD_MIN_W: f32 = 200.0;
const CARD_GAP: f32 = 20.0;
/// Room for the name and the line under it, below a card's picture.
const CARD_TEXT_H: f32 = 44.0;
/// How long a notice stays up.
const STATUS_FOR: std::time::Duration = std::time::Duration::from_secs(4);

/// Cards per row and the width of each, in a row `width` wide.
fn grid(width: f32) -> (usize, f32) {
    let columns = ((width + CARD_GAP) / (CARD_MIN_W + CARD_GAP)).floor().max(1.0);
    (columns as usize, ((width - CARD_GAP * (columns - 1.0)) / columns).floor())
}

/// A card `width` wide: a 16:10 picture and the text under it.
fn card_size(width: f32) -> egui::Vec2 {
    vec2(width, (width / 1.6).round() + CARD_TEXT_H)
}

/// Thumbnails decoded on a background thread (the QuickLook previews are full-size PNGs).
/// A project whose preview is still being written (just saved in the editor) is decoded
/// again once the write finishes.
pub struct ThumbCache {
    tx: std::sync::mpsc::Sender<(PathBuf, egui::ColorImage)>,
    rx: std::sync::mpsc::Receiver<(PathBuf, egui::ColorImage)>,
    pub textures: std::collections::HashMap<PathBuf, egui::TextureHandle>,
    /// Projects whose preview is being written; reloaded when the write finishes.
    pub refreshing: Vec<PathBuf>,
    /// Decode threads still running.
    decoding: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl ThumbCache {
    pub fn start(paths: Vec<PathBuf>) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let refreshing = paths.iter().filter(|p| sf_session::preview::is_pending(p)).cloned().collect();
        let cache = ThumbCache { tx, rx, textures: Default::default(), refreshing, decoding: Default::default() };
        cache.decode(paths);
        cache
    }

    fn decode(&self, paths: Vec<PathBuf>) {
        let tx = self.tx.clone();
        let decoding = self.decoding.clone();
        decoding.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        std::thread::spawn(move || {
            for p in paths {
                let preview = p.join("QuickLook").join("Preview.png");
                let Ok(img) = image::open(&preview) else { continue };
                let thumb = img.thumbnail(352, 220).to_rgba8();
                let (w, h) = thumb.dimensions();
                let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &thumb);
                if tx.send((p, ci)).is_err() {
                    break;
                }
            }
            decoding.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        });
    }

    /// True while thumbnails are still decoding or previews are still being written.
    pub fn busy(&self) -> bool {
        self.decoding.load(std::sync::atomic::Ordering::SeqCst) > 0 || !self.refreshing.is_empty()
    }

    /// Upload any thumbnails that finished decoding, and reload those whose preview was rewritten.
    pub fn pump(&mut self, ctx: &egui::Context) {
        let (pending, done): (Vec<PathBuf>, Vec<PathBuf>) = std::mem::take(&mut self.refreshing).into_iter().partition(|p| sf_session::preview::is_pending(p));
        self.refreshing = pending;
        if !done.is_empty() {
            self.decode(done);
        }
        while let Ok((p, ci)) = self.rx.try_recv() {
            let name = format!("thumb:{}", p.display());
            self.textures.insert(p, ctx.load_texture(name, ci, egui::TextureOptions::LINEAR));
        }
    }
}

#[derive(Default)]
pub struct Projects {
    thumbs: Option<ThumbCache>,
    /// The templates are shown in place of the recent projects.
    show_templates: bool,
    /// The templates the user saved, read when they are first shown.
    yours: Option<Vec<sf_services::templates::UserTemplate>>,
    /// The templates' pictures, loaded when the templates are first shown.
    template_pictures: std::collections::HashMap<&'static str, egui::TextureHandle>,
    /// The pictures of the templates the user saved, by package path (`None`: it has none).
    user_pictures: std::collections::HashMap<PathBuf, Option<egui::TextureHandle>>,
    /// Short notice ("Moved … to the Trash") and when it was shown.
    status: Option<(String, std::time::Instant)>,
}

impl Projects {
    pub fn new(show_templates: bool) -> Self {
        Projects { show_templates, ..Default::default() }
    }

    /// Show a short notice under the header; it goes away on its own.
    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status = Some((msg.into(), std::time::Instant::now()));
    }

    /// Read the user's templates again (one was removed).
    pub fn reload_templates(&mut self) {
        self.yours = None;
    }

    pub fn ui(&mut self, ui: &mut Ui, prefs: &Prefs) -> Option<PickerAction> {
        let pal = theme::p();
        let thumbs = self.thumbs.get_or_insert_with(|| ThumbCache::start(prefs.recent.iter().filter(|p| p.exists()).cloned().collect()));
        thumbs.pump(ui.ctx());
        if thumbs.busy() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        let mut action = None;
        let rect = ui.max_rect();
        ui.painter().rect_filled(rect, 0.0, pal.bg);
        // the same title bar as the editor: what to do in the middle, quiet buttons on the right
        let bar = egui::Rect::from_min_size(rect.min, vec2(rect.width(), 56.0));
        let heading = if self.show_templates { "Choose a template" } else { "Choose a project" };
        ui.painter().text(bar.center(), Align2::CENTER_CENTER, heading, FontId::proportional(15.0), pal.text);
        let mut head = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(vec2(16.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if widgets::accent_button(&mut head, "New recording").on_hover_text("Back to the recording toolbar").clicked() {
            action = Some(PickerAction::ShowToolbar);
        }
        head.add_space(6.0);
        if widgets::icon_text_button(&mut head, Some(widgets::Icon::Plus), "New", false).on_hover_text("A new project from a screencast or video you already have").clicked() {
            action = Some(PickerAction::NewProject);
        }
        if widgets::icon_text_button(&mut head, Some(widgets::Icon::Folder), "Open", false).on_hover_text("Open a project, or import a Screen Studio project").clicked() {
            action = Some(PickerAction::OpenProjectDialog);
        }
        let theme = widgets::icon_text_button(&mut head, None, "Theme", true);
        egui::Popup::menu(&theme).align(egui::RectAlign::BOTTOM_END).show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(choice) = prefs.appearance.menu(ui) {
                action = Some(PickerAction::SetAppearance(choice));
            }
        });
        // and the list on a card, like the editor's sidebar
        let panel = egui::Rect::from_min_max(pos2(rect.left() + 12.0, bar.bottom()), pos2(rect.right() - 12.0, rect.bottom() - 12.0));
        widgets::card(ui.painter(), panel);
        let area = panel.shrink2(vec2(22.0, 16.0));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
        let ui = &mut ui;
        ui.horizontal(|ui| {
            // sized to its pills: the notice goes on the same line
            if let Some(i) = widgets::pills(ui, self.show_templates as usize, &["Recent", "Templates"]) {
                self.show_templates = i == 1;
            }
            if self.status.as_ref().is_some_and(|(_, at)| at.elapsed() >= STATUS_FOR) {
                self.status = None;
            }
            if let Some((s, at)) = &self.status {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(s).size(13.0).color(pal.text_dim)).truncate());
                ui.ctx().request_repaint_after(STATUS_FOR.saturating_sub(at.elapsed()));
            }
        });
        ui.add_space(8.0);
        // the cards' hover outline and the scroll bar sit in the margins
        let view = egui::Rect::from_min_max(pos2(area.left() - 8.0, ui.cursor().top()), pos2(panel.right() - 6.0, panel.bottom() - 1.0));
        let mut body = ui.new_child(egui::UiBuilder::new().max_rect(view).layout(egui::Layout::top_down(egui::Align::Min)));
        egui::ScrollArea::vertical().id_salt(("projects", self.show_templates)).auto_shrink([false, false]).show(&mut body, |ui| {
            egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 0, top: 8, bottom: 28 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(CARD_GAP, CARD_GAP);
                let (columns, width) = grid(area.width());
                if self.show_templates {
                    self.templates_ui(ui, columns, width, &mut action);
                } else {
                    self.recent_ui(ui, prefs, columns, width, &mut action);
                }
            });
        });
        action
    }

    fn recent_ui(&self, ui: &mut Ui, prefs: &Prefs, columns: usize, width: f32, action: &mut Option<PickerAction>) {
        let recent: Vec<&PathBuf> = prefs.recent.iter().filter(|p| p.exists()).collect();
        if recent.is_empty() {
            ui.label(RichText::new("No projects yet. Record something or open a project.").color(theme::p().text_dim));
            return;
        }
        for row in recent.chunks(columns) {
            ui.horizontal(|ui| {
                for path in row {
                    let tex = self.thumbs.as_ref().and_then(|t| t.textures.get(*path));
                    let refreshing = self.thumbs.as_ref().is_some_and(|t| t.refreshing.contains(path));
                    let (card, trash) = project_card(ui, path, tex, refreshing, width);
                    if trash {
                        *action = Some(PickerAction::RemoveProject(path.to_path_buf()));
                    } else if card.clicked() {
                        *action = Some(PickerAction::OpenProject(path.to_path_buf()));
                    }
                }
            });
        }
    }

    /// The templates the user saved come first, each with the picture its project had (the
    /// trash button moves one to the Trash), then the ones that come with the app.
    fn templates_ui(&mut self, ui: &mut Ui, columns: usize, width: f32, action: &mut Option<PickerAction>) {
        let yours = self.yours.get_or_insert_with(|| sf_services::templates::user_folder().map(|f| sf_services::templates::user_templates(&f)).unwrap_or_default());
        for row in yours.chunks(columns) {
            ui.horizontal(|ui| {
                for t in row {
                    let picture = self.user_pictures.entry(t.path.clone()).or_insert_with(|| {
                        let img = image::open(t.picture()).ok()?.thumbnail(528, 330).to_rgba8();
                        let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
                        Some(ui.ctx().load_texture(format!("user-template-{}", t.name), ci, egui::TextureOptions::LINEAR))
                    });
                    let (card, trash) = project_card(ui, &t.path, picture.as_ref(), false, width);
                    if trash {
                        *action = Some(PickerAction::RemoveTemplate(t.path.clone()));
                    } else if card.on_hover_text("Your template: a new project that starts as the one you saved").clicked() {
                        *action = Some(PickerAction::NewFromUserTemplate(t.path.clone()));
                    }
                }
            });
        }
        for row in sf_services::templates::TEMPLATES.chunks(columns) {
            ui.horizontal(|ui| {
                for t in row {
                    if !self.template_pictures.contains_key(t.key) {
                        if let Some(img) = template_picture(t.key).and_then(|png| image::load_from_memory(png).ok()).map(|i| i.to_rgba8()) {
                            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
                            self.template_pictures.insert(t.key, ui.ctx().load_texture(format!("template-{}", t.key), ci, egui::TextureOptions::LINEAR));
                        }
                    }
                    if template_card(ui, t, self.template_pictures.get(t.key), width).clicked() {
                        *action = Some(PickerAction::NewFromTemplate(t.key.to_string()));
                    }
                }
            });
        }
    }
}

/// Thumbnail card for a recent project (uses the package's QuickLook preview).
/// `refreshing`: a new preview is being written (the project was just saved); a spinner sits
/// over the old one. Returns the card response and whether its trash button was clicked.
fn project_card(ui: &mut Ui, path: &std::path::Path, tex: Option<&egui::TextureHandle>, refreshing: bool, width: f32) -> (egui::Response, bool) {
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let size = card_size(width);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let thumb = egui::Rect::from_min_size(rect.min, vec2(size.x, size.y - CARD_TEXT_H));
    // trash button in the thumbnail's top-right corner, only while the card is hovered
    let trash_rect = egui::Rect::from_min_size(pos2(thumb.right() - 30.0, thumb.top() + 6.0), vec2(24.0, 24.0));
    let trash = ui.interact(trash_rect, resp.id.with("trash"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let card_hovered = resp.hovered() || trash.hovered();
    let p = ui.painter();
    if card_hovered {
        p.rect_filled(rect.expand(4.0), CornerRadius::same(12), theme::glass_alpha(14));
    }
    let mut drawn = false;
    if let Some(texture) = tex {
        {
            let (w, h) = (texture.size()[0] as f32, texture.size()[1] as f32);
            let target = thumb.width() / thumb.height();
            // a vertical video is shown whole, standing in the middle of the card: filling the
            // card would show only a band across its middle
            if w / h < 0.9 {
                p.rect_filled(thumb, CornerRadius::same(8), theme::p().thumb_empty);
                let tall = egui::Rect::from_center_size(thumb.center(), vec2(thumb.height() * w / h, thumb.height()));
                let mut mesh = egui::Mesh::with_texture(texture.id());
                mesh.add_rect_with_uv(tall, egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                p.add(egui::Shape::mesh(mesh));
                drawn = true;
            }
            let uv = if w / h > target {
                let f = (h * target) / w;
                egui::Rect::from_min_max(pos2((1.0 - f) / 2.0, 0.0), pos2((1.0 + f) / 2.0, 1.0))
            } else {
                let f = (w / target) / h;
                egui::Rect::from_min_max(pos2(0.0, (1.0 - f) / 2.0), pos2(1.0, (1.0 + f) / 2.0))
            };
            if !drawn {
                let mut mesh = egui::Mesh::with_texture(texture.id());
                mesh.add_rect_with_uv(thumb, uv, Color32::WHITE);
                p.add(egui::Shape::mesh(mesh));
                drawn = true;
            }
        }
    }
    if !drawn {
        p.rect_filled(thumb, CornerRadius::same(8), theme::p().thumb_empty);
        p.text(thumb.center(), Align2::CENTER_CENTER, if path.join("QuickLook/Preview.png").is_file() { "Loading…" } else { "No preview" }, FontId::proportional(12.0), theme::p().text_dim);
    }
    p.rect_stroke(thumb, 8.0, Stroke::new(3.0, theme::p().card), egui::StrokeKind::Outside);
    if refreshing && drawn {
        let badge = egui::Rect::from_min_size(pos2(thumb.left() + 6.0, thumb.bottom() - 30.0), vec2(24.0, 24.0));
        p.rect_filled(badge, CornerRadius::same(2), theme::p().glass_solid);
        egui::Spinner::new().size(14.0).color(theme::p().text_dim).paint_at(ui, badge.shrink(5.0));
    }
    if card_hovered {
        p.rect_filled(trash_rect, CornerRadius::same(2), if trash.hovered() { theme::p().danger } else { theme::p().glass_solid });
        widgets::paint_icon(p, trash_rect.shrink(5.0), widgets::Icon::Trash, if trash.hovered() { Color32::WHITE } else { theme::p().on_glass });
    }
    let mut job = egui::text::LayoutJob::simple_singleline(name, FontId::proportional(13.0), theme::p().text);
    job.wrap = egui::text::TextWrapping { max_width: size.x, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = p.layout_job(job);
    p.galley(pos2(rect.left(), thumb.bottom() + 8.0), galley, theme::p().text);
    let modified = std::fs::metadata(path.join("project.json")).and_then(|m| m.modified()).ok().map(|t| {
        let secs = std::time::SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
        if secs < 3600 { format!("{} min ago", secs / 60) } else if secs < 86400 { format!("{} h ago", secs / 3600) } else { format!("{} d ago", secs / 86400) }
    });
    if let Some(m) = modified {
        p.text(pos2(rect.left(), rect.bottom() - 6.0), Align2::LEFT_BOTTOM, m, FontId::proportional(11.0), theme::p().text_dim);
    }
    let trash_clicked = trash.clicked();
    let _ = trash.on_hover_text("Move to Trash");
    (resp.on_hover_cursor(egui::CursorIcon::PointingHand), trash_clicked)
}

/// A colour a template gives as `#rrggbb` (its own artwork, not the app's palette).
fn template_color(hex: &str, alpha: u8) -> Color32 {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    Color32::from_rgba_unmultiplied((v >> 16) as u8, (v >> 8) as u8, v as u8, alpha)
}

/// The picture of template `key` for the Templates view: its first beat, rendered from a
/// project made with the template (scripts/gen-template-previews.sh writes them).
fn template_picture(key: &str) -> Option<&'static [u8]> {
    Some(match key {
        "feature-short" => include_bytes!("../assets/templates/feature-short.png"),
        "how-to-steps" => include_bytes!("../assets/templates/how-to-steps.png"),
        "announcement" => include_bytes!("../assets/templates/announcement.png"),
        "top-three" => include_bytes!("../assets/templates/top-three.png"),
        "quick-tip" => include_bytes!("../assets/templates/quick-tip.png"),
        "did-you-know" => include_bytes!("../assets/templates/did-you-know.png"),
        "before-after" => include_bytes!("../assets/templates/before-after.png"),
        "testimonial" => include_bytes!("../assets/templates/testimonial.png"),
        "sale" => include_bytes!("../assets/templates/sale.png"),
        _ => return None,
    })
}

/// A template: its picture (or, without one, a sketch of its look: background,
/// glows, a headline and a card), its name and a line under it. The size of a project card.
fn template_card(ui: &mut Ui, t: &sf_services::templates::Template, picture: Option<&egui::TextureHandle>, width: f32) -> egui::Response {
    let size = card_size(width);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let thumb = egui::Rect::from_min_size(rect.min, vec2(size.x, size.y - CARD_TEXT_H));
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect.expand(4.0), CornerRadius::same(12), theme::glass_alpha(14));
    }
    p.rect_filled(thumb, CornerRadius::same(8), template_color(t.base, 255));
    if let Some(texture) = picture {
        // the picture has the thumbnail's proportions
        let mut mesh = egui::Mesh::with_texture(texture.id());
        mesh.add_rect_with_uv(thumb, egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        p.add(egui::Shape::mesh(mesh));
        p.rect_stroke(thumb, 8.0, Stroke::new(3.0, theme::p().card), egui::StrokeKind::Outside);
        // the words sit a little in from the picture's edge, with air between the two lines
        p.text(pos2(rect.left() + 2.0, thumb.bottom() + 9.0), Align2::LEFT_TOP, t.label, FontId::proportional(13.0), theme::p().text);
        p.text(pos2(rect.left() + 2.0, rect.bottom() - 4.0), Align2::LEFT_BOTTOM, "No recording needed", FontId::proportional(11.0), theme::p().text_dim);
        return resp.on_hover_text(t.about);
    }
    let art = p.with_clip_rect(thumb);
    // the glows, as a few rings fading out
    for (color, x, y, r) in t.glows {
        let c = pos2(thumb.left() + x as f32 * thumb.width(), thumb.top() + y as f32 * thumb.height());
        for step in 1..=6 {
            art.circle_filled(c, r as f32 * thumb.height() * step as f32 / 6.0, template_color(color, 14));
        }
    }
    // a headline in two lines and a card under it, as the template lays a beat out
    let cx = thumb.center().x;
    art.rect_filled(egui::Rect::from_center_size(pos2(cx, thumb.top() + 22.0), vec2(70.0, 7.0)), CornerRadius::same(2), template_color(sf_services::templates::TEXT, 235));
    art.rect_filled(egui::Rect::from_center_size(pos2(cx, thumb.top() + 34.0), vec2(92.0, 7.0)), CornerRadius::same(2), template_color(t.accent, 255));
    let card = egui::Rect::from_center_size(pos2(cx, thumb.top() + 74.0), vec2(96.0, 50.0));
    art.rect_filled(card, CornerRadius::same(5), template_color(t.panel, 245));
    for row in 0..3 {
        let y = card.top() + 12.0 + row as f32 * 13.0;
        art.circle_filled(pos2(card.left() + 12.0, y), 3.5, template_color(t.accent, 255));
        art.rect_filled(egui::Rect::from_min_size(pos2(card.left() + 21.0, y - 2.5), vec2(58.0 - row as f32 * 9.0, 5.0)), CornerRadius::same(2), template_color(sf_services::templates::TEXT, 150));
    }
    p.rect_stroke(thumb, 8.0, Stroke::new(3.0, theme::p().card), egui::StrokeKind::Outside);
    p.text(pos2(rect.left(), thumb.bottom() + 8.0), Align2::LEFT_TOP, t.label, FontId::proportional(13.0), theme::p().text);
    p.text(pos2(rect.left(), rect.bottom() - 6.0), Align2::LEFT_BOTTOM, "No recording needed", FontId::proportional(11.0), theme::p().text_dim);
    resp.on_hover_text(t.about)
}

#[cfg(test)]
mod tests {
    #[test]
    fn cards_fill_the_row() {
        for width in [120.0, 500.0, 960.0, 1360.0, 2480.0] {
            let (columns, card) = super::grid(width);
            let used = columns as f32 * card + (columns - 1) as f32 * super::CARD_GAP;
            assert!(used <= width && width - used < columns as f32 + 1.0, "{width}: {columns} of {card}");
            assert!(columns == 1 || card >= super::CARD_MIN_W, "{width}: {columns} of {card}");
        }
    }

    #[test]
    fn every_template_has_its_picture() {
        for t in &sf_services::templates::TEMPLATES {
            let png = super::template_picture(t.key).unwrap_or_else(|| panic!("no picture for {}: run scripts/gen-template-previews.sh and add it to template_picture", t.key));
            let img = image::load_from_memory(png).unwrap();
            assert_eq!((img.width(), img.height()), (528, 330), "{}", t.key);
        }
    }
}
