//! Vector artwork written as SVG (a card or an illustration an agent draws, a template's
//! background) drawn to a PNG, so it can be shown over the video like any other image.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use resvg::{tiny_skia, usvg};
use sf_project::tracks::MediaItem;

/// The most SVG text taken (an illustration is a few KB).
pub const MAX_BYTES: usize = 400_000;

/// The fonts the app ships (the ones titles use), each one weight cut into script subsets.
const OWN_FONTS: [&[u8]; 13] = [
    include_bytes!("../../sf-render/fonts/Inter-SemiBold-latin.ttf"),
    include_bytes!("../../sf-render/fonts/Inter-SemiBold-latin-ext.ttf"),
    include_bytes!("../../sf-render/fonts/Inter-SemiBold-cyrillic.ttf"),
    include_bytes!("../../sf-render/fonts/Inter-SemiBold-symbols.ttf"),
    include_bytes!("../../sf-render/fonts/Montserrat-ExtraBold-latin.ttf"),
    include_bytes!("../../sf-render/fonts/Montserrat-ExtraBold-latin-ext.ttf"),
    include_bytes!("../../sf-render/fonts/Montserrat-ExtraBold-cyrillic.ttf"),
    include_bytes!("../../sf-render/fonts/JetBrainsMono-SemiBold-latin.ttf"),
    include_bytes!("../../sf-render/fonts/JetBrainsMono-SemiBold-latin-ext.ttf"),
    include_bytes!("../../sf-render/fonts/JetBrainsMono-SemiBold-cyrillic.ttf"),
    include_bytes!("../../sf-render/fonts/SourceSerif4-SemiBold-latin.ttf"),
    include_bytes!("../../sf-render/fonts/SourceSerif4-SemiBold-latin-ext.ttf"),
    include_bytes!("../../sf-render/fonts/SourceSerif4-SemiBold-cyrillic.ttf"),
];

/// The plain family name an SVG asks for, by the start of a bundled face's own name.
const OWN_FAMILIES: [(&str, &str); 4] = [("Montserrat", "Montserrat"), ("Inter", "Inter"), ("JetBrains Mono", "JetBrains Mono"), ("Source Serif 4", "Source Serif 4")];

/// System fonts plus the app's own Inter, Montserrat, JetBrains Mono and Source Serif 4, so text
/// in a card looks the same on every computer when it names one of them (or sans-serif,
/// monospace or serif, which are these).
fn fonts() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        for data in OWN_FONTS {
            db.load_font_data(data.to_vec());
        }
        // the bundled subsets are one weight each and some carry odd names ("Montserrat Thin",
        // an instance of the variable font; "Inter SemiBold"): offer each under its plain name
        // at every weight an SVG is likely to ask for, so a card never falls back to a serif
        let own: Vec<(usvg::fontdb::FaceInfo, &str)> = db
            .faces()
            .filter_map(|f| {
                let family = OWN_FAMILIES.iter().find(|(prefix, _)| f.families.iter().any(|(n, _)| n.starts_with(prefix)))?.1;
                Some((f.clone(), family))
            })
            .collect();
        for (face, family) in own {
            for weight in [400, 500, 600, 700, 800, 900] {
                let mut alias = face.clone();
                alias.families = vec![(family.to_string(), usvg::fontdb::Language::English_UnitedStates)];
                alias.weight = usvg::fontdb::Weight(weight);
                alias.style = usvg::fontdb::Style::Normal;
                db.push_face_info(alias);
            }
        }
        db.set_sans_serif_family("Inter");
        db.set_monospace_family("JetBrains Mono");
        db.set_serif_family("Source Serif 4");
        Arc::new(db)
    })
    .clone()
}

