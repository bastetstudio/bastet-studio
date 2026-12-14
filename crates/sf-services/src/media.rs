//! Images and videos shown over the recording: copying them into a project.

use sf_project::tracks::{self, MediaItem, MediaKind};

/// Copy an image or video into the project's media folder, a video with its length (the
/// tool rail and the agent).
pub fn import(package: &std::path::Path, path: &std::path::Path) -> Result<MediaItem, String> {
    match MediaItem::kind_of(path) {
        Some(MediaKind::Image) | Some(MediaKind::Video) => {}
        _ => return Err(format!("{} is not an image or a video", path.display())),
    }
    let probe = (MediaItem::kind_of(path) == Some(MediaKind::Video)).then(|| sf_media::probe::probe(path)).transpose().map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let duration = probe.as_ref().and_then(|p| p.duration_ms());
    let has_audio = probe.as_ref().is_some_and(|p| p.audio().is_some());
    let mut item = tracks::import_media(package, path, duration, has_audio).map_err(|e| format!("could not add {}: {e}", path.display()))?;
    item.alpha = item.kind == MediaKind::Image && has_transparency(path);
    Ok(item)
}

/// Whether an image has see-through pixels (a drawn card, a cut-out, a logo), so it is shown
/// without the box a photo gets.
fn has_transparency(path: &std::path::Path) -> bool {
    let Ok(img) = image::open(path) else { return false };
    img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p.0[3] < 250)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_with_see_through_pixels_are_marked() {
        let dir = tempfile::tempdir().unwrap();
        let pkg = dir.path().join("p.screenforge");
        std::fs::create_dir_all(&pkg).unwrap();
        let (clear, solid) = (dir.path().join("clear.png"), dir.path().join("solid.png"));
        let mut img = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
        img.save(&solid).unwrap();
        img.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        img.save(&clear).unwrap();
        assert!(import(&pkg, &clear).unwrap().alpha);
        assert!(!import(&pkg, &solid).unwrap().alpha);
    }
}
