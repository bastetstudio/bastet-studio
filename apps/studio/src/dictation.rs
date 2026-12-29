//! Speaking a message to the agent instead of typing it: the microphone is recorded, then turned
//! into text on this computer by the speech model the captions use (downloaded the first time).

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use sf_transcribe::{Model, Options, Progress};

use crate::voice_over::VoiceRecorder;

/// A message, not a speech: listening stops by itself after this.
const MAX_MS: f64 = 120_000.0;

#[derive(Default)]
pub struct Dictation {
    rec: Option<VoiceRecorder>,
    job: Option<Job>,
}

struct Job {
    rx: Receiver<Result<String, String>>,
    cancel: Arc<AtomicBool>,
    /// Percent of the speech model downloaded; [`READY`] once it is here.
    download: Arc<AtomicU32>,
}

const READY: u32 = u32::MAX;

/// What the message card shows.
pub enum State {
    Idle,
    Listening { level: f32, elapsed_ms: f64 },
    Downloading { percent: u32 },
    Writing,
}

impl Dictation {
    pub fn state(&self) -> State {
        match (&self.rec, &self.job) {
            (Some(r), _) => State::Listening { level: r.level(), elapsed_ms: r.elapsed_ms() },
            (_, Some(j)) => match j.download.load(Ordering::Relaxed) {
                READY => State::Writing,
                percent => State::Downloading { percent },
            },
            _ => State::Idle,
        }
    }

    /// Listen to `mic` (the system's default when `None`).
    pub fn start(&mut self, mic: Option<&sf_recording::discover::AudioDevice>) -> Result<(), String> {
        if self.rec.is_none() && self.job.is_none() {
            let name = mic.map(|m| m.name.clone()).unwrap_or_default();
            self.rec = Some(VoiceRecorder::start(Default::default(), mic, name).map_err(|e| format!("Could not start the microphone: {e}"))?);
        }
        Ok(())
    }

    /// Stop listening and write down what was said, in `language` (empty: detected).
    pub fn finish(&mut self, language: &str) -> Result<(), String> {
        let Some(rec) = self.rec.take() else { return Ok(()) };
        let dir = std::env::temp_dir().join("bastet-studio");
        let take = rec.finish(&dir).map_err(|e| format!("Could not keep the recording: {e}"))?;
        let Some(take) = take else { return Err("That was too short. Click the microphone, speak, then click it again.".into()) };
        let path = dir.join(&take.file_name);
        if take.silent {
            let _ = std::fs::remove_file(&path);
            return Err("No voice was heard. Check that the microphone is on and that Bastet Studio may use it.".into());
        }
        let (tx, rx) = channel();
        let (cancel, download) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(if Model::Base.is_downloaded() { READY } else { 0 })));
        let (stop, percent) = (cancel.clone(), download.clone());
        let language = Some(language.trim().to_lowercase()).filter(|l| !l.is_empty());
        std::thread::spawn(move || {
            let said = write_down(&path, language, stop, &percent);
            // only the words are kept
            let _ = std::fs::remove_file(&path);
            let _ = tx.send(said);
        });
        self.job = Some(Job { rx, cancel, download });
        Ok(())
    }

    /// Stop without writing anything down.
    pub fn cancel(&mut self) {
        self.rec = None;
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// The words, or why there are none, once ready.
    pub fn poll(&mut self, language: &str) -> Option<Result<String, String>> {
        if self.rec.as_ref().is_some_and(|r| r.elapsed_ms() >= MAX_MS) {
            if let Err(e) = self.finish(language) {
                return Some(Err(e));
            }
        }
        let done = match self.job.as_ref()?.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("The recording could not be turned into text.".into()),
        };
        self.job = None;
        Some(done)
    }
}

fn write_down(audio: &Path, language: Option<String>, cancel: Arc<AtomicBool>, download: &AtomicU32) -> Result<String, String> {
    let model = sf_transcribe::ensure_model(Model::Base, &cancel, |p| {
        if let Progress::Downloading { done, total } = p {
            download.store((done * 100 / total.unwrap_or(Model::Base.size()).max(1)).min(100) as u32, Ordering::Relaxed);
        }
    })
    .map_err(|e| format!("The speech model could not be downloaded: {e:#}"))?;
    download.store(READY, Ordering::Relaxed);
    let run = || sf_transcribe::transcribe_file(&sf_transcribe::load_model(&model)?, audio, &Options { language, prompt: None }, cancel, |_| {});
    let items = run().map_err(|e| format!("The recording could not be turned into text: {e:#}"))?;
    // sounds ("[music]") have a kind, words have none
    let words: Vec<&str> = items.iter().filter(|i| i.kind.is_none()).map(|i| i.text.trim()).filter(|t| !t.is_empty()).collect();
    if words.is_empty() {
        return Err("No words were heard. Try again a little closer to the microphone.".into());
    }
    Ok(words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `SF_DICTATE=<audio file> cargo test -p studio writes_down -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a speech file, and downloads the speech model the first time"]
    fn writes_down_what_was_said() {
        let file = std::env::var("SF_DICTATE").expect("SF_DICTATE");
        let said = write_down(Path::new(&file), None, Arc::default(), &AtomicU32::new(0)).unwrap();
        println!("SAID: {said}");
        assert!(said.split(' ').count() > 1);
    }
}
