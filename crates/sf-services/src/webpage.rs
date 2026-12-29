//! A web page as the agent sees it: the browser on this computer (Chrome, Edge, Brave or
//! Chromium) opens it without a window and with an empty profile, so none of the user's logins
//! or cookies are involved, and takes a picture.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use image::RgbImage;
use sf_agent::host::Webpage;

const WIDTH: u32 = 1440;
/// One screenful; the page is shown as up to three of them.
const SCREEN: u32 = 900;
const SCREENS: u32 = 3;
const TIMEOUT: Duration = Duration::from_secs(40);

fn browser() -> Option<PathBuf> {
    let mut places: Vec<PathBuf> = vec![];
    if cfg!(target_os = "macos") {
        for app in ["Google Chrome", "Microsoft Edge", "Brave Browser", "Chromium"] {
            let inside = format!("Applications/{app}.app/Contents/MacOS/{app}");
            places.push(Path::new("/").join(&inside));
            places.extend(std::env::var_os("HOME").map(|h| Path::new(&h).join(&inside)));
        }
    } else if cfg!(target_os = "windows") {
        for root in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"].iter().filter_map(std::env::var_os) {
            for exe in ["Google/Chrome/Application/chrome.exe", "Microsoft/Edge/Application/msedge.exe", "BraveSoftware/Brave-Browser/Application/brave.exe"] {
                places.push(Path::new(&root).join(exe));
            }
        }
    } else {
        for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
            for exe in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "brave-browser"] {
                places.push(dir.join(exe));
            }
        }
    }
    places.into_iter().find(|p| p.is_file())
}

/// Take pictures of `url` (http or https).
pub fn view(url: &str) -> Result<Webpage, String> {
    let browser = browser().ok_or("no browser to open it with was found on this computer (Chrome, Edge, Brave or Chromium); ask the user to attach a screenshot of the page")?;
    let dir = std::env::temp_dir().join("bastet-studio");
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%3f").to_string();
    let (profile, shot) = (dir.join(format!("browser-{stamp}")), dir.join(format!("page-{stamp}-whole.png")));
    std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
    let taken = capture(&browser, url, &profile, &shot);
    let _ = std::fs::remove_dir_all(&profile);
    let whole = taken.and_then(|()| image::open(&shot).map_err(|_| "the page could not be opened".to_string()));
    let _ = std::fs::remove_file(&shot);
    let whole = whole?.to_rgb8();
    // the first screenful is kept as a file, to be put in the video
    let path = dir.join(format!("page-{stamp}.png"));
    let screens = screens(&whole);
    screens[0].save(&path).map_err(|e| e.to_string())?;
    Ok(Webpage { path: path.display().to_string(), colors: colors(&whole), images: screens.iter().map(crate::attach::jpeg).collect::<Result<_, _>>()? })
}

fn capture(browser: &Path, url: &str, profile: &Path, shot: &Path) -> Result<(), String> {
    let mut cmd = std::process::Command::new(browser);
    sf_recording::ffmpeg::hide_console(&mut cmd);
    let mut child = cmd
        .args(["--headless=new", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--hide-scrollbars", "--mute-audio"])
        // time for scripts to draw the page
        .arg("--virtual-time-budget=8000")
        .arg(format!("--window-size={WIDTH},{}", SCREEN * SCREENS))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--screenshot={}", shot.display()))
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("the browser did not start: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) if started.elapsed() < TIMEOUT => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("the page took too long to open".into());
            }
        }
    }
}

/// The page cut into screenfuls, without the empty ones after its end.
fn screens(whole: &RgbImage) -> Vec<RgbImage> {
    let mut out: Vec<RgbImage> = (0..whole.height().div_ceil(SCREEN)).map(|i| image::imageops::crop_imm(whole, 0, i * SCREEN, whole.width(), SCREEN.min(whole.height() - i * SCREEN)).to_image()).collect();
    while out.len() > 1 && out.last().is_some_and(|s| s.pixels().all(|p| p == s.get_pixel(0, 0))) {
        out.pop();
    }
    out
}

/// The page's main colours, most used first, then its vivid ones (buttons, a brand's accent).
fn colors(page: &RgbImage) -> Vec<String> {
    let mut count = std::collections::HashMap::<[u8; 3], u32>::new();
    for p in page.pixels().step_by(3) {
        *count.entry(p.0).or_default() += 1;
    }
    let mut all: Vec<([u8; 3], u32)> = count.into_iter().collect();
    all.sort_by_key(|(c, n)| (std::cmp::Reverse(*n), *c));
    let near = |a: [u8; 3], b: [u8; 3]| (0..3).all(|i| a[i].abs_diff(b[i]) < 20);
    let vivid = |c: [u8; 3]| c.iter().max().unwrap() - c.iter().min().unwrap() > 90;
    let mut out: Vec<[u8; 3]> = vec![];
    for (limit, wanted) in [(5, false), (8, true)] {
        for (c, _) in all.iter().filter(|(c, _)| !wanted || vivid(*c)) {
            if out.len() >= limit {
                break;
            }
            if !out.iter().any(|o| near(*o, *c)) {
                out.push(*c);
            }
        }
    }
    out.iter().map(|c| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn a_page_is_cut_at_its_end_and_its_accent_is_found() {
        let page = RgbImage::from_fn(WIDTH, SCREEN * 3, |x, y| if y > 1000 && y < 1040 && x < 100 { Rgb([255, 138, 92]) } else { Rgb([20, 20, 28]) });
        assert_eq!(screens(&page).len(), 2);
        assert_eq!(colors(&page), ["#14141c", "#ff8a5c"]);
    }

    /// `cargo test -p sf-services opens_a_page -- --ignored --nocapture`
    #[test]
    #[ignore = "opens a web page in this computer's browser"]
    fn opens_a_page() {
        let p = view("https://bastet.studio/").unwrap();
        println!("{} {:?} {}", p.path, p.colors, p.images.len());
        assert!(!p.images.is_empty() && Path::new(&p.path).is_file());
    }
}
