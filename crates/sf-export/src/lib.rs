//! Export loop: output time → `FrameDesc` → GPU → readback → encoder, plus audio mixing.

use std::path::PathBuf;

use anyhow::Result;
use sf_media::{AudioMixInput, VideoCodec, VideoWriter, VideoWriterOptions};
use sf_render::Compositor;
use sf_session::Session;

#[derive(Debug, Clone)]
pub struct ExportOptions {
    pub output: PathBuf,
    pub fps: f64,
    /// Output height cap: 720, 1080, 1440, 2160 …
    pub max_height: u32,
    pub codec: VideoCodec,
    pub quality: f64,
    pub include_audio: bool,
    /// Optional output-time range (ms).
    pub range_ms: Option<(f64, f64)>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        ExportOptions { output: "export.mp4".into(), fps: 60.0, max_height: 1080, codec: VideoCodec::H264, quality: 0.85, include_audio: true, range_ms: None }
    }
}

/// Exports without a license: as many as wanted, as MP4 (H.264) at up to this frame rate and
/// [`FREE_HEIGHT`]. A license adds the other frame rates, 4K, GIF, HEVC, ProRes and WebM.
pub const FREE_FPS: f64 = 30.0;
/// The tallest free export (1080p); a vertical video may be 1080 px wide instead.
pub const FREE_HEIGHT: u32 = 1080;

