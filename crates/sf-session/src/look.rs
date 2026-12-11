//! The print-like treatment of an overlay image ([`ImageLook`]): the picture redrawn in two
//! colours, through a dot screen, with edges that fade out. Done once on the CPU when the image
//! loads; the result is an ordinary straight-alpha RGBA image.

use image::RgbaImage;
use sf_project::tracks::ImageLook;
use sf_render::Color;

/// Longest side a treated image is worked at: an overlay never needs more, and the dot size
/// stays the same whatever the photo's resolution.
const MAX_SIDE: u32 = 4096;

/// Interleaved gradient noise: a cheap threshold that scatters dots evenly, without the clumps
/// of white noise.
fn ign(x: f64, y: f64) -> f64 {
    (52.982_918_9 * (0.067_110_56 * x + 0.005_837_15 * y).fract()).fract()
}

/// A second, unrelated threshold (for the dissolve at the edges).
fn hash01(x: u32, y: u32) -> f64 {
    let mut h = x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ 0x9e37_79b9;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f64 / 65536.0
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `img` treated by `look`.
pub fn apply(img: &RgbaImage, look: &ImageLook) -> RgbaImage {
    let img = if img.width().max(img.height()) > MAX_SIDE {
        let k = MAX_SIDE as f64 / img.width().max(img.height()) as f64;
        image::imageops::resize(img, ((img.width() as f64 * k).round() as u32).max(1), ((img.height() as f64 * k).round() as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        img.clone()
    };
    let (w, h) = img.dimensions();
    let n = (w * h) as usize;

    // tones, stretched between the darkest and lightest few percent as `contrast` asks
    let mut lum = Vec::with_capacity(n);
    let mut hist = [0u32; 256];
    for p in img.pixels() {
        let [r, g, b, a] = p.0;
        let l = (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0;
        lum.push(l);
        if a > 0 {
            hist[(l * 255.0).round() as usize] += 1;
        }
    }
    let total: u32 = hist.iter().sum();
    let pct = |q: f64| {
        let mut acc = 0u32;
        for (i, c) in hist.iter().enumerate() {
            acc += c;
            if acc as f64 >= q * total as f64 {
                return i as f64 / 255.0;
            }
        }
        1.0
    };
    let k = look.contrast.clamp(0.0, 1.0);
    let (lo, hi) = (pct(0.02) * k, 1.0 - (1.0 - pct(0.98)) * k);
    let span = (hi - lo).max(1e-3);
    let cut = look.cutoff.clamp(0.0, 0.95);
    for l in lum.iter_mut() {
        let v = ((*l - lo) / span).clamp(0.0, 1.0);
        *l = if v < cut { 0.0 } else { (v - cut) / (1.0 - cut) };
    }

    // the dot screen: each cell is on or off by its mean tone
    let cell = ((look.dot01.clamp(0.0005, 0.05) * w.min(h) as f64).round() as u32).max(1);
    let (cw, ch) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut mean = vec![0.0f64; (cw * ch) as usize];
    let mut count = vec![0u32; (cw * ch) as usize];
    for y in 0..h {
        for x in 0..w {
            let c = ((y / cell) * cw + x / cell) as usize;
            mean[c] += lum[(y * w + x) as usize];
            count[c] += 1;
        }
    }
    for (m, c) in mean.iter_mut().zip(&count) {
        *m /= (*c).max(1) as f64;
    }

    let sides: Vec<&str> = if look.fade_sides.is_empty() { ImageLook::SIDES.to_vec() } else { look.fade_sides.iter().map(String::as_str).collect() };
    let fade = look.fade01.clamp(0.0, 0.5) * w.min(h) as f64;
    let dark = look.dark.as_deref().and_then(Color::from_hex);
    let light = Color::from_hex(&look.light).unwrap_or(Color::WHITE);
    let screen = look.screen.as_str();

    let mut out = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let (cx, cy) = (x / cell, y / cell);
            let m = mean[(cy * cw + cx) as usize];
            // how lit this pixel is, 0..1
            let t = match screen {
                "stipple" => (m > ign(cx as f64, cy as f64)) as u8 as f64,
                "dots" => {
                    // a round dot per cell, its area the cell's tone, edges anti-aliased
                    let r = cell as f64 * (m / std::f64::consts::PI).sqrt();
                    let (dx, dy) = (x as f64 + 0.5 - (cx as f64 + 0.5) * cell as f64, y as f64 + 0.5 - (cy as f64 + 0.5) * cell as f64);
                    (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
                }
                _ => lum[i],
            };
            // edge fade: dissolved cell by cell under a screen, smooth without one
            let mut keep = 1.0;
            if fade > 0.0 {
                let d = sides
                    .iter()
                    .map(|s| match *s {
                        "left" => x as f64,
                        "right" => (w - 1 - x) as f64,
                        "top" => y as f64,
                        _ => (h - 1 - y) as f64,
                    })
                    .fold(f64::MAX, f64::min);
                let f = smooth(d / fade);
                keep = if screen == "none" { f } else { (hash01(cx, cy) < f) as u8 as f64 };
            }
            let a0 = img.get_pixel(x, y).0[3] as f64 / 255.0;
            let (rgb, alpha) = match dark {
                Some(d) => ([d.r + (light.r - d.r) * t as f32, d.g + (light.g - d.g) * t as f32, d.b + (light.b - d.b) * t as f32], a0 * keep),
                None => ([light.r, light.g, light.b], a0 * keep * t),
            };
            let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            out.put_pixel(x, y, image::Rgba([to8(rgb[0]), to8(rgb[1]), to8(rgb[2]), (alpha.clamp(0.0, 1.0) * 255.0).round() as u8]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A left-to-right ramp from black to white.
    fn ramp(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, _| {
            let v = (x * 255 / (w - 1)) as u8;
            image::Rgba([v, v, v, 255])
        })
    }

    fn coverage(img: &RgbaImage, x0: u32, x1: u32) -> f64 {
        coverage_in(img, x0, x1, 0, img.height())
    }

    fn coverage_in(img: &RgbaImage, x0: u32, x1: u32, y0: u32, y1: u32) -> f64 {
        let (mut sum, mut n) = (0.0, 0.0);
        for y in y0..y1 {
            for x in x0..x1 {
                sum += img.get_pixel(x, y).0[3] as f64 / 255.0;
                n += 1.0;
            }
        }
        sum / n
    }

    #[test]
    fn see_through_shadows_leave_only_the_lit_parts() {
        let src = ramp(400, 200);
        for screen in ImageLook::SCREENS {
            let out = apply(&src, &ImageLook { screen: screen.into(), dot01: 0.02, ..ImageLook::default() });
            let (dark, mid, lit) = (coverage(&out, 0, 40), coverage(&out, 180, 220), coverage(&out, 360, 400));
            assert!(dark < 0.1 && lit > 0.85, "{screen}: dark {dark:.2} lit {lit:.2}");
            assert!((0.25..0.75).contains(&mid), "{screen}: the middle is half covered, got {mid:.2}");
            // drawn in the light colour
            let p = out.pixels().find(|p| p.0[3] == 255).unwrap();
            assert_eq!(&p.0[..3], &[0xc9, 0xc6, 0xff], "{screen}");
        }
    }

    #[test]
    fn a_dark_colour_keeps_it_opaque_and_screens_are_two_tone() {
        let out = apply(&ramp(300, 100), &ImageLook { dark: Some("#1b1c2e".into()), light: "#ffffff".into(), ..ImageLook::default() });
        assert!(out.pixels().all(|p| p.0[3] == 255));
        assert!(out.pixels().all(|p| p.0[..3] == [0x1b, 0x1c, 0x2e] || p.0[..3] == [255, 255, 255]), "stipple: only the two colours");
    }

    #[test]
    fn tones_under_the_cutoff_drop_out() {
        let src = ramp(400, 100);
        let out = apply(&src, &ImageLook { screen: "none".into(), contrast: 0.0, cutoff: 0.5, ..ImageLook::default() });
        assert_eq!(coverage(&out, 0, 190), 0.0, "the darker half is gone");
        assert!(coverage(&out, 390, 400) > 0.95, "the lightest stays");
    }

    #[test]
    fn edges_fade_only_on_the_asked_sides() {
        let white = RgbaImage::from_pixel(400, 400, image::Rgba([255, 255, 255, 255]));
        let out = apply(&white, &ImageLook { screen: "none".into(), fade01: 0.25, fade_sides: vec!["left".into()], ..ImageLook::default() });
        assert_eq!(out.get_pixel(0, 200).0[3], 0, "the left edge is clear");
        assert_eq!(out.get_pixel(399, 200).0[3], 255, "the right edge is not faded");
        assert_eq!(out.get_pixel(200, 0).0[3], 255, "nor the top");
        let stippled = apply(&white, &ImageLook { fade01: 0.25, ..ImageLook::default() });
        let (edge, inside) = (coverage_in(&stippled, 0, 20, 150, 250), coverage_in(&stippled, 150, 250, 150, 250));
        assert!(edge < 0.2 && inside > 0.95, "dissolves toward the edge: {edge:.2} vs {inside:.2}");
    }

    #[test]
    fn large_photos_are_worked_at_a_bounded_size() {
        let out = apply(&RgbaImage::from_pixel(8192, 1024, image::Rgba([128, 128, 128, 255])), &ImageLook::default());
        assert_eq!(out.dimensions(), (4096, 512));
    }
}
