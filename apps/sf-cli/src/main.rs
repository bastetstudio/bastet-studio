use std::io::Write;
use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use sf_engine::stage::OutputSize;
use sf_media::VideoCodec;
use sf_render::{Compositor, Gpu};
use sf_session::Session;

mod host;
mod mcp;
mod record;

#[derive(Parser)]
#[command(name = "bs", version, about = "Bastet Studio – open source screen recorder and editor")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum)]
enum Codec {
    H264,
    Hevc,
    Prores,
    Gif,
    Vp9,
}

impl From<Codec> for VideoCodec {
    fn from(c: Codec) -> Self {
        match c {
            Codec::H264 => VideoCodec::H264,
            Codec::Hevc => VideoCodec::Hevc,
            Codec::Prores => VideoCodec::ProRes4444,
            Codec::Gif => VideoCodec::Gif,
            Codec::Vp9 => VideoCodec::Vp9,
        }
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// Print a summary of a .screenforge or .screenstudio package (migrating old formats in memory)
    Inspect {
        path: PathBuf,
        /// Dump the (migrated) project.json
        #[arg(long)]
        json: bool,
    },
    /// Write QuickLook/Preview.png for a project (the recent-projects thumbnail)
    Preview { project: PathBuf },
    /// Render a single output frame to PNG
    Frame {
        path: PathBuf,
        /// Output time in milliseconds
        #[arg(long, default_value_t = 0.0)]
        at_ms: f64,
        #[arg(short, long, default_value = "frame.png")]
        out: PathBuf,
        #[arg(long, default_value_t = 1080)]
        height: u32,
    },
    /// Export the project to a video file. Without a license: MP4 (H.264) at up to 30 fps and 1080p
    Export {
        path: PathBuf,
        #[arg(short, long, default_value = "export.mp4")]
        out: PathBuf,
        #[arg(long, default_value_t = 60.0)]
        fps: f64,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, value_enum, default_value_t = Codec::H264)]
        codec: Codec,
        #[arg(long, default_value_t = 0.85)]
        quality: f64,
        #[arg(long)]
        no_audio: bool,
        /// Export only [start,end] ms of the output timeline
        #[arg(long, num_args = 2, value_names = ["START_MS", "END_MS"])]
        range: Option<Vec<f64>>,
    },
    /// Transcribe the microphone with Whisper (on device) and save the captions transcript.
    /// Downloads the model the first time.
    Transcribe {
        path: PathBuf,
        /// base | small
        #[arg(long, default_value = "base")]
        model: String,
        /// Language code (en, de, …); detected when omitted
        #[arg(long)]
        language: Option<String>,
        /// Names or jargon the model should expect
        #[arg(long)]
        prompt: Option<String>,
    },
    /// Write the captions for the edited timeline: SubRip (.srt), or WebVTT when the output
    /// ends in .vtt
    Srt {
        path: PathBuf,
        #[arg(short, long, default_value = "captions.srt")]
        out: PathBuf,
    },
    /// Print the chapters as a YouTube description lists them (`00:00 Intro`, edited-video
    /// times); what YouTube would object to goes to stderr
    Chapters { path: PathBuf },
    /// Re-save a package (useful to migrate v3 → v4 on disk). Writes project.json.bak first.
    Resave { path: PathBuf },
    /// Copy a .screenstudio package into a folder as a .screenforge package (the original is
    /// untouched), or download a public Loom video (a loom.com/share/… link) as a new project
    Import {
        path: PathBuf,
        /// Destination folder (default: ~/ScreenForge Projects)
        #[arg(long)]
        to: Option<PathBuf>,
    },
    /// Add another project to the end of a project and save it (the other one is only read).
    /// Like dropping a project on an open one in the app.
    Join { project: PathBuf, other: PathBuf },
    /// Start a project from a template (a video without a recording) and print its path.
    /// Without --spec it holds stand-in titles and cards to change in the app
    Template {
        /// feature-short, how-to-steps or announcement
        key: String,
        #[arg(long)]
        name: Option<String>,
        /// Projects folder (default ~/ScreenForge Projects)
        #[arg(long)]
        folder: Option<PathBuf>,
        /// A JSON file with the hook, beats and end card, as the MCP tool new_from_template takes them
        #[arg(long)]
        spec: Option<PathBuf>,
        /// Print `progress <done> <total>` lines while the project is made (for the app)
        #[arg(long)]
        progress: bool,
    },
    /// List presets in the presets folder (~/Documents/ScreenForge Presets)
    Presets {
        #[arg(long)]
        folder: Option<PathBuf>,
    },
    /// Save a project's configuration as a .screenforgepreset package
    PresetCreate { project: PathBuf, out: PathBuf },
    /// Apply a preset to a project (keeps the crop) and save it
    PresetApply { project: PathBuf, preset: PathBuf },
    /// Run an MCP server on stdin/stdout so an agent (Claude Code, Codex …) can record and
    /// edit projects: `claude mcp add screenforge -- bs mcp`
    Mcp,
    /// List the displays, windows and microphones that can be recorded, and the permissions
    Sources,
    /// Record the screen into a new project (press Enter to stop, or pass --seconds)
    Record {
        /// Display id (see `bs sources`); the main display by default
        #[arg(long)]
        display: Option<u32>,
        /// Window id, or a word of its title or app name: records that window, following it when it moves
        #[arg(long)]
        window: Option<String>,
        /// Microphone id or name, or "default"
        #[arg(long)]
        mic: Option<String>,
        #[arg(long)]
        system_audio: bool,
        /// Don't record clicks, keys and the cursor
        #[arg(long)]
        no_input: bool,
        /// Stop after this many seconds
        #[arg(long)]
        seconds: Option<f64>,
        #[arg(long)]
        name: Option<String>,
        /// Projects folder (default: ~/ScreenForge Projects)
        #[arg(long)]
        to: Option<PathBuf>,
        /// Don't add zooms around the clicks
        #[arg(long)]
        no_auto_zooms: bool,
    },
    /// License key tools (issuer side): keygen, sign, verify
    License {
        #[command(subcommand)]
        cmd: LicenseCmd,
    },
}

