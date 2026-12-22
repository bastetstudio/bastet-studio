//! Edits the agent panel offers without the internet: fixed recipes over the agent's own tools,
//! using only what is on this computer (the transcript, the mouse and keyboard log).

use serde_json::json;
use sf_engine::timeline::Timeline;
use sf_project::schema::common::{Gradient, GradientStop};

use crate::tools::Workspace;

/// A silence between words at least this long is a pause to cut…
const PAUSE_MIN_MS: f64 = 900.0;
/// …leaving this much of it beside each word.
const PAUSE_KEEP_MS: f64 = 150.0;
/// Shorter stretches are not worth a speed change.
const IDLE_MIN_MS: f64 = 1500.0;
const FILLERS: [&str; 8] = ["um", "umm", "uh", "uhh", "uhm", "erm", "hmm", "mhm"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quick {
    Pauses,
    Idle,
    Zooms,
    Background,
}

impl Quick {
    pub const ALL: [Quick; 4] = [Quick::Pauses, Quick::Idle, Quick::Zooms, Quick::Background];

    pub fn label(self) -> &'static str {
        match self {
            Quick::Pauses => "Remove the long pauses and filler words",
            Quick::Idle => "Speed up the parts where nothing happens to 2×",
            Quick::Zooms => "Zoom in around the clicks",
            Quick::Background => "Use a dark gradient background with more padding",
        }
    }

    /// Make the edit: what was done, or why there was nothing to do.
    pub fn run(self, ws: &mut Workspace) -> Result<String, String> {
        match self {
            Quick::Pauses => cut_pauses(ws),
            Quick::Idle => speed_up_idle(ws),
            Quick::Zooms => ws.run("add_auto_zooms", &json!({})).map(|o| format!("{}.", o.summary)),
            Quick::Background => {
                let stop = |color: &str, at: f64| GradientStop { color: color.into(), at };
                let config = &mut ws.project.config;
                config.styles.background.kind = sf_project::v4::background_type::GRADIENT.into();
                config.styles.background.gradient = Gradient { stops: vec![stop("#2a2f55", 0.0), stop("#0b0d17", 1.0)], ..Gradient::default() };
                config.output.padding_ratio01 = config.output.padding_ratio01.max(0.16);
                Ok("Set a dark gradient background with more padding.".into())
            }
        }
    }
}

fn is_filler(word: &str) -> bool {
    let w = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
    FILLERS.contains(&w.as_str())
}

/// Where the source range `[a, b]` plays, when one clip shows all of it. Footage that was cut up
/// or moved around is left alone.
fn in_one_clip(tl: &Timeline, a: f64, b: f64) -> Option<(f64, f64)> {
    let s = tl.spans().iter().find(|s| s.source_start_ms <= a && b <= s.source_end_ms)?;
    Some((s.source_to_output(a), s.source_to_output(b)))
}

/// Cut silences between words, and filler words. A silence with typing or a click in it is kept:
/// something is being shown.
fn cut_pauses(ws: &mut Workspace) -> Result<String, String> {
    if ws.words.is_empty() {
        return Err("This needs a transcript. Make one under Captions (it works offline once its model is on this computer).".into());
    }
    let mut words = ws.words.clone();
    words.sort_by(|a, b| a.start_ms.total_cmp(&b.start_ms));
    let busy = |a: f64, b: f64| ws.activity.as_ref().is_some_and(|x| x.clicks.iter().any(|c| *c > a && *c < b) || x.typing.iter().any(|(s, e, _)| *s < b && a < *e));
    let tl = ws.timeline();
    let mut ranges: Vec<(f64, f64)> = vec![];
    let (mut pauses, mut fillers) = (0, 0);
    for w in words.iter().filter(|w| is_filler(&w.text)) {
        if let Some(r) = in_one_clip(&tl, w.start_ms, w.end_ms) {
            ranges.push(r);
            fillers += 1;
        }
    }
    let spoken: Vec<_> = words.iter().filter(|w| !is_filler(&w.text)).collect();
    let mut end = f64::NEG_INFINITY;
    for pair in spoken.windows(2) {
        end = end.max(pair[0].end_ms);
        let next = pair[1].start_ms;
        let Some((a, b)) = (next > end).then(|| in_one_clip(&tl, end, next)).flatten() else { continue };
        if b - a >= PAUSE_MIN_MS && !busy(end, next) {
            ranges.push((a + PAUSE_KEEP_MS, b - PAUSE_KEEP_MS));
            pauses += 1;
        }
    }
    if ranges.is_empty() {
        return Err("There are no long pauses or filler words to remove.".into());
    }
    let before = tl.duration_ms();
    let list: Vec<_> = ranges.iter().map(|(a, b)| json!({ "start_ms": a, "end_ms": b })).collect();
    ws.run("cut", &json!({ "ranges": list }))?;
    let saved = (before - ws.timeline().duration_ms()) / 1000.0;
    let mut what = vec![];
    if pauses > 0 {
        what.push(count(pauses, "long pause"));
    }
    if fillers > 0 {
        what.push(count(fillers, "filler word"));
    }
    Ok(format!("Removed {}: {saved:.1} s shorter.", what.join(" and ")))
}

