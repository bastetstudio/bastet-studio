//! Reads the files attached to a message in the agent panel: an image is scaled down for Claude,
//! a video (or GIF) becomes a few stills. The file itself stays where it is.

use std::path::Path;

use sf_agent::Attachment;
use sf_project::tracks::{MediaItem, MediaKind};

/// Longest side of a picture sent to Claude, in pixels.
const MAX_SIDE: u32 = 1568;
/// Stills taken from a video, spread over its length.
const STILLS: usize = 6;

/// Whether the agent can be shown this file.
pub fn accepts(path: &Path) -> bool {
    matches!(MediaItem::kind_of(path), Some(MediaKind::Image | MediaKind::Video))
}

pub fn load(path: &Path) -> Result<Attachment, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !path.is_file() {
        return Err(format!("{name} is no longer there. Attach it again."));
    }
    let gif = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("gif"));
    let (about, images) = match MediaItem::kind_of(path) {
        Some(MediaKind::Image) if !gif => {
            let (jpg, w, h) = picture(path).map_err(|e| format!("{name} could not be read: {e}"))?;
            (format!("image \"{name}\" ({w}×{h})"), vec![jpg])
        }
        Some(MediaKind::Image | MediaKind::Video) => {
            let ms = sf_media::probe::probe(path).ok().and_then(|p| p.duration_ms()).unwrap_or(0.0);
            let n = if ms > 0.0 { STILLS } else { 1 };
            let times: Vec<f64> = (0..n).map(|i| ms * (i as f64 + 0.5) / n as f64).map(|t| if ms > 0.0 { t } else { 0.0 }).collect();
            let images = crate::host::stills(path, &times).map_err(|e| format!("{name} could not be read: {e}"))?;
            let at: Vec<String> = times.iter().map(|t| format!("{:.1}", t / 1000.0)).collect();
            (format!("video \"{name}\" ({:.1} s; stills at {} s follow)", ms / 1000.0, at.join(", ")), images)
        }
        _ => return Err(format!("{name} is not an image or a video.")),
    };
    Ok(Attachment { about, path: path.display().to_string(), images })
}

/// The picture as a JPEG no larger than [`MAX_SIDE`], on white where it is transparent, and its
/// own size.
fn picture(path: &Path) -> Result<(Vec<u8>, u32, u32), String> {
    use image::ImageDecoder;
    let read = || -> image::ImageResult<image::DynamicImage> {
        let mut decoder = image::ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
        let turned = decoder.orientation()?;
        let mut img = image::DynamicImage::from_decoder(decoder)?;
        img.apply_orientation(turned);
        Ok(img)
    };
    let img = read().map_err(|e| e.to_string())?;
    let (w, h) = (img.width(), img.height());
    let img = if w.max(h) > MAX_SIDE { img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle) } else { img };
    let mut flat = image::RgbaImage::from_pixel(img.width(), img.height(), image::Rgba([255; 4]));
    image::imageops::overlay(&mut flat, &img.to_rgba8(), 0, 0);
    Ok((jpeg(&image::DynamicImage::ImageRgba8(flat).to_rgb8())?, w, h))
}

pub(crate) fn jpeg(img: &image::RgbImage) -> Result<Vec<u8>, String> {
    let mut jpg = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 85).encode_image(img).map_err(|e| e.to_string())?;
    Ok(jpg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_image_is_scaled_and_keeps_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("card.png");
        image::RgbaImage::from_pixel(3000, 1500, image::Rgba([0, 0, 0, 0])).save(&path).unwrap();
        let a = load(&path).unwrap();
        assert_eq!(a.about, "image \"card.png\" (3000×1500)");
        assert_eq!(a.path, path.display().to_string());
        let seen = image::load_from_memory(&a.images[0]).unwrap().to_rgb8();
        assert_eq!(seen.dimensions(), (1568, 784));
        assert!(seen.get_pixel(5, 5).0.iter().all(|c| *c > 250), "transparent shows as white");
    }

    #[test]
    fn other_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.txt");
        std::fs::write(&path, "hi").unwrap();
        assert!(!accepts(&path));
        assert!(load(&path).is_err());
        assert!(load(&dir.path().join("gone.png")).unwrap_err().contains("no longer there"));
    }

    /// `cargo test -p sf-services sees_an_attached -- --ignored --nocapture` (a fraction of a credit)
    #[test]
    #[ignore = "calls the Bastet Studio agent function"]
    fn the_agent_sees_an_attached_image() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("example.png");
        image::RgbImage::from_fn(400, 200, |x, _| if x < 200 { image::Rgb([220, 20, 20]) } else { image::Rgb([20, 60, 220]) }).save(&path).unwrap();
        let device = sf_license::device_id().expect("a device id for this computer");
        let route = sf_agent::Route { url: format!("{}/functions/v1/agent", sf_license::SUPABASE_URL), anon_key: sf_license::SUPABASE_ANON_KEY.into(), device };
        let settings = sf_agent::Settings { model: "claude-haiku-5-5".into() };
        let mut chat = sf_agent::Conversation::default();
        chat.attach(&[load(&path).unwrap()]);
        let mut said = String::new();
        let mut ws = sf_agent::Workspace::new(sf_project::Project::new("Live"));
        sf_agent::run_turn(&route, &settings, chat, &mut ws, "Do not edit anything. Which two colours are in the attached image, and what is its file name?", "", &std::sync::atomic::AtomicBool::new(false), |e| {
            println!("{e:?}");
            if let sf_agent::Event::Text(t) = e {
                said.push_str(&t.to_lowercase());
            }
        });
        assert!(said.contains("red") && said.contains("blue") && said.contains("example.png"), "{said}");
    }
}