#[derive(Subcommand)]
enum LicenseCmd {
    /// Generate an issuer key pair (keep the secret in your payment backend)
    Keygen,
    /// Sign a key: --email, --plan lifetime|monthly, --days (monthly validity); secret from SF_LICENSE_SIGNING_KEY
    Sign {
        #[arg(long)]
        email: String,
        #[arg(long, default_value = "lifetime")]
        plan: String,
        #[arg(long, default_value_t = 31)]
        days: i64,
        /// Bind the key to a computer (its `sf_license::device_id` hash)
        #[arg(long)]
        device: Option<String>,
    },
    /// Verify a key against the embedded (or SF_LICENSE_PUBLIC_KEY) issuer key
    Verify { key: String },
}

fn main() -> Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).init();
    // models and prices as of the last sync
    sf_catalog::init();
    match Cli::parse().cmd {
        Cmd::Inspect { path, json } => inspect(&path, json),
        Cmd::Mcp => mcp::serve(),
        Cmd::Sources => {
            println!("{}", serde_json::to_string_pretty(&record::sources())?);
            Ok(())
        }
        Cmd::Record { display, window, mic, system_audio, no_input, seconds, name, to, no_auto_zooms } => {
            let req = record::Request { display, window, microphone: mic, system_audio, input: !no_input, name };
            let rec = record::Active::start(&req)?;
            match seconds {
                Some(s) => {
                    eprintln!("recording {} for {s} s", rec.what);
                    std::thread::sleep(std::time::Duration::from_secs_f64(s.max(0.5)));
                }
                None => {
                    eprintln!("recording {}; press Enter to stop", rec.what);
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line)?;
                }
            }
            let path = rec.finish(to.as_deref(), !no_auto_zooms)?;
            println!("{}", path.display());
            Ok(())
        }
        Cmd::Preview { project } => {
            sf_session::preview::write_quicklook_preview(&project)?;
            println!("wrote {}", project.join(sf_project::package::QUICKLOOK_PREVIEW).display());
            Ok(())
        }
        Cmd::Frame { path, at_ms, out, height } => frame(&path, at_ms, &out, height),
        Cmd::Export { path, out, fps, height, codec, quality, no_audio, range } => {
            let licensed = mcp::has_license();
            if !licensed && !matches!(codec, Codec::H264) {
                return Err(mcp::mp4_only());
            }
            let gpu = Gpu::headless()?;
            let mut session = Session::open(&path, gpu.clone())?;
            let mut comp = Compositor::new(gpu);
            let mut opts = sf_export::ExportOptions {
                output: out,
                fps,
                max_height: height,
                codec: codec.into(),
                quality,
                include_audio: !no_audio,
                range_ms: range.map(|r| (r[0], r[1])),
            };
            if !licensed {
                opts.limit_to_free(session.output_size(1920).width <= 1080);
                if opts.fps < fps || opts.max_height < height {
                    eprintln!("Without a license, export is at most 30 fps and 1080p. {}", mcp::upgrade_note());
                }
            }
            let started = std::time::Instant::now();
            let result = sf_export::export(&mut session, &mut comp, &opts, |p| {
                if p.frame % 30 == 0 || p.frame == p.total_frames {
                    eprint!("\r{:>6}/{} frames  {:5.1}s", p.frame, p.total_frames, started.elapsed().as_secs_f64());
                    let _ = std::io::stderr().flush();
                }
            })?;
            eprintln!("\nwrote {}", result.display());
            let txt = sf_export::chapters_txt_path(&result);
            let modified = |f: &std::path::Path| std::fs::metadata(f).and_then(|m| m.modified()).ok();
            if modified(&txt).zip(modified(&result)).is_some_and(|(t, v)| t >= v) {
                eprintln!("wrote {} (chapters for a YouTube description)", txt.display());
            }
            // title, description and tags from the template (the app asks Claude when AI is on)
            let details = sf_engine::details::template(&sf_export::details_input(&session, opts.range_ms));
            let dtxt = sf_export::details_txt_path(&result);
            std::fs::write(&dtxt, details.to_text())?;
            eprintln!("wrote {} (title, description and tags)", dtxt.display());
            Ok(())
        }
        Cmd::Presets { folder } => {
            let folder = folder.or_else(sf_project::Preset::default_folder).ok_or_else(|| anyhow::anyhow!("no presets folder"))?;
            for p in sf_project::Preset::list(&folder) {
                println!("{:<30} bg={} cursor={} radius={}  {}", p.name(), p.meta.project_config.styles.background.kind, p.meta.project_config.cursor.set.id, p.meta.project_config.styles.screen_border_radius, p.path.display());
            }
            Ok(())
        }
        Cmd::PresetCreate { project, out } => {
            let pkg = sf_project::ProjectPackage::open(&project)?;
            let name = out.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let assets = pkg.path.join("assets");
            sf_project::Preset::create(&out, &name, &pkg.project.config, assets.is_dir().then_some(assets.as_path()))?;
            println!("wrote {}", out.display());
            Ok(())
        }
        Cmd::PresetApply { project, preset } => {
            let mut pkg = sf_project::ProjectPackage::open(&project)?;
            let pr = sf_project::Preset::open(&preset)?;
            let dir = pkg.path.clone();
            pr.apply(&mut pkg.project, &dir)?;
            pkg.save()?;
            println!("applied {} to {}", pr.name(), project.display());
            Ok(())
        }
        Cmd::License { cmd } => {
            match cmd {
                LicenseCmd::Keygen => {
                    let (sk, pk) = sf_license::keygen();
                    println!("SF_LICENSE_SIGNING_KEY={sk}\nISSUER_PUBLIC_KEY_B64={pk}");
                }
                LicenseCmd::Sign { email, plan, days, device } => {
                    let sk = std::env::var("SF_LICENSE_SIGNING_KEY").map_err(|_| anyhow::anyhow!("set SF_LICENSE_SIGNING_KEY"))?;
                    let today = chrono::Utc::now().date_naive();
                    let payload = sf_license::Payload { email, expires: if plan == "lifetime" { None } else { Some(today + chrono::Duration::days(days)) }, plan, issued: today, device };
                    println!("{}", sf_license::sign(&sk, &payload)?);
                }
                LicenseCmd::Verify { key } => {
                    let pk = std::env::var("SF_LICENSE_PUBLIC_KEY").unwrap_or_else(|_| sf_license::ISSUER_PUBLIC_KEY_B64.to_string());
                    println!("{:?}", sf_license::verify_with(&key, &pk));
                }
            }
            Ok(())
        }
        Cmd::Transcribe { path, model, language, prompt } => {
            let model = sf_transcribe::Model::from_id(&model).ok_or_else(|| anyhow::anyhow!("unknown model {model:?} (base or small)"))?;
            let opts = sf_transcribe::Options { language, prompt };
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let files = sf_transcribe::transcribe_project(&path, model, &opts, cancel, |p| {
                match p {
                    sf_transcribe::Progress::Downloading { done, total } => eprint!("\rdownloading model {:>5.1} / {} MB", done as f64 / 1e6, total.map(|t| format!("{:.1}", t as f64 / 1e6)).unwrap_or_else(|| "?".into())),
                    sf_transcribe::Progress::Transcribing { session, sessions, percent } => eprint!("\rtranscribing session {}/{}: {percent:>3}%          ", session + 1, sessions),
                }
                let _ = std::io::stderr().flush();
            })?;
            eprintln!();
            for (f, words) in files {
                println!("wrote {} ({words} words)", f.display());
            }
            Ok(())
        }
        Cmd::Srt { path, out } => {
            let gpu = Gpu::headless()?;
            let session = Session::open(&path, gpu)?;
            if session.captions.is_empty() {
                anyhow::bail!("no transcript; run `bs transcribe` first");
            }
            let vtt = out.extension().is_some_and(|e| e.eq_ignore_ascii_case("vtt"));
            std::fs::write(&out, if vtt { session.captions_vtt() } else { session.captions_srt() })?;
            println!("wrote {}", out.display());
            Ok(())
        }
        Cmd::Chapters { path } => {
            let pkg = sf_project::ProjectPackage::open(&path)?;
            let scene = pkg.project.scenes.first().ok_or_else(|| anyhow::anyhow!("the project has no scene"))?;
            let timeline = sf_engine::timeline::Timeline::from_scene(scene);
            let yt = sf_engine::chapters::youtube(&sf_engine::chapters::placed(scene, &timeline), timeline.duration_ms());
            if !yt.text.is_empty() {
                println!("{}", yt.text);
            }
            for w in &yt.warnings {
                eprintln!("warning: {w}");
            }
            Ok(())
        }
        Cmd::Resave { path } => {
            let pkg = sf_project::ProjectPackage::open(&path)?;
            pkg.save()?;
            println!("saved {} (migrated: {})", path.display(), pkg.migrated);
            Ok(())
        }
        Cmd::Import { path, to } if sf_recording::loom::is_link(&path.to_string_lossy()) => {
            let folder = to.unwrap_or_else(sf_session::create::default_projects_folder);
            let dest = import_loom(&path.to_string_lossy(), &folder)?;
            println!("imported {} as {}", path.display(), dest.display());
            Ok(())
        }
        Cmd::Import { path, to } => {
            let folder = to.unwrap_or_else(sf_session::create::default_projects_folder);
            let dest = sf_project::package::import_screen_studio(&path, &folder)?;
            println!("imported {} as {}", path.display(), dest.display());
            Ok(())
        }
        Cmd::Template { key, name, folder, spec, progress } => {
            let spec = spec.map(|p| -> Result<serde_json::Value> { Ok(serde_json::from_str(&std::fs::read_to_string(&p)?)?) }).transpose()?;
            let report = move |done: u64, total: u64| {
                if progress {
                    use std::io::Write;
                    println!("progress {done} {total}");
                    let _ = std::io::stdout().flush();
                }
            };
            let path = mcp::from_template(&key, name.as_deref(), folder.as_deref(), spec, &report)?;
            println!("{}", path.display());
            Ok(())
        }
        Cmd::Join { project, other } => {
            sf_recording::merge::join_projects(&project, &other, |_| {}, &std::sync::atomic::AtomicBool::new(false))?;
            println!("added {} to the end of {}", other.display(), project.display());
            Ok(())
        }
    }
}