/// Play idle stretches at 2×, except where someone is speaking.
fn speed_up_idle(ws: &mut Workspace) -> Result<String, String> {
    let idle = ws.activity.as_ref().map(|a| a.idle.clone()).ok_or("This needs the mouse and keyboard log, which this recording does not have.")?;
    let mut quiet = vec![];
    for (a, b) in idle {
        let mut from = a;
        let mut words: Vec<_> = ws.words.iter().filter(|w| w.start_ms < b && w.end_ms > a).collect();
        words.sort_by(|x, y| x.start_ms.total_cmp(&y.start_ms));
        for w in words {
            quiet.push((from, w.start_ms));
            from = from.max(w.end_ms);
        }
        quiet.push((from, b));
    }
    let before = ws.timeline().duration_ms();
    let mut n = 0;
    for (a, b) in quiet.into_iter().filter(|(a, b)| b - a >= IDLE_MIN_MS) {
        // clip by clip, on the timeline as it is by now: a stretch the user already changed the
        // speed of is left alone, and so is what they cut out
        let parts: Vec<(f64, f64)> = ws
            .timeline()
            .spans()
            .iter()
            .filter(|s| ((s.source_end_ms - s.source_start_ms) - (s.output_end_ms - s.output_start_ms)).abs() < 1.0)
            .filter_map(|s| {
                let (x, y) = (a.max(s.source_start_ms), b.min(s.source_end_ms));
                (y - x >= IDLE_MIN_MS).then(|| (s.source_to_output(x), s.source_to_output(y)))
            })
            .collect();
        // last first: speeding one up moves only what comes after it
        for (t0, t1) in parts.into_iter().rev() {
            ws.run("set_speed", &json!({ "start_ms": t0, "end_ms": t1, "speed": 2 }))?;
            n += 1;
        }
    }
    if n == 0 {
        return Err("There are no idle parts left to speed up.".into());
    }
    Ok(format!("Sped up {} to 2×: {:.1} s shorter.", count(n, "idle part"), (before - ws.timeline().duration_ms()) / 1000.0))
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::activity::Activity;
    use sf_engine::captions::Word;
    use sf_project::v4::Slice;
    use sf_project::Project;

    fn ws(slices: Vec<Slice>) -> Workspace {
        let mut p = Project::new("Test");
        p.scenes[0].slices = slices;
        let mut w = Workspace::new(p);
        let word = |a: f64, b: f64, t: &str| Word { start_ms: a, end_ms: b, text: t.into() };
        w.words = vec![word(1000.0, 1400.0, "hello"), word(2000.0, 2300.0, "Um,"), word(6000.0, 6500.0, "world"), word(6700.0, 7000.0, "again.")];
        w
    }

    fn source_ranges(w: &Workspace) -> Vec<(f64, f64)> {
        w.project.scenes[0].slices.iter().map(|s| (s.source_start_ms, s.source_end_ms)).collect()
    }

    #[test]
    fn pauses_and_fillers_go_and_words_stay() {
        let mut w = ws(vec![Slice::new(0.0, 10_000.0)]);
        let said = Quick::Pauses.run(&mut w).unwrap();
        assert_eq!(said, "Removed 1 long pause and 1 filler word: 4.3 s shorter.");
        // the time before the first word and after the last one is not a pause between words
        assert_eq!(source_ranges(&w), [(0.0, 1550.0), (5850.0, 10_000.0)]);
        assert!(Quick::Pauses.run(&mut w).is_err(), "nothing is left to cut the second time");
    }

    #[test]
    fn a_silence_where_something_is_shown_is_kept() {
        let mut w = ws(vec![Slice::new(0.0, 10_000.0)]);
        w.activity = Some(Activity { clicks: vec![4000.0], ..Default::default() });
        assert_eq!(Quick::Pauses.run(&mut w).unwrap(), "Removed 1 filler word: 0.3 s shorter.");
    }

    #[test]
    fn moved_clips_are_not_cut_across() {
        // the second half plays first: from "hello" to "world" is not one stretch of the video
        let slices = vec![Slice::new(5000.0, 10_000.0), Slice::new(0.0, 5000.0)];
        let mut w = ws(slices);
        Quick::Pauses.run(&mut w).unwrap();
        assert_eq!(source_ranges(&w), [(5000.0, 10_000.0), (0.0, 2000.0), (2300.0, 5000.0)]);
    }

    #[test]
    fn idle_parts_speed_up_except_under_speech() {
        let mut w = ws(vec![Slice::new(0.0, 20_000.0)]);
        w.activity = Some(Activity { idle: vec![(5000.0, 10_000.0), (12_000.0, 16_000.0)], ..Default::default() });
        // 7–10 s and 12–16 s are quiet; 5–6 s is too short to bother
        assert_eq!(Quick::Idle.run(&mut w).unwrap(), "Sped up 2 idle parts to 2×: 3.5 s shorter.");
        assert!((w.timeline().duration_ms() - 16_500.0).abs() < 1.0);
        assert!(Quick::Idle.run(&mut w).is_err(), "parts already sped up are left alone");
    }

    #[test]
    fn what_is_missing_is_said() {
        let mut w = Workspace::new(Project::new("Test"));
        assert!(Quick::Pauses.run(&mut w).unwrap_err().contains("transcript"));
        assert!(Quick::Idle.run(&mut w).unwrap_err().contains("log"));
        assert!(Quick::Zooms.run(&mut w).unwrap_err().contains("no clicks"));
    }

    #[test]
    fn the_background_changes_and_keeps_larger_padding() {
        let mut w = ws(vec![Slice::new(0.0, 1000.0)]);
        Quick::Background.run(&mut w).unwrap();
        assert_eq!(w.project.config.styles.background.kind, "gradient");
        assert_eq!(w.project.config.output.padding_ratio01, 0.16);
        w.project.config.output.padding_ratio01 = 0.3;
        Quick::Background.run(&mut w).unwrap();
        assert_eq!(w.project.config.output.padding_ratio01, 0.3);
    }
}