/// Draw `svg` to a PNG whose longer side is `side` pixels (its own size when that is larger,
/// up to 4096). Returns the PNG and its size.
pub fn render(svg: &str, side: u32) -> Result<(Vec<u8>, u32, u32), String> {
    if svg.len() > MAX_BYTES {
        return Err(format!("the SVG is too large ({} KB; at most {} KB)", svg.len() / 1000, MAX_BYTES / 1000));
    }
    let opt = usvg::Options { fontdb: fonts(), font_family: "Inter".into(), ..usvg::Options::default() };
    let tree = usvg::Tree::from_str(svg, &opt).map_err(|e| format!("that is not SVG that can be drawn: {e}"))?;
    let (w, h) = (tree.size().width() as f64, tree.size().height() as f64);
    if w < 1.0 || h < 1.0 {
        return Err("the SVG has no size: give it a viewBox or a width and height".into());
    }
    let scale = (side as f64 / w.max(h)).max(1.0).min(4096.0 / w.max(h));
    let (pw, ph) = ((w * scale).round().max(1.0) as u32, (h * scale).round().max(1.0) as u32);
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or("the SVG is too large to draw")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale as f32, scale as f32), &mut pixmap.as_mut());
    let png = pixmap.encode_png().map_err(|e| format!("could not write the image: {e}"))?;
    Ok((png, pw, ph))
}

/// Draw `svg` and add it to the project's media as an image, for an overlay.
pub fn import(package: &Path, svg: &str) -> Result<MediaItem, String> {
    let (png, _, _) = render(svg, 1600)?;
    // named by what it shows, so the same artwork is one file
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in svg.as_bytes() {
        hash = (hash ^ *b as u64).wrapping_mul(0x100000001b3);
    }
    let tmp = std::env::temp_dir().join(format!("card-{:08x}.png", hash as u32));
    std::fs::write(&tmp, png).map_err(|e| format!("could not write the image: {e}"))?;
    let item = crate::media::import(package, &tmp);
    let _ = std::fs::remove_file(&tmp);
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_is_drawn_at_the_asked_size_with_its_transparency() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100"><rect x="0" y="0" width="100" height="100" fill="#ff0000"/><text x="110" y="60" font-family="Inter" font-size="30" fill="#ffffff">Hi</text></svg>"##;
        let (png, w, h) = render(svg, 800).unwrap();
        assert_eq!((w, h), (800, 400));
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(img.get_pixel(100, 200).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(790, 390).0[3], 0, "nothing drawn there: transparent");
        // the text drew something in the right half
        assert!((400..800).any(|x| (150..300).any(|y| img.get_pixel(x, y).0[3] > 0)));
        assert!(render("<svg", 100).is_err());
        assert!(render("not svg at all", 100).is_err());
    }

    #[test]
    fn the_apps_own_fonts_are_found_by_their_plain_names() {
        let db = fonts();
        for (family, generic) in [("Inter", "sans-serif"), ("Montserrat", ""), ("JetBrains Mono", "monospace"), ("Source Serif 4", "serif")] {
            let find = |f: usvg::fontdb::Family| db.query(&usvg::fontdb::Query { families: &[f], weight: usvg::fontdb::Weight(400), ..Default::default() });
            let id = find(usvg::fontdb::Family::Name(family)).unwrap_or_else(|| panic!("{family} is not found"));
            let face = db.face(id).unwrap();
            assert!(face.families.iter().any(|(n, _)| n.starts_with(family)), "{family}: got {:?}", face.families);
            let generic = match generic {
                "sans-serif" => usvg::fontdb::Family::SansSerif,
                "monospace" => usvg::fontdb::Family::Monospace,
                "serif" => usvg::fontdb::Family::Serif,
                _ => continue,
            };
            let g = db.face(find(generic).unwrap()).unwrap();
            assert!(g.families.iter().any(|(n, _)| n.starts_with(family)), "{generic:?} should be {family}: got {:?}", g.families);
        }
        // a mono label draws: something in the image, and wider than the same text in a
        // proportional font would make it look the same only by chance
        let mono = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 60"><text x="0" y="40" font-family="JetBrains Mono" font-size="30" fill="#fff">iiii</text></svg>"##;
        let (png, _, _) = render(mono, 400).unwrap();
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        let right = (0..400).rev().find(|&x| (0..60).any(|y| img.get_pixel(x, y).0[3] > 0)).unwrap();
        assert!(right > 60, "four monospace i's are about 4 × 18 px wide, got {right}");
    }
}