/// Download a Loom share link and make a project of it in `folder` (named after the video).
fn import_loom(link: &str, folder: &std::path::Path) -> Result<PathBuf> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let work = std::env::temp_dir().join(format!("sf-loom-{}-{}", std::process::id(), chrono::Local::now().format("%Y%m%d%H%M%S")));
    let result = (|| -> Result<PathBuf> {
        let file = sf_recording::loom::download(link, &work.join("download"), |f| {
            eprint!("\rdownloading {:5.1}%", f * 100.0);
            let _ = std::io::stderr().flush();
        }, &cancel)?;
        eprintln!();
        let name = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Loom video".into());
        let rec = work.join("recording");
        sf_recording::import::import_video(&file, &rec, |_| {}, &cancel)?;
        let opts = sf_session::create::CreateOptions { name, projects_folder: folder.to_path_buf(), default_config: None, create_automatic_zooms: false, markers_ms: vec![], device_mockup: false };
        Ok(sf_session::create::create_project_from_recording(&rec, opts)?.path)
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn inspect(path: &std::path::Path, json: bool) -> Result<()> {
    let pkg = sf_project::ProjectPackage::open(path)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&pkg.project)?);
        return Ok(());
    }
    let p = &pkg.project;
    println!("{}  ({})", p.name, p.id);
    println!("  format: v{}{}   writer: {}", p.version, if pkg.migrated { " (migrated from v3)" } else { "" }, pkg.meta.version);
    println!("  created: {}   saved: {}", p.created_at, p.last_saved_at.map(|d| d.to_string()).unwrap_or_else(|| "never".into()));
    let c = &p.config;
    println!("  output: aspect={} padding={} | background={} {} | cursor={} size={} | layout={}", c.output.aspect_ratio.label(), c.output.padding_ratio01, c.styles.background.kind, c.styles.background.system_name.as_deref().unwrap_or(&c.styles.background.color), c.cursor.set.id, c.cursor.size, c.default_layout.kind);
    for s in &p.scenes {
        let tl = sf_engine::timeline::Timeline::from_scene(s);
        println!("  scene '{}' [{}]  slices={} zooms={} layouts={} masks={} voiceovers={}  duration={:.1}s", s.name, s.kind, s.slices.len(), s.zooms.len(), s.layouts.len(), s.masks.len(), s.voice_overs.len(), tl.duration_ms() / 1000.0);
        for (i, sl) in s.slices.iter().enumerate() {
            println!("    #{i:<2} src {:>9.1} → {:>9.1} ms  speed ×{:<4}  vol {}  {}", sl.source_start_ms, sl.source_end_ms, 1.0 / sl.time_scale, sl.volume, if sl.hide_cursor { "hide-cursor" } else { "" });
        }
    }
    if let Some(r) = &pkg.recording {
        println!("  recording: polyrecorder {} state={} duration={:.1}s", r.polyrecorder_version.as_deref().unwrap_or("?"), r.state.as_deref().unwrap_or("?"), r.duration_ms() / 1000.0);
        for rec in &r.recorders {
            let files: Vec<String> = rec.sessions.iter().filter_map(|s| s.output_filename.clone().or(s.mouse_moves_filename.clone())).collect();
            println!("    {:<22} {:<12} sessions={} {}", rec.id, rec.kind, rec.sessions.len(), files.join(","));
        }
        if let Ok(src) = sf_session::SourceInfo::from_package(&pkg) {
            println!("  video: {}x{} @ {:.0}fps, {:.1}s, bounds {}x{} pt at ({},{})", src.native_width, src.native_height, src.fps, src.duration_ms / 1000.0, src.bounds.width, src.bounds.height, src.bounds.x, src.bounds.y);
        }
    }
    Ok(())
}

fn frame(path: &std::path::Path, at_ms: f64, out: &std::path::Path, height: u32) -> Result<()> {
    let gpu = Gpu::headless()?;
    let mut session = Session::open(path, gpu.clone())?;
    let mut comp = Compositor::new(gpu);
    let size: OutputSize = session.output_size(height);
    // warm the springs a little before the requested time so the frame looks like playback
    let fps = 60.0;
    let warm = (at_ms - 2000.0).max(0.0);
    let mut t = warm;
    while t < at_ms {
        session.frame_desc_at(t, size)?;
        t += 1000.0 / fps;
    }
    session.render(&mut comp, at_ms, size)?;
    let px = comp.read_pixels()?;
    image::save_buffer(out, &px, size.width, size.height, image::ColorType::Rgba8)?;
    println!("wrote {} ({}x{})", out.display(), size.width, size.height);
    Ok(())
}