impl ExportOptions {
    /// Bring the settings within what is free. `vertical`: the video is 9:16 or narrower, so
    /// 1080×1920 (TikTok, Reels, Shorts) counts as 1080p.
    pub fn limit_to_free(&mut self, vertical: bool) {
        self.fps = self.fps.min(FREE_FPS);
        self.max_height = self.max_height.min(if vertical { 1920 } else { FREE_HEIGHT });
        self.codec = VideoCodec::H264;
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Progress {
    pub frame: u64,
    pub total_frames: u64,
    pub output_ms: f64,
}

/// Build the ffmpeg audio inputs reproducing the audio timeline (linked to the video slices,
/// or the detached Bastet Studio audio clips) for every microphone / system-audio session, plus
/// the voice-overs and the background music.
pub fn audio_inputs(session: &Session) -> Vec<AudioMixInput> {
    use sf_project::audio_clips::AudioTrack;
    let cfg = &session.pkg.project.config;
    let scene = &session.pkg.project.scenes[0];
    let mut tracks = vec![];
    if !session.source.microphone.is_empty() {
        tracks.push(AudioTrack::Microphone);
    }
    if !session.source.system_audio.is_empty() {
        tracks.push(AudioTrack::SystemAudio);
    }
    let spans = sf_engine::audio::audio_spans(scene, &tracks, &cfg.audio);
    let mut inputs = vec![];
    for span in spans {
        if span.muted || span.volume <= 0.0 || span.output_duration_ms() <= 1.0 {
            continue;
        }
        let paths: &[std::path::PathBuf] = match span.track {
            AudioTrack::Microphone => &session.source.microphone,
            AudioTrack::SystemAudio => &session.source.system_audio,
        };
        for path in paths {
            inputs.push(AudioMixInput {
                path: path.clone(),
                volume: span.volume,
                delay_ms: span.output_start_ms,
                start_ms: Some(span.source_start_ms),
                end_ms: Some(span.source_end_ms),
                tempo: span.speed,
                loop_input: false,
                filter: match span.track {
                    AudioTrack::Microphone => sf_media::microphone_filter(&cfg.audio.microphone_audio_preset, span.boost_db),
                    AudioTrack::SystemAudio => sf_media::microphone_filter("voice", span.boost_db),
                },
            });
        }
    }
    for vo in session.voice_over_spans() {
        let path = session.voice_over_path(&vo.file_name);
        if vo.muted || vo.volume <= 0.0 || !path.is_file() {
            continue;
        }
        let dur = vo.output_duration_ms();
        // a voice-over is a microphone take: the microphone's audio mode, then the take's boost
        let filter = sf_media::microphone_filter(&cfg.audio.microphone_audio_preset, vo.boost_db);
        inputs.push(AudioMixInput { path, volume: vo.volume, delay_ms: vo.output_start_ms, start_ms: Some(vo.file_offset_ms), end_ms: Some(vo.file_offset_ms + dur), tempo: 1.0, loop_input: false, filter });
    }
    // one looping input per music clip (each can have its own track and level), started at
    // its place in the track and cut to its length (`atrim` after the loop, so a clip longer
    // than the track keeps going)
    let clips = sf_engine::lanes::music_clips(&session.pkg.project, &session.timeline);
    let fades = sf_project::music_clips::effective_fades(&clips);
    let mut track_ms: std::collections::HashMap<std::path::PathBuf, Option<f64>> = Default::default();
    for (m, (fade_in, fade_out)) in clips.into_iter().zip(fades) {
        let level = m.level(&cfg.audio);
        let dur = m.duration_ms.min(session.duration_ms() - m.output_start_ms);
        let Some(path) = m.track(&cfg.audio).and_then(|n| session.music_path(n)) else { continue };
        if level <= 0.0 || dur <= 1.0 {
            continue;
        }
        let len = *track_ms.entry(path.clone()).or_insert_with(|| sf_media::probe(&path).ok().and_then(|i| i.duration_ms()).filter(|d| *d > 0.0));
        let offset = len.map(|t| m.file_offset_ms.rem_euclid(t)).unwrap_or(0.0);
        // fades in the clip's own time (it starts at 0 after the trim); a fade-out runs to the
        // clip's end even when the video cuts the clip short
        let mut chain = format!("atrim=duration={:.3}", dur / 1000.0);
        if fade_in > 0.0 {
            chain.push_str(&format!(",afade=t=in:st=0:d={:.3}", fade_in / 1000.0));
        }
        if fade_out > 0.0 {
            chain.push_str(&format!(",afade=t=out:st={:.3}:d={:.3}", ((m.duration_ms - fade_out) / 1000.0).max(0.0), fade_out / 1000.0));
        }
        inputs.push(AudioMixInput { path, volume: level, delay_ms: m.output_start_ms, start_ms: (offset > 0.0).then_some(offset), end_ms: None, tempo: 1.0, loop_input: true, filter: Some(chain) });
    }
    inputs
}

pub fn export(session: &mut Session, comp: &mut Compositor, opts: &ExportOptions, progress: impl FnMut(Progress)) -> Result<PathBuf> {
    export_cancellable(session, comp, opts, &std::sync::atomic::AtomicBool::new(false), progress)
}

/// `export` that stops as soon as `cancel` becomes true, deleting the partial file and
/// returning an error whose message is "cancelled".
pub fn export_cancellable(session: &mut Session, comp: &mut Compositor, opts: &ExportOptions, cancel: &std::sync::atomic::AtomicBool, mut progress: impl FnMut(Progress)) -> Result<PathBuf> {
    let out = session.output_size(opts.max_height);
    let (start, end) = opts.range_ms.unwrap_or((0.0, session.duration_ms()));
    let frame_ms = 1000.0 / opts.fps;
    let total_frames = ((end - start) / frame_ms).ceil().max(1.0) as u64;

    let mut audio = if opts.include_audio && opts.codec != VideoCodec::Gif { audio_inputs(session) } else { vec![] };
    if opts.range_ms.is_some() {
        // Shift/clip audio to the exported range.
        audio.retain(|a| a.delay_ms < end);
        for a in &mut audio {
            a.delay_ms -= start;
        }
        audio.retain(|a| a.delay_ms > -1.0);
    }

    let wopts = VideoWriterOptions {
        width: out.width,
        height: out.height,
        fps: opts.fps,
        codec: opts.codec,
        quality: opts.quality,
        audio,
        duration_ms: Some(total_frames as f64 * frame_ms),
        ..Default::default()
    };
    // chapters as they fall in this file (none in a GIF)
    let chapters = if opts.codec == VideoCodec::Gif { vec![] } else { exported_chapters(session, start, end) };
    let wopts = VideoWriterOptions { chapters: chapters.iter().map(|c| (c.start_ms, c.title.clone())).collect(), ..wopts };
    let mut writer = VideoWriter::create(&opts.output, &wopts)?;

    session.decode_max_width = None;
    for i in 0..total_frames {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            writer.abort();
            anyhow::bail!("cancelled");
        }
        let t = start + i as f64 * frame_ms;
        session.render(comp, t, out)?;
        let px = comp.read_pixels()?;
        writer.write_frame(&px)?;
        progress(Progress { frame: i + 1, total_frames, output_ms: t });
    }
    let path = writer.finish()?;
    if !chapters.is_empty() {
        let yt = sf_engine::chapters::youtube(&chapters, end - start);
        std::fs::write(chapters_txt_path(&path), yt.text + "\n")?;
    }
    Ok(path)
}

/// The project's chapters in an export of `[start, end)` of the timeline.
fn exported_chapters(session: &Session, start: f64, end: f64) -> Vec<sf_engine::chapters::Placed> {
    let Some(scene) = session.pkg.project.scenes.first() else { return vec![] };
    sf_engine::chapters::in_range(&sf_engine::chapters::placed(scene, &session.timeline), start, end)
}

/// What an export of `[start, end)` of the timeline (all of it for `None`) is described from:
/// the project's name, the words said in it, and its chapters.
pub fn details_input(session: &Session, range_ms: Option<(f64, f64)>) -> sf_engine::details::Input {
    let duration = session.duration_ms();
    let (start, end) = range_ms.map(|(a, b)| (a.max(0.0), b.min(duration))).unwrap_or((0.0, duration));
    let words: Vec<sf_engine::captions::Word> = session.captions.lines.iter().flat_map(|l| l.words.iter().cloned()).collect();
    let chapters = exported_chapters(session, start, end);
    let chapter_list = if chapters.is_empty() { String::new() } else { sf_engine::chapters::youtube(&chapters, end - start).text };
    sf_engine::details::Input {
        name: session.pkg.project.name.clone(),
        transcript: sf_engine::details::transcript_text(&words, &session.timeline, start, end),
        chapters: chapters.iter().map(|c| c.title.trim().to_string()).collect(),
        chapter_list,
        duration_ms: end - start,
    }
}

/// Where an export's title, description and tags are written: beside the video,
/// `Demo.mp4` → `Demo.details.txt`.
pub fn details_txt_path(video: &std::path::Path) -> PathBuf {
    let stem = video.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
    video.with_file_name(format!("{stem}.details.txt"))
}

/// Where an export's chapter list for a YouTube description is written: beside the video,
/// `Demo.mp4` → `Demo.chapters.txt`.
pub fn chapters_txt_path(video: &std::path::Path) -> PathBuf {
    let stem = video.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
    video.with_file_name(format!("{stem}.chapters.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_exports_are_1080p30_h264() {
        let paid = ExportOptions { fps: 60.0, max_height: 2160, codec: VideoCodec::ProRes4444, ..Default::default() };
        let mut o = paid.clone();
        o.limit_to_free(false);
        assert_eq!((o.fps, o.max_height, o.codec), (30.0, 1080, VideoCodec::H264));
        let mut o = paid;
        o.limit_to_free(true);
        assert_eq!(o.max_height, 1920);
        // what is already within the limits stays
        let mut o = ExportOptions { fps: 24.0, max_height: 720, ..Default::default() };
        o.limit_to_free(false);
        assert_eq!((o.fps, o.max_height), (24.0, 720));
    }
}
