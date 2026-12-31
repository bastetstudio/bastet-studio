//! Agent page of the sidebar: the user asks in plain words and Claude edits the open project.
//!
//! A turn runs on a thread with a copy of the project (`sf_agent::run_turn`). Each round of
//! edits it sends back is applied to the editor straight away, without undo entries, so the
//! timeline updates while the agent works; when the turn ends the whole of it becomes one undo
//! step. Editing by hand during a turn stops the agent and keeps the hand edit.
//!
//! Requests go through Bastet Studio's backend, which holds the Claude key.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

use egui::{vec2, CornerRadius, RichText, Stroke};
use serde_json::{json, Value};
use sf_agent::quick::Quick;
use sf_agent::{Action, Conversation, Event, Route, Settings, Usage, Workspace};
use sf_project::Project;

use crate::dictation::{Dictation, State};
use crate::editor::{fmt_ms, Editor};
use crate::theme;
use crate::widgets;

const SUGGESTIONS: [&str; 5] = ["Auto edit: tighten the whole video", "Remove the long pauses and filler words", "Speed up the parts where nothing happens to 2×", "Find a calm Unsplash photo of mountains for the background", "Use a dark gradient background with more padding"];

fn settings_path() -> Option<std::path::PathBuf> {
    sf_license::key_file().map(|p| p.with_file_name("agent.json"))
}

/// The Bastet Studio backend's `agent` function, where the agent is part of Pro.
fn route() -> Result<Route, String> {
    let device = sf_license::device_id().ok_or("Bastet Studio cannot identify this computer, so the agent is not available.")?;
    Ok(Route { url: format!("{}/functions/v1/agent", sf_license::SUPABASE_URL), anon_key: sf_license::SUPABASE_ANON_KEY.into(), device })
}

/// How Export asks Claude for a video's title, description and tags: the agent's route and the
/// model chosen in the agent panel. `None` when this computer cannot be identified.
pub fn details_route() -> Option<(Route, String)> {
    let model = settings_path().map(|p| Settings::load(&p)).unwrap_or_default().pick();
    route().ok().map(|r| (r, model))
}

/// The editor's side of the agent (shared with `bs mcp`): catalogs read when a turn starts, and
/// what needs files or the network, run on the agent's thread; downloads repaint the window.
fn new_host(ed: &Editor, ctx: &egui::Context) -> sf_services::host::LocalHost {
    let ctx = ctx.clone();
    sf_services::host::LocalHost::new(&ed.session, Arc::new(move || ctx.request_repaint()))
}

/// Signing in (or switching account) with the emailed code, as Export → Activate does.
#[derive(Default)]
struct SignIn {
    email: String,
    code: String,
    /// The code was emailed: the form asks for it.
    code_sent: bool,
    rx: Option<mpsc::Receiver<Result<bool, String>>>,
    /// The email signed in before, released once the new one is confirmed (switching).
    previous: Option<String>,
    error: Option<String>,
}

/// A message for the agent: the words and the files that go with them.
#[derive(Clone, Default, PartialEq)]
struct Request {
    text: String,
    files: Vec<PathBuf>,
}

/// Files one message can carry.
const MAX_FILES: usize = 6;

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The picture on the clipboard (a screenshot, say) as a PNG of its own, when there is no text
/// there to paste instead.
fn clipboard_image() -> Option<PathBuf> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    if clipboard.get_text().is_ok_and(|t| !t.is_empty()) {
        return None;
    }
    let img = clipboard.get_image().ok()?;
    let dir = std::env::temp_dir().join("bastet-studio");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("pasted-{}.png", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")));
    image::save_buffer(&path, &img.bytes, img.width as u32, img.height as u32, image::ColorType::Rgba8).ok()?;
    Some(path)
}

enum Entry {
    User(String),
    /// Names of the files sent with the message after it.
    Files(String),
    Assistant(String),
    Step { text: String, failed: bool },
    Error(String),
    Note(String),
}

enum Msg {
    Event(Event),
    Done(Conversation),
}

struct Job {
    rx: mpsc::Receiver<Msg>,
    cancel: Arc<AtomicBool>,
    /// The project when the turn started: the undo step goes back to it.
    before: Project,
    /// The project as the agent last left it; anything else means it was edited by hand.
    applied: Project,
    /// Edited by hand during the turn: the agent was stopped and its later edits are dropped.
    overridden: bool,
    /// What the user asked for.
    request: Request,
    /// The server could not be reached.
    offline: bool,
}

#[derive(Default)]
pub struct AgentPanel {
    /// `None` until the panel is first used (read from disk then).
    settings: Option<Settings>,
    conversation: Conversation,
    /// The project before each answer in this chat that changed it, oldest first: what the
    /// agent's `undo_answers` goes back to.
    earlier: Vec<Project>,
    log: Vec<Entry>,
    input: String,
    /// Files attached to the message being written.
    files: Vec<PathBuf>,
    /// The message being spoken.
    dictation: Dictation,
    job: Option<Job>,
    /// Messages sent while the agent was working, oldest first: each runs when the one before
    /// it finishes.
    queue: std::collections::VecDeque<Request>,
    /// The message put back in the queue because the connection dropped: tried again once.
    requeued: Option<Request>,
    /// The last answer failed or was stopped: the queue waits (its text goes back to the field).
    queue_held: bool,
    /// Tokens and cost of this conversation.
    usage: Usage,
    /// Focus the message field on the next frame (⌘L).
    pub focus_input: bool,
    /// Start speaking, or finish, on the next frame (⌘⇧L).
    pub toggle_voice: bool,
    /// Height of the message card last frame, so the log above it leaves room.
    composer_h: f32,
    /// Credit balance and what can be bought (the backend's `credits` summary); hosted only.
    credits: Option<Value>,
    credits_rx: Option<mpsc::Receiver<Result<Value, Away>>>,
    /// The agent cannot be reached: why, and when to look again (it reconnects by itself).
    away: Option<Away>,
    /// Email for top-up checkout when the computer has no license email saved.
    email: String,
    /// Coupon typed on the upgrade card (applied to the Pro checkout), and whether its field
    /// is open.
    promo: String,
    /// A Pro checkout started here: until when it is polled (`license-claim`) to activate this
    /// computer by itself once paid, the next poll, and the poll in flight.
    claim_until: Option<std::time::Instant>,
    next_claim: Option<std::time::Instant>,
    claim_rx: Option<mpsc::Receiver<Result<sf_license::Claim, String>>>,
    /// A checkout left pending by an earlier session was looked for.
    claim_resumed: bool,
    /// A checkout being opened: its URL, or why it failed.
    checkout_rx: Option<mpsc::Receiver<Result<String, String>>>,
    /// The sign-in form, while it is open.
    sign_in: Option<SignIn>,
    /// Sign out or the billing portal, running in the background.
    account_rx: Option<mpsc::Receiver<Result<Option<String>, String>>>,
    /// Why the last account action (Manage subscription, Sign out) failed: shown in the credits
    /// menu, where the action was clicked, not in the chat hidden behind it.
    account_error: Option<String>,
    /// The license on this computer changed: the export dialog re-reads it.
    license_changed: bool,
    /// The server has this computer activated for an account whose key and email are missing
    /// here (the app's data was reset): the sign-in being restored, tried once per session.
    restore_rx: Option<mpsc::Receiver<Result<sf_license::Activation, String>>>,
    restore_tried: bool,
    /// `sf_license::license_generation` when the plan was last fetched: a key saved or removed
    /// elsewhere (Export activated Pro, a renewal) fetches it again.
    license_seen: Option<u64>,
    /// "Signed in." and the like: shown above the suggestions until the first message.
    notice: Option<String>,
}

/// Why the agent is not there. The panel stays usable without it ([`AgentPanel::away_ui`]).
#[derive(Clone)]
struct Away {
    offline: bool,
    next_check: std::time::Instant,
}

/// How often the panel looks whether the agent is back.
const RECONNECT_EVERY: std::time::Duration = std::time::Duration::from_secs(10);

impl Away {
    fn new(offline: bool) -> Self {
        Away { offline, next_check: std::time::Instant::now() + RECONNECT_EVERY }
    }

    fn title(&self) -> &'static str {
        if self.offline { "You're offline" } else { "The AI agent is unavailable" }
    }

    fn message(&self) -> &'static str {
        if self.offline {
            "The AI agent needs the internet and reconnects by itself. Editing, recording and the voices on this computer keep working."
        } else {
            "Bastet Studio's server has a problem. The agent comes back by itself; editing, recording and the voices on this computer keep working."
        }
    }
}

/// Same edit state, ignoring `data` (the autosave writes the playhead position there).
fn same_edit(a: &Project, b: &Project) -> bool {
    a.name == b.name && a.config == b.config && a.scenes == b.scenes
}

/// Playhead and selection, so "here" and "this clip" mean something to the agent.
fn editor_context(ed: &Editor) -> String {
    let tl = &ed.session.timeline;
    let mut s = format!("Playhead at {} ({} ms) of {}.", fmt_ms(ed.playhead_ms), ed.playhead_ms.round(), fmt_ms(ed.duration_ms()));
    let selected = if let Some(span) = ed.selected_slice.and_then(|i| tl.spans().get(i)) {
        format!("clip {} ({} – {})", span.index, fmt_ms(span.output_start_ms), fmt_ms(span.output_end_ms))
    } else if let Some(id) = &ed.selected_zoom {
        format!("zoom {id}")
    } else if let Some(id) = &ed.selected_mask {
        format!("mask {id}")
    } else if let Some(id) = &ed.selected_voice_over {
        format!("voice-over {id}")
    } else if let Some(id) = ed.selected_audio.as_ref().or(ed.selected_music.as_ref()) {
        format!("audio clip {id}")
    } else {
        "nothing".into()
    };
    s.push_str(&format!(" Selected: {selected}."));
    // the narrator add_narration reads with (it may have changed since earlier turns)
    let audio = &ed.session.pkg.project.config.audio;
    if let Some(v) = audio.narration_voice.as_deref() {
        let name = if sf_tts::clone::is_my_voice(v) { crate::my_voice::name(v) } else { sf_tts::voice_name(v).unwrap_or(v).to_string() };
        // a native narrator's language, else the panel's
        let code = sf_tts::cloud::cloud_voice(v).and_then(|c| c.language).or(audio.narration_language());
        let lang = code.map_or("English", |l| sf_tts::cloud::language(l).map_or(l, |x| x.name));
        s.push_str(&format!(" Narration panel narrator: {name} ({v}), narrating in {lang}; add_narration uses it when no voice is given. Write narration text in {lang}."));
    }
    s
}

/// `1979.3` → `1,979`.
fn thousands(n: f64) -> String {
    let digits = (n.max(0.0).floor() as u64).to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Small caps heading inside a menu.
fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).size(10.5).color(theme::p().text_faint));
    ui.add_space(2.0);
}

/// A quiet text button (dim, brighter on hover) instead of a blue link.
fn quiet_link(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let pal = theme::p();
    let id = ui.next_auto_id();
    let hovered = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(if hovered { pal.text } else { pal.text_faint })).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The Pro offer: an outlined card with a title and a line under it.
fn plan_card(ui: &mut egui::Ui, title: &str, line: &str) -> egui::Response {
    let pal = theme::p();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(widgets::BUTTON_RADIUS), if resp.hovered() { pal.card_3 } else { pal.card_2 }, Stroke::new(1.0, pal.accent), egui::StrokeKind::Inside);
    p.text(egui::pos2(rect.left() + 12.0, rect.top() + 15.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(14.0), pal.text);
    p.text(egui::pos2(rect.left() + 12.0, rect.top() + 33.0), egui::Align2::LEFT_CENTER, line, egui::FontId::proportional(11.5), pal.text_dim);
    resp
}

/// A top-up pack: the credits large, the price under them.
fn pack_tile(ui: &mut egui::Ui, w: f32, credits: &str, price: &str) -> egui::Response {
    let pal = theme::p();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 50.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("Buy {credits} credits for {price}"));
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(widgets::BUTTON_RADIUS), if resp.hovered() { pal.card_3 } else { pal.card_2 });
    p.text(egui::pos2(rect.center().x, rect.top() + 18.0), egui::Align2::CENTER_CENTER, credits, egui::FontId::proportional(15.0), pal.text);
    p.text(egui::pos2(rect.center().x, rect.top() + 35.0), egui::Align2::CENTER_CENTER, price, egui::FontId::proportional(11.5), pal.text_dim);
    resp
}

/// "Pro · $7.99/month", with the synced price.
fn pro_label() -> String {
    format!("Pro · {}", sf_license::price_pro().trim_start_matches("US"))
}

/// Short balance for the header chip ("820 credits").
fn credits_label(n: f64) -> String {
    let n = n.max(0.0).floor() as u64;
    match n {
        1 => "1 credit".into(),
        _ if n >= 10_000 => format!("{}K credits", n / 1000),
        _ => format!("{} credits", thousands(n as f64)),
    }
}

impl AgentPanel {
    /// Ask the backend for this computer's balance.
    /// Whether the agent (AI) is on for this computer, as the backend last said: `None` until
    /// it has answered.
    pub fn ai_allowed(&self) -> Option<bool> {
        self.credits.as_ref().and_then(|c| c["allowed"].as_bool())
    }

    fn fetch_credits(&mut self) {
        if self.credits_rx.is_some() {
            return;
        }
        let Some(device) = sf_license::device_id() else { return };
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(sf_license::call_backend_status_within("credits", json!({ "device": device }), 8).map_err(|(code, e)| {
                tracing::info!("checking the plan: {code} {e}");
                Away::new(code == 0)
            }));
        });
        self.credits_rx = Some(rx);
    }

    /// Open Stripe Checkout for `plan` (`pro`, `topup_10` …) in the browser. Pro needs no email
    /// here: Checkout asks for it, and this computer is activated once paid (see `poll_claim`).
    fn buy(&mut self, plan: &str) {
        if plan == "pro" {
            let (tx, rx) = mpsc::channel();
            let (email, promo) = (sf_license::load_email(), self.promo.trim().to_string());
            std::thread::spawn(move || {
                let _ = tx.send(sf_license::start_checkout("pro", email.as_deref(), Some(&promo)));
            });
            self.checkout_rx = Some(rx);
            return;
        }
        // a credit pack: to the signed-in account; without one, Checkout asks for the email
        // and the claim signs this computer in to it once paid
        let (tx, rx) = mpsc::channel();
        let plan = plan.to_string();
        let email = sf_license::load_email();
        std::thread::spawn(move || {
            let _ = tx.send(match email {
                Some(email) => sf_license::checkout_url(&email, &plan),
                None => sf_license::start_checkout(&plan, None, None),
            });
        });
        self.checkout_rx = Some(rx);
    }

    /// Start signing in (`previous`: the account being switched away from).
    fn open_sign_in(&mut self, previous: Option<String>) {
        self.sign_in = Some(SignIn { email: if previous.is_some() { String::new() } else { self.email.clone() }, previous, ..Default::default() });
    }

    /// Ask for the code, or (`confirm`) check the one typed.
    fn sign_in_step(&mut self, confirm: bool) {
        let Some(s) = self.sign_in.as_mut() else { return };
        let (email, code) = (s.email.trim().to_string(), s.code.trim().to_string());
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            // Ok(true): signed in; Ok(false): the code was emailed
            let r = if confirm {
                match sf_license::confirm_code(&email, &code) {
                    Ok(sf_license::Activation::Done(st)) => st.problem().map_or(Ok(true), Err),
                    Ok(_) => Ok(true),
                    Err(e) => Err(e),
                }
            } else {
                match sf_license::activate(&email, true) {
                    Ok(sf_license::Activation::Done(st)) => st.problem().map_or(Ok(true), Err),
                    Ok(sf_license::Activation::Credits) => Ok(true),
                    Ok(_) => Ok(false),
                    Err(e) if e == "no license" => Err("No Bastet Studio account for that email. Use the email you paid with.".into()),
                    Err(e) => Err(e),
                }
            };
            let _ = tx.send(r);
        });
        s.error = None;
        s.rx = Some(rx);
    }

    /// Credits and checkout replies that arrived since the last frame.
    fn poll_billing(&mut self) {
        if let Some(s) = self.sign_in.as_mut() {
            if let Some(Ok(r)) = s.rx.as_ref().map(|rx| rx.try_recv()) {
                s.rx = None;
                match r {
                    Ok(false) => s.code_sent = true,
                    Ok(true) => {
                        // switching: release the account signed in before on the server
                        let new = s.email.trim().to_lowercase();
                        if let (Some(old), Some(device)) = (s.previous.clone().filter(|o| o.to_lowercase() != new), sf_license::device_id()) {
                            std::thread::spawn(move || {
                                let _ = sf_license::call_backend("license-deactivate", json!({ "email": old, "device": device }));
                            });
                        }
                        self.sign_in = None;
                        // the credits chip shows it worked: the panel starts as usual
                        self.after_account_change(None);
                    }
                    Err(e) => s.error = Some(e),
                }
            }
        }
        if let Some(Ok(r)) = self.account_rx.as_ref().map(|rx| rx.try_recv()) {
            self.account_rx = None;
            match r {
                // a billing portal link
                Ok(Some(url)) => crate::os::open(&url),
                Ok(None) => self.after_account_change(Some("Signed out.".into())),
                Err(e) if e.starts_with("Signed out") => self.after_account_change(Some(e)),
                Err(e) => self.account_error = Some(e),
            }
        }
        if let Some(rx) = &self.credits_rx {
            match rx.try_recv() {
                Ok(Ok(v)) => {
                    // credits follow the computer's activation on the server, so an account
                    // here with no email saved means the sign-in was lost on this side: get
                    // the key back (no code is emailed for a computer already activated)
                    if let Some(account) = v["account"].as_str().filter(|_| sf_license::load_email().is_none() && !self.restore_tried) {
                        self.restore_tried = true;
                        let (tx, rx) = mpsc::channel();
                        let account = account.to_string();
                        std::thread::spawn(move || {
                            let _ = tx.send(sf_license::activate(&account, false));
                        });
                        self.restore_rx = Some(rx);
                    }
                    self.credits = Some(v);
                    self.away = None;
                    self.credits_rx = None;
                }
                Ok(Err(e)) => {
                    // a hiccup while the balance is known changes nothing; being offline does
                    if e.offline || self.credits.is_none() || self.away.is_some() {
                        self.away = Some(e);
                    }
                    self.credits_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.credits_rx = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.restore_rx {
            match rx.try_recv() {
                Ok(Ok(sf_license::Activation::Done(_) | sf_license::Activation::Credits)) if sf_license::load_email().is_some() => {
                    self.restore_rx = None;
                    self.license_changed = true;
                }
                Ok(r) => {
                    // not activated after all (or offline): stay signed out here
                    tracing::info!("restoring the sign-in: {r:?}");
                    self.restore_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.restore_rx = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.checkout_rx {
            match rx.try_recv() {
                Ok(Ok(url)) => {
                    crate::os::open(&url);
                    let note = if sf_license::pending_claim() && sf_license::load_email().is_none() {
                        self.watch_claim(30 * 60);
                        "Opened checkout in your browser."
                    } else {
                        "Opened checkout in your browser. Credits arrive here a moment after you pay."
                    };
                    self.log.push(Entry::Note(note.into()));
                    self.checkout_rx = None;
                }
                Ok(Err(e)) => {
                    self.log.push(Entry::Error(e));
                    self.checkout_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => self.checkout_rx = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    /// Poll the checkout started here for `secs` (it activates this computer once paid).
    fn watch_claim(&mut self, secs: u64) {
        let now = std::time::Instant::now();
        self.claim_until = Some(now + std::time::Duration::from_secs(secs));
        self.next_claim = Some(now + std::time::Duration::from_secs(3));
    }

    /// Ask whether the checkout was paid; activate here when it was.
    fn poll_claim(&mut self) {
        // a checkout from an earlier session (paid after quitting, or still open)
        if !self.claim_resumed && self.credits.as_ref().is_some_and(|c| c["allowed"].as_bool() == Some(false)) {
            self.claim_resumed = true;
            if sf_license::pending_claim() && self.claim_until.is_none() {
                self.watch_claim(10 * 60);
                self.next_claim = Some(std::time::Instant::now());
            }
        }
        if let Some(rx) = &self.claim_rx {
            let r = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err("no checkout".into()),
            };
            self.claim_rx = None;
            let now = std::time::Instant::now();
            match r {
                Ok(sf_license::Claim::Done(st)) if st.is_valid() => {
                    self.claim_until = None;
                    self.promo.clear();
                    self.after_account_change(Some("Welcome to Pro. The agent is ready on this computer.".into()));
                }
                Ok(sf_license::Claim::Done(st)) => {
                    self.claim_until = None;
                    self.log.push(Entry::Error(st.problem().unwrap_or_default()));
                }
                Ok(sf_license::Claim::Pending) => self.next_claim = Some(now + std::time::Duration::from_secs(3)),
                Ok(sf_license::Claim::Credits) => {
                    self.claim_until = None;
                    self.promo.clear();
                    self.after_account_change(Some("Payment received. Your credits are ready.".into()));
                }
                Ok(sf_license::Claim::Verify(email)) => {
                    // the address had an account before: confirm it is yours with the code
                    self.claim_until = None;
                    self.email = email.clone();
                    self.sign_in = Some(SignIn { email, ..Default::default() });
                    self.sign_in_step(false);
                    self.notice = Some("Payment received. That email already has a Bastet Studio account, so confirm it with the code we email you.".into());
                }
                Err(e) if e == "no checkout" => self.claim_until = None,
                Err(e) if e.contains("already used") => {
                    self.claim_until = None;
                    self.log.push(Entry::Error(e));
                }
                // offline or a server hiccup: keep trying, slower
                Err(e) => {
                    tracing::info!("checking the checkout: {e}");
                    self.next_claim = Some(now + std::time::Duration::from_secs(10));
                }
            }
        }
        let now = std::time::Instant::now();
        // the watch is silent and ends by itself: on time, or once this computer has the agent
        // another way (signed in, or the sign-in form is open)
        let unlocked = self.credits.as_ref().is_some_and(|c| c["allowed"].as_bool() == Some(true));
        if self.claim_until.is_some_and(|t| now > t) || unlocked || self.sign_in.is_some() {
            self.claim_until = None;
        }
        if self.claim_until.is_some() && self.claim_rx.is_none() && self.next_claim.is_some_and(|t| now >= t) {
            self.next_claim = None;
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(sf_license::claim_checkout());
            });
            self.claim_rx = Some(rx);
        }
    }

    /// The license on this computer changed: check the plan again and tell the export dialog.
    fn after_account_change(&mut self, note: Option<String>) {
        self.credits = None;
        self.away = None;
        self.conversation = Conversation::default();
        self.earlier.clear();
        self.log.clear();
        self.notice = note;
        self.license_changed = true;
        // this panel's own sign-in: no second fetch for the key it just saved
        self.license_seen = Some(sf_license::license_generation());
        self.fetch_credits();
    }

    fn sign_out(&mut self) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(sf_license::sign_out().map(|_| None));
        });
        self.account_rx = Some(rx);
    }

    fn manage_subscription(&mut self) {
        self.account_error = None;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(sf_license::billing_portal_url().map(Some));
        });
        self.account_rx = Some(rx);
    }

    /// Email, then the emailed code; Cancel closes it.
    fn sign_in_ui(&mut self, ui: &mut egui::Ui) {
        let Some(s) = self.sign_in.as_mut() else { return };
        let title = if s.previous.is_some() { "Switch account" } else { "Sign in" };
        match widgets::sign_in_form(ui, title, &mut s.email, &mut s.code, s.code_sent, s.rx.is_some(), s.error.as_deref()) {
            Some(widgets::SignInAction::SendCode) => self.sign_in_step(false),
            Some(widgets::SignInAction::Confirm) => self.sign_in_step(true),
            Some(widgets::SignInAction::ChangeEmail) => {
                s.code_sent = false;
                s.code.clear();
                s.error = None;
            }
            Some(widgets::SignInAction::Cancel) => self.sign_in = None,
            None => {}
        }
    }

    /// ACCOUNT: who is signed in, then Manage subscription · Switch account · Sign out, and
    /// why the last of those failed.
    fn account_ui(&mut self, ui: &mut egui::Ui) {
        let pal = theme::p();
        section_label(ui, "ACCOUNT");
        if self.sign_in.is_some() {
            self.sign_in_ui(ui);
            return;
        }
        let pro = self.credits.as_ref().is_some_and(|c| c["pro"].as_bool() == Some(true));
        let busy = self.account_rx.is_some();
        match sf_license::load_email() {
            Some(email) => {
                ui.add(egui::Label::new(RichText::new(&email).size(13.0).color(pal.text)).truncate());
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    if pro {
                        if busy {
                            ui.label(RichText::new("Opening…").size(12.5).color(pal.text_faint));
                        } else if quiet_link(ui, "Manage subscription").clicked() {
                            self.manage_subscription();
                        }
                    }
                    if quiet_link(ui, "Switch account").clicked() {
                        self.account_error = None;
                        self.open_sign_in(Some(email.clone()));
                    }
                    if quiet_link(ui, "Sign out").clicked() {
                        self.account_error = None;
                        self.sign_out();
                    }
                });
            }
            None => {
                if quiet_link(ui, "Already on Pro? Sign in").clicked() {
                    self.open_sign_in(None);
                }
            }
        }
        if let Some(e) = &self.account_error {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(e).size(12.0).color(pal.danger)).wrap());
        }
    }

    /// Shown under the chat at a zero balance: the top-up packs, and Pro without it.
    fn out_of_credits_ui(&mut self, ui: &mut egui::Ui) {
        let pal = theme::p();
        let Some(c) = self.credits.clone() else { return };
        let pro = c["pro"].as_bool() == Some(true);
        let opening = self.checkout_rx.is_some();
        egui::Frame::NONE.fill(pal.card_2).corner_radius(CornerRadius::same(theme::RADIUS_SM)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = if c["account"].is_string() { "You're out of credits" } else { "Your free credits are used up" };
            ui.label(RichText::new(title).size(14.0).color(pal.text));
            ui.add(egui::Label::new(RichText::new("Top up to keep editing with the agent. Packs never expire.").size(12.5).color(pal.text_dim)).wrap());
            ui.add_space(8.0);
            ui.add_enabled_ui(!opening, |ui| {
                let packs = c["packs"].as_array().cloned().unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let w = ((ui.available_width() - 12.0) / 3.0).floor();
                    for p in packs {
                        let (plan, credits, usd) = (p["plan"].as_str().unwrap_or("").to_string(), p["credits"].as_f64().unwrap_or(0.0), p["usd"].as_u64().unwrap_or(0));
                        if pack_tile(ui, w, &thousands(credits), &format!("${usd}")).clicked() {
                            self.buy(&plan);
                        }
                    }
                });
                if !pro {
                    ui.add_space(6.0);
                    let monthly = thousands(c["monthlyCredits"].as_f64().unwrap_or(400.0));
                    if plan_card(ui, &pro_label(), &format!("{monthly} credits a month and every export option")).clicked() {
                        self.buy("pro");
                    }
                }
            });
        });
    }

    /// Balance, then Pro, the top-up packs, and the account at the bottom.
    fn credits_menu(&mut self, ui: &mut egui::Ui) {
        let pal = theme::p();
        let Some(c) = self.credits.clone() else { return };
        let num = |k: &str| c[k].as_f64().unwrap_or(0.0);
        let (pro, staff) = (c["pro"].as_bool() == Some(true), c["staff"].as_bool() == Some(true));
        ui.set_width(276.0);
        ui.spacing_mut().item_spacing.y = 4.0;

        // balance and plan
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} credits", thousands(num("credits")))).size(19.0).strong().color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Staff: on the backend's AGENT_STAFF_EMAILS list (the agent without a balance)
                let plan = if pro { "Pro" } else if staff { "Staff" } else { "Free" };
                egui::Frame::NONE.fill(pal.card_3).corner_radius(CornerRadius::same(widgets::BUTTON_RADIUS)).inner_margin(egui::Margin::symmetric(7, 2)).show(ui, |ui| {
                    ui.label(RichText::new(plan).size(11.5).color(if pro { pal.accent_hover } else { pal.text_dim }));
                });
            });
        });
        // where the balance comes from: free credits (spent first), Pro's month, top-ups
        let mut parts = Vec::new();
        if num("trial") > 0.0 {
            parts.push(format!("{} free", thousands(num("trial"))));
        }
        if pro {
            parts.push(format!("{} this month", thousands(num("monthly"))));
        }
        if num("topup") > 0.0 {
            parts.push(format!("{} top-up", thousands(num("topup"))));
        }
        let detail = if parts.is_empty() { "About 1¢ of Claude each".to_string() } else { parts.join(" · ") };
        ui.label(RichText::new(detail).size(12.0).color(pal.text_faint));

        if !pro {
            section_label(ui, "PLAN");
            let monthly = thousands(num("monthlyCredits"));
            if plan_card(ui, &pro_label(), &format!("{monthly} credits a month and every export option")).clicked() {
                self.buy("pro");
                ui.close();
            }
        }

        {
            section_label(ui, "TOP UP · NEVER EXPIRES");
            let packs = c["packs"].as_array().cloned().unwrap_or_default();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let w = ((ui.available_width() - 12.0) / 3.0).floor();
                for p in packs {
                    let (plan, credits, usd) = (p["plan"].as_str().unwrap_or("").to_string(), p["credits"].as_f64().unwrap_or(0.0), p["usd"].as_u64().unwrap_or(0));
                    if pack_tile(ui, w, &thousands(credits), &format!("${usd}")).clicked() {
                        self.buy(&plan);
                        ui.close();
                    }
                }
            });
        }

        ui.add_space(4.0);
        ui.separator();
        self.account_ui(ui);
    }

    fn settings(&mut self) -> &mut Settings {
        self.settings.get_or_insert_with(|| settings_path().map(|p| Settings::load(&p)).unwrap_or_default())
    }

    fn save_settings(&mut self) -> Result<(), String> {
        let s = self.settings().clone();
        let path = settings_path().ok_or("no home folder")?;
        s.save(&path).map_err(|e| e.to_string())
    }

    /// Attach images and videos to the message being written.
    pub fn add_files(&mut self, files: &[PathBuf]) {
        for f in files {
            if !sf_services::attach::accepts(f) {
                self.log.push(Entry::Note(format!("{} was not attached: the agent takes images and videos.", file_name(f))));
            } else if self.files.contains(f) {
                continue;
            } else if self.files.len() >= MAX_FILES {
                self.log.push(Entry::Note(format!("A message can carry {MAX_FILES} files; {} was not attached.", file_name(f))));
            } else {
                self.files.push(f.clone());
            }
        }
    }

    /// The queued messages go back to the field (after what is typed there), so a failed or
    /// stopped answer does not set off the requests that were meant to follow it.
    fn hold_queue(&mut self) {
        let mut parts: Vec<String> = vec![];
        for r in std::mem::take(&mut self.queue) {
            parts.push(r.text);
            self.add_files(&r.files);
        }
        if !self.input.trim().is_empty() {
            parts.insert(0, self.input.trim().to_string());
        }
        self.input = parts.join("\n\n");
        self.queue_held = true;
        self.log.push(Entry::Note("The queued messages were not sent: they are back in the message field.".into()));
    }

    /// Send the message in the field, or queue it while the agent is working or cannot be
    /// reached.
    fn send_or_queue(&mut self, ed: &mut Editor, ctx: &egui::Context) {
        let mut request = Request { text: self.input.trim().to_string(), files: self.files.clone() };
        if request.text.is_empty() {
            if request.files.is_empty() {
                return;
            }
            request.text = "See the attached files.".into();
        }
        if self.job.is_some() || self.away.is_some() {
            self.queue_held &= self.away.is_none();
            self.queue.push_back(request);
            self.input.clear();
            self.files.clear();
            return;
        }
        self.queue_held = false;
        if self.send(ed, ctx, request) {
            self.input.clear();
            self.files.clear();
        }
    }

    /// The open project as the agent's tools see it.
    fn workspace(&self, ed: &Editor, host: Option<Arc<dyn sf_agent::Host>>) -> Workspace {
        Workspace {
            project: ed.session.pkg.project.clone(),
            words: ed.session.captions.lines.iter().flat_map(|l| l.words.iter().cloned()).collect(),
            auto_zooms: ed.session.auto_zooms(),
            activity: {
                let t = &ed.session.cursor_track;
                let clicks: Vec<f64> = t.clicks.iter().filter(|c| c.down).map(|c| c.time_ms).collect();
                let moves: Vec<f64> = t.samples.iter().map(|s| s.time_ms).collect();
                (!t.key_downs.is_empty() || !clicks.is_empty() || !moves.is_empty()).then(|| sf_agent::activity::Activity::from_events(&t.key_downs, &clicks, &moves, ed.session.source.duration_ms))
            },
            seek_to: None,
            content_px: crate::masks::content_px(ed),
            audio_tracks: crate::audio::AudioPlayer::available_tracks(&ed.session),
            host,
            actions: vec![],
            earlier: self.earlier.clone(),
            user_text: String::new(),
            chat_text: String::new(),
        }
    }

    /// Make one of the edits that need no AI, as one undo step.
    fn run_quick(&mut self, ed: &mut Editor, quick: Quick) {
        let mut ws = self.workspace(ed, None);
        self.log.push(Entry::User(quick.label().into()));
        match quick.run(&mut ws) {
            Ok(done) => {
                self.earlier.push(ed.session.pkg.project.clone());
                ed.edit(move |p| *p = ws.project);
                ed.set_status("Edit applied · ⌘Z undoes it");
                self.log.push(Entry::Assistant(done));
            }
            Err(why) => self.log.push(Entry::Note(why)),
        }
    }

    /// Says that the agent cannot be reached (pinned above the conversation).
    fn away_notice(ui: &mut egui::Ui, away: &Away) {
        let pal = theme::p();
        egui::Frame::NONE.fill(pal.card_2).corner_radius(CornerRadius::same(widgets::BUTTON_RADIUS)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(away.title()).size(14.0).color(pal.text));
            ui.add(egui::Label::new(RichText::new(away.message()).size(12.5).color(pal.text_dim)).wrap());
        });
    }

    /// Shown while the agent cannot be reached: the edits that work without it. Returns the
    /// edit that was clicked.
    fn away_ui(&self, ui: &mut egui::Ui, away: &Away) -> Option<Quick> {
        let pal = theme::p();
        let mut clicked = None;
        section_label(ui, if away.offline { "EDITS THAT WORK OFFLINE" } else { "EDITS THAT WORK WITHOUT IT" });
        for q in Quick::ALL {
            let b = egui::Button::new(RichText::new(q.label()).size(13.0).color(pal.text_dim)).fill(pal.card_2).corner_radius(CornerRadius::same(widgets::BUTTON_RADIUS)).wrap();
            if ui.add_enabled(self.job.is_none(), b).clicked() {
                clicked = Some(q);
            }
        }
        clicked
    }

    /// Start a turn with `request`. False when it could not start.
    fn send(&mut self, ed: &mut Editor, ctx: &egui::Context, request: Request) -> bool {
        if request.text.is_empty() || self.job.is_some() {
            return false;
        }
        let settings = self.settings().clone();
        let route = match route() {
            Ok(r) => r,
            Err(e) => {
                self.log.push(Entry::Error(e));
                return false;
            }
        };
        self.notice = None;
        if !request.files.is_empty() {
            self.log.push(Entry::Files(request.files.iter().map(|f| file_name(f)).collect::<Vec<_>>().join(", ")));
        }
        self.log.push(Entry::User(request.text.clone()));
        let workspace = self.workspace(ed, Some(Arc::new(new_host(ed, ctx))));
        let context = editor_context(ed);
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let Request { text, files } = request.clone();
        let (stop, mut conversation, ctx) = (cancel.clone(), self.conversation.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mut ws = workspace;
            // read here: a large image or a video takes a moment
            match files.iter().map(|f| sf_services::attach::load(f)).collect::<Result<Vec<_>, _>>() {
                Ok(files) => conversation.attach(&files),
                Err(e) => {
                    let _ = tx.send(Msg::Event(Event::Error(e)));
                    let _ = tx.send(Msg::Done(conversation));
                    ctx.request_repaint();
                    return;
                }
            }
            let conv = sf_agent::run_turn(&route, &settings, conversation, &mut ws, &text, &context, &stop, |e| {
                let _ = tx.send(Msg::Event(e));
                ctx.request_repaint();
            });
            let _ = tx.send(Msg::Done(conv));
            ctx.request_repaint();
        });
        let before = ed.session.pkg.project.clone();
        self.job = Some(Job { rx, cancel, applied: before.clone(), before, overridden: false, request, offline: false });
        true
    }

    /// Apply what the running turn sent since the last frame. Called every frame, whichever
    /// sidebar page is open.
    pub fn poll(&mut self, ed: &mut Editor, ctx: &egui::Context) {
        // the plan is checked even while another section is open
        self.poll_billing();
        if self.credits.is_none() && self.away.is_none() {
            self.fetch_credits();
        }
        // the agent cannot be reached: look again now and then, and keep the frames coming while
        // a message waits for it
        if let Some(away) = &self.away {
            if self.credits_rx.is_none() && std::time::Instant::now() >= away.next_check {
                self.fetch_credits();
            }
            if !self.queue.is_empty() {
                ctx.request_repaint_after(std::time::Duration::from_secs(1));
            }
        }
        // spoken words go to the field, to be read over before they are sent
        if !(ed.sidebar_open && ed.section == crate::sidebar::Section::Agent) && matches!(self.dictation.state(), State::Listening { .. }) {
            self.dictation.cancel(); // never listen where it does not show
        }
        match self.dictation.poll(&ed.transcribe.language) {
            Some(Ok(said)) => {
                if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
                    self.input.push(' ');
                }
                self.input.push_str(&said);
                self.focus_input = true;
            }
            Some(Err(e)) => self.log.push(Entry::Note(e)),
            None => {}
        }
        // the next queued message, once the one before it is done (whichever page is open)
        if self.job.is_none() && !self.queue_held && self.away.is_none() {
            if let Some(next) = self.queue.pop_front() {
                self.send(ed, ctx, next);
            }
        }
        let Some(job) = self.job.as_mut() else { return };
        let mut done = None;
        loop {
            match job.rx.try_recv() {
                Ok(Msg::Event(Event::Changed(p))) => {
                    if job.overridden {
                        continue;
                    }
                    if !same_edit(&ed.session.pkg.project, &job.applied) {
                        job.overridden = true;
                        job.cancel.store(true, Ordering::Relaxed);
                        self.log.push(Entry::Note("Stopped: the project was edited by hand. Your edit is kept.".into()));
                        continue;
                    }
                    ed.apply_agent_project(*p);
                    job.applied = ed.session.pkg.project.clone();
                }
                Ok(Msg::Event(Event::Seek(t))) => ed.seek(t),
                Ok(Msg::Event(Event::Action(Action::OpenExport))) => ed.export.open = true,
                Ok(Msg::Event(Event::Action(Action::Transcribe { language }))) => {
                    if !ed.transcribe.is_running() {
                        if let Some(l) = language {
                            ed.transcribe.language = l;
                        }
                        ed.save_if_dirty();
                        ed.transcribe.start(ed.path.clone());
                    }
                }
                // the panel shows plain text: Markdown's bold marks would show as they are
                Ok(Msg::Event(Event::Text(t))) => self.log.push(Entry::Assistant(t.replace("**", ""))),
                Ok(Msg::Event(Event::Step { summary, failed })) => self.log.push(Entry::Step { text: summary, failed }),
                Ok(Msg::Event(Event::Usage(u))) => self.usage.add(u),
                Ok(Msg::Event(Event::Credits(c))) => self.credits = Some(c),
                Ok(Msg::Event(Event::Error(e))) if e == sf_agent::client::OFFLINE => {
                    job.offline = true;
                    self.away = Some(Away::new(true));
                }
                Ok(Msg::Event(Event::Error(e))) => self.log.push(Entry::Error(e)),
                Ok(Msg::Done(conv)) => {
                    done = Some(Some(conv));
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    done = Some(None);
                    break;
                }
            }
        }
        let Some(conv) = done else { return };
        let job = self.job.take().expect("job");
        if job.offline && !job.overridden && !job.cancel.load(Ordering::Relaxed) && matches!(self.log.last(), Some(Entry::User(t)) if *t == job.request.text) && self.requeued.as_ref() != Some(&job.request) {
            // nothing came of it: it goes first in the queue, to be sent once reconnected, and
            // the conversation stays as it was before
            self.log.pop();
            if !job.request.files.is_empty() {
                self.log.pop(); // their names
            }
            self.requeued = Some(job.request.clone());
            self.queue.push_front(job.request);
            return;
        }
        self.requeued = None;
        if job.offline {
            self.log.push(Entry::Note("The connection dropped before the agent was done. What it changed so far is kept; ask again to carry on.".into()));
        } else {
            self.fetch_credits();
        }
        let failed = conv.is_none() || job.offline || job.overridden || job.cancel.load(Ordering::Relaxed) || matches!(self.log.last(), Some(Entry::Error(_)));
        match conv {
            Some(c) => self.conversation = c,
            None => self.log.push(Entry::Error("The agent stopped unexpectedly.".into())),
        }
        if failed && !self.queue.is_empty() {
            self.hold_queue();
        } else if !self.queue.is_empty() {
            // the next frame sends it
            ctx.request_repaint();
        }
        let now = &ed.session.pkg.project;
        if !job.overridden && !same_edit(&job.before, now) {
            let (b, n) = (&job.before.scenes[0], &now.scenes[0]);
            let audio_changed = job.before.config.audio != now.config.audio || b.voice_overs != n.voice_overs || b.extra != n.extra;
            self.earlier.push(job.before.clone());
            ed.commit_live_edit(job.before);
            if audio_changed {
                ed.reload_audio();
            }
            ed.set_status("Agent edits applied · ⌘Z undoes them");
        }
    }

    pub fn ui(&mut self, ed: &mut Editor, ui: &mut egui::Ui) {
        let pal = theme::p();
        self.poll_billing();
        self.poll_claim();
        if std::mem::take(&mut self.license_changed) {
            ed.export.license = sf_license::load_saved().map(|k| sf_license::verify(&k)).unwrap_or_else(|| sf_license::Status::Invalid("no key".into()));
        }
        // the license changed outside this panel (bought or signed in from Export): fetch the
        // plan again, keeping the chat
        // (a fetch already running is left to finish; the next frame asks again)
        let generation = sf_license::license_generation();
        match self.license_seen {
            None => self.license_seen = Some(generation),
            Some(seen) if seen != generation && self.credits_rx.is_none() => {
                self.license_seen = Some(generation);
                self.credits = None;
                self.away = None;
                self.fetch_credits();
            }
            _ => {}
        }
        if self.credits.is_none() && self.away.is_none() {
            self.fetch_credits();
        }
        if self.away.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        if self.claim_until.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
        if self.credits_rx.is_some() || self.restore_rx.is_some() || self.checkout_rx.is_some() || self.account_rx.is_some() || self.sign_in.as_ref().is_some_and(|s| s.rx.is_some()) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let (mark, _) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::hover());
            widgets::paint_icon(ui.painter(), mark, widgets::Icon::Agent, pal.text);
            ui.label(RichText::new("Agent").size(16.0).color(pal.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let can_reset = !self.log.is_empty() && self.job.is_none();
                if ui.add_enabled_ui(can_reset, |ui| widgets::icon_button(ui, widgets::Icon::Restart, 16.0, "Clear chat")).inner.clicked() {
                    self.conversation = Conversation::default();
                    self.earlier.clear();
                    self.log.clear();
                    self.usage = Usage::default();
                }
                if let Some(n) = self.credits.as_ref().filter(|_| self.away.is_none()).and_then(|c| c["credits"].as_f64()) {
                    let colour = if n <= 0.0 { pal.danger } else { pal.text_dim };
                    let chip = ui.add(egui::Button::new(RichText::new(credits_label(n)).size(12.0).color(colour)).fill(pal.card_2).corner_radius(CornerRadius::same(widgets::BUTTON_RADIUS))).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Agent credits: plan, Pro and top-ups");
                    let frame = egui::Frame::menu(ui.style()).fill(pal.card).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(8));
                    egui::Popup::menu(&chip).frame(frame).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| self.credits_menu(ui));
                }
            });
        });

        // the chat for everyone: free credits first, top-ups or Pro from the credits button
        let away = self.away.clone();
        if self.credits.is_none() && away.is_none() {
            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Checking your plan…").size(13.0).color(pal.text_dim));
            });
            return;
        }

        if let Some(away) = &away {
            Self::away_notice(ui, away);
            ui.add_space(8.0);
        }

        // the composer's height from the last frame (it grows with the text)
        let composer_h = if self.composer_h > 0.0 { self.composer_h } else { 110.0 } + 8.0;
        let log_h = (ui.available_height() - composer_h).max(80.0);
        let mut suggestion = None;
        let mut quick = None;
        egui::ScrollArea::vertical().id_salt("agent_log").max_height(log_h).auto_shrink([false, false]).stick_to_bottom(away.is_none() || !self.log.is_empty()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if self.log.is_empty() && away.is_none() {
                if let Some(n) = &self.notice {
                    ui.label(RichText::new(n).size(12.5).color(pal.accent_hover));
                }
                widgets::hint(ui, "Ask for an edit in your own words. The agent reads the timeline and the transcript, makes the change, and you see it on the timeline as it works. ⌘Z undoes a whole answer.");
                ui.add_space(4.0);
                for s in SUGGESTIONS {
                    let b = egui::Button::new(RichText::new(s).size(13.0).color(pal.text_dim)).fill(pal.card_2).corner_radius(CornerRadius::same(widgets::BUTTON_RADIUS)).wrap();
                    if ui.add(b).clicked() {
                        suggestion = Some(s.to_string());
                    }
                }
            }
            for e in &self.log {
                match e {
                    Entry::User(t) => {
                        egui::Frame::NONE.fill(pal.card_3).corner_radius(CornerRadius::same(widgets::BUTTON_RADIUS)).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            crate::shaped::label(ui, t, 14.0, pal.text);
                        });
                    }
                    Entry::Files(names) => {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                            widgets::paint_icon(ui.painter(), rect, widgets::Icon::Media, pal.text_dim);
                            ui.add(egui::Label::new(RichText::new(names).size(12.5).color(pal.text_dim)).truncate()).on_hover_text(names);
                        });
                    }
                    Entry::Assistant(t) => {
                        crate::shaped::label(ui, t, 14.0, pal.text);
                    }
                    Entry::Step { text, failed } => {
                        ui.horizontal_wrapped(|ui| {
                            let colour = if *failed { pal.danger } else { pal.text_faint };
                            let (rect, _) = ui.allocate_exact_size(vec2(10.0, 14.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 2.5, if *failed { pal.danger } else { pal.accent_hover });
                            ui.add(egui::Label::new(RichText::new(text).size(12.5).color(colour)).wrap());
                        });
                    }
                    Entry::Error(t) => {
                        ui.add(egui::Label::new(RichText::new(t).size(13.0).color(pal.danger)).wrap());
                    }
                    Entry::Note(t) => {
                        ui.add(egui::Label::new(RichText::new(t).size(13.0).color(pal.text_dim)).wrap());
                    }
                }
            }
            if let Some(away) = &away {
                quick = self.away_ui(ui, away);
            }
            let out = self.job.is_none() && away.is_none() && self.credits.as_ref().and_then(|c| c["credits"].as_f64()).is_some_and(|n| n <= 0.0);
            if out {
                self.out_of_credits_ui(ui);
            }
            if let Some(job) = &self.job {
                ui.horizontal(|ui| {
                    working_dots(ui);
                    if job.cancel.load(Ordering::Relaxed) {
                        ui.label(RichText::new("Stopping after this step").size(12.5).color(pal.text_faint));
                    }
                });
            }
        });
        if let Some(s) = suggestion {
            if self.send(ed, ui.ctx(), Request { text: s, files: vec![] }) {
                self.input.clear();
            }
        }
        if let Some(q) = quick {
            self.run_quick(ed, q);
        }

        // ── composer: one card: the message, and under it attach, the microphone, the model and Send ──
        ui.add_space(8.0);
        let top = ui.cursor().top();
        // queued messages, right above the field they were typed in (counted in the composer's
        // height, so the chat above leaves room): one line each, × takes one out
        let mut remove = None;
        for (i, q) in self.queue.iter().enumerate() {
            egui::Frame::NONE.fill(pal.card_2).corner_radius(CornerRadius::same(widgets::BUTTON_RADIUS)).inner_margin(egui::Margin::symmetric(10, 5)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if away.is_some() { "Sends when reconnected" } else if i == 0 { "Next" } else { "Queued" }).size(11.0).color(pal.text_faint));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::icon_button(ui, widgets::Icon::Close, 12.0, "Remove from the queue").clicked() {
                            remove = Some(i);
                        }
                        ui.add(egui::Label::new(RichText::new(&q.text).size(13.0).color(pal.text_dim)).truncate()).on_hover_text(&q.text);
                    });
                });
            });
            ui.add_space(4.0);
        }
        if let Some(i) = remove {
            self.queue.remove(i);
        }
        let id = egui::Id::new("agent_input");
        let focused = ui.memory(|m| m.has_focus(id));
        // Enter sends, Shift+Enter starts a new line (consume_key ignores an extra Shift, so
        // it is checked first and the key left to the text box)
        let mut send = focused && ui.input_mut(|i| !i.modifiers.shift && i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        // the window layer pastes text only, and says nothing of a picture: when ⌘V comes up with no
        // text on the clipboard, look for one
        if focused && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::V, pressed: false, modifiers, .. } if modifiers.command))) {
            if let Some(p) = clipboard_image() {
                self.add_files(&[p]);
            }
        }
        if std::mem::take(&mut self.toggle_voice) {
            match self.dictation.state() {
                State::Idle => self.start_dictation(ed),
                State::Listening { .. } => self.finish_dictation(ed),
                _ => {}
            }
        }
        if !matches!(self.dictation.state(), State::Idle) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.dictation.cancel();
        }
        let speech = self.dictation.state();
        if matches!(speech, State::Listening { .. }) && std::mem::take(&mut send) {
            // Enter while speaking ends the speaking; the next one sends the words
            self.finish_dictation(ed);
        }
        let ready = !self.input.trim().is_empty() || !self.files.is_empty();
        let hint = if self.job.is_some() { "The agent is working… Enter queues your next request" } else if away.is_some() { "Type a request: it is sent when the agent is back" } else { "Type your prompt here, e.g. cut the first 5 seconds" };
        let card_left = ui.cursor().left();
        egui::Frame::NONE
            .fill(pal.card_2)
            .stroke(Stroke::new(1.0, if focused { pal.text_faint } else { pal.border }))
            .corner_radius(CornerRadius::same(theme::RADIUS_SM))
            .inner_margin(egui::Margin { left: 12, right: 8, top: 10, bottom: 8 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut remove = None;
                for (i, f) in self.files.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), egui::Sense::hover());
                        widgets::paint_icon(ui.painter(), rect, widgets::Icon::Media, pal.text_dim);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::icon_button(ui, widgets::Icon::Close, 12.0, "Remove").clicked() {
                                remove = Some(i);
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(file_name(f)).size(12.5).color(pal.text_dim)).truncate()).on_hover_text(f.display().to_string());
                            });
                        });
                    });
                }
                if let Some(i) = remove {
                    self.files.remove(i);
                }
                let status = match speech {
                    State::Idle => None,
                    State::Listening { elapsed_ms, .. } => Some(format!("Listening… {}", fmt_ms(elapsed_ms))),
                    State::Downloading { percent } => Some(format!("Getting the speech model, the first time only… {percent}%")),
                    State::Writing => Some("Writing it down…".to_string()),
                };
                if let Some(status) = status {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                    ui.horizontal(|ui| {
                        if let State::Listening { level, .. } = speech {
                            let (bar, _) = ui.allocate_exact_size(vec2(36.0, 4.0), egui::Sense::hover());
                            ui.painter().rect_filled(bar, CornerRadius::same(2), pal.card_3);
                            ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * level), CornerRadius::same(2), pal.accent);
                        }
                        ui.add(egui::Label::new(RichText::new(status).size(12.5).color(pal.text_dim)).wrap());
                    });
                }
                // grows with the text, then scrolls
                egui::ScrollArea::vertical().id_salt("agent_input_scroll").max_height(180.0).show(ui, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut self.input)
                            .id(id)
                            // plain Enter is taken above to send; Shift+Enter is the new line
                            .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter))
                            .desired_rows(4)
                            .desired_width(f32::INFINITY)
                            .frame(egui::Frame::NONE)
                            .margin(egui::Margin::ZERO)
                            .font(egui::FontId::proportional(14.0))
                            .text_color(pal.text)
                            .hint_text(RichText::new(hint).color(pal.text_faint)),
                    );
                    if self.focus_input {
                        resp.request_focus();
                        self.focus_input = false;
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.set_min_height(30.0);
                    // the icons' own margins keep them apart, and line the first up with the text
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(-6.0);
                    if widgets::icon_button(ui, widgets::Icon::Media, 16.0, "Attach images or videos, as an example or to use in the video. You can also drop an image here or paste a screenshot.").clicked() {
                        if let Some(files) = rfd::FileDialog::new().add_filter("Images and videos", &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov", "m4v", "webm"]).pick_files() {
                            self.add_files(&files);
                            self.focus_input = true;
                        }
                    }
                    match self.dictation.state() {
                        State::Idle => {
                            if widgets::icon_button(ui, widgets::Icon::Mic, 16.0, "Speak your request (⌘⇧L). It is turned into text on this computer.").clicked() {
                                self.start_dictation(ed);
                            }
                        }
                        State::Listening { .. } => {
                            if widgets::icon_button_tinted(ui, widgets::Icon::Check, 16.0, "Done speaking (⌘⇧L or Enter) · Esc cancels", pal.accent).clicked() {
                                self.finish_dictation(ed);
                            }
                        }
                        State::Downloading { .. } | State::Writing => {
                            if widgets::icon_button(ui, widgets::Icon::Close, 14.0, "Cancel (Esc)").clicked() {
                                self.dictation.cancel();
                            }
                        }
                    }
                    ui.add_space(4.0);
                    self.model_menu(ui, card_left);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        match &self.job {
                            Some(job) => {
                                if square_button(ui, widgets::Icon::Stop, true, "Stop (the step in progress finishes first; queued messages wait)").clicked() {
                                    job.cancel.store(true, Ordering::Relaxed);
                                }
                                if ready && square_button(ui, widgets::Icon::ArrowUp, false, "Queue: runs when the agent is done (Enter)").clicked() {
                                    send = true;
                                }
                            }
                            None => {
                                if square_button(ui, widgets::Icon::ArrowUp, ready, "Send (Enter) · Shift+Enter for a new line").clicked() && ready {
                                    send = true;
                                }
                            }
                        }
                    });
                });
            });
        if self.usage.input_tokens + self.usage.output_tokens > 0 {
            let tokens = self.usage.input_tokens + self.usage.output_tokens + self.usage.cache_read_tokens + self.usage.cache_write_tokens;
            let tip = format!("{} input, {} output, {} cached tokens, at list price", self.usage.input_tokens + self.usage.cache_write_tokens, self.usage.output_tokens, self.usage.cache_read_tokens);
            ui.add_space(4.0);
            // a small caption, right-aligned like the composer's send button
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(format!("{} tokens · {}", compact(tokens), dollars(self.usage.cost_usd))).size(11.0).color(pal.text_faint)).truncate()).on_hover_text(format!("This chat: {tip}"));
                });
            });
        }
        ui.add_space(2.0);
        self.composer_h = ui.cursor().top() - top;
        if send {
            self.send_or_queue(ed, ui.ctx());
        }
    }

    fn start_dictation(&mut self, ed: &Editor) {
        if let Err(e) = self.dictation.start(ed.voice_mic.as_ref()) {
            self.log.push(Entry::Note(e));
        }
    }

    fn finish_dictation(&mut self, ed: &Editor) {
        if let Err(e) = self.dictation.finish(&ed.transcribe.language) {
            self.log.push(Entry::Note(e));
        }
    }

    /// "Auto ⌄" button in the message card, with the models in a menu lined up with
    /// the card (`card_left`): it would not fit beside the button.
    fn model_menu(&mut self, ui: &mut egui::Ui, card_left: f32) {
        let pal = theme::p();
        let current = self.settings().choice();
        let label = if current == sf_agent::client::AUTO { "Auto".to_string() } else { sf_agent::client::short_label(&current) };
        let font = egui::FontId::proportional(12.5);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.painter().layout_no_wrap(label.clone(), font.clone(), pal.text).size().x + 32.0, 24.0), egui::Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Model");
        let fg = if resp.hovered() || resp.is_pointer_button_down_on() { pal.text } else { pal.text_dim };
        let galley = ui.painter().layout_no_wrap(label, font, fg);
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(widgets::BUTTON_RADIUS), pal.card_3);
        painter.galley(egui::pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0), galley, fg);
        widgets::paint_icon(painter, egui::Rect::from_center_size(egui::pos2(rect.right() - 12.0, rect.center().y), vec2(8.0, 8.0)), widgets::Icon::ChevronDown, fg);
        let mut chosen = None;
        // opaque: the theme's glass menus let the composer's text show through
        let frame = egui::Frame::menu(ui.style()).fill(theme::p().card).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(4));
        let anchor = rect.with_min_x(card_left);
        egui::Popup::menu(&resp).anchor(anchor).align(egui::RectAlign::TOP_START).frame(frame).show(|ui| {
            use sf_agent::client::{auto_model, credit_rate, models, short_label, AUTO};
            ui.spacing_mut().item_spacing.y = 2.0;
            let (head, _) = ui.allocate_exact_size(vec2(MODEL_ROW_W, 22.0), egui::Sense::hover());
            let small = egui::FontId::proportional(10.5);
            ui.painter().text(egui::pos2(head.left() + 10.0, head.center().y), egui::Align2::LEFT_CENTER, "MODEL", small.clone(), pal.text_faint);
            ui.painter().text(egui::pos2(head.right() - 10.0, head.center().y), egui::Align2::RIGHT_CENTER, "CREDITS", small, pal.text_faint);
            let mut row = |ui: &mut egui::Ui, id: &str, name: &str, hint: &str, credits: &str| {
                if model_row(ui, name, hint, credits, id == current).clicked() {
                    chosen = Some(id.to_string());
                    ui.close();
                }
            };
            let auto = auto_model();
            row(ui, AUTO, "Auto", &format!("Recommended · now {}", short_label(&auto.id)), "");
            let (line, _) = ui.allocate_exact_size(vec2(MODEL_ROW_W, 7.0), egui::Sense::hover());
            ui.painter().hline(line.shrink2(vec2(10.0, 0.0)).x_range(), line.center().y, Stroke::new(1.0, pal.border));
            // credits next to the model that uses the most
            let most = models().iter().map(|m| credit_rate(&m.id)).fold(0.0, f64::max);
            for m in models() {
                row(ui, &m.id, &short_label(&m.id), &m.hint, &credit_share(credit_rate(&m.id) / most));
            }
        });
        if let Some(id) = chosen {
            self.settings().model = id;
            if let Err(e) = self.save_settings() {
                self.log.push(Entry::Error(format!("Could not save the model choice: {e}")));
            }
        }
    }
}

/// `38587` → `38.6K`, `1250000` → `1.3M`.
fn compact(n: u64) -> String {
    let (v, unit) = match n {
        0..=999 => return n.to_string(),
        1_000..=999_999 => (n as f64 / 1e3, "K"),
        _ => (n as f64 / 1e6, "M"),
    };
    let s = format!("{v:.1}");
    format!("{}{unit}", s.strip_suffix(".0").unwrap_or(&s))
}

/// `0.0412` → `$0.04`; less than a cent → `<$0.01`.
fn dollars(usd: f64) -> String {
    if usd < 0.005 {
        "<$0.01".into()
    } else {
        format!("${usd:.2}")
    }
}

/// Three dots that pulse one after another while the agent works.
fn working_dots(ui: &mut egui::Ui) {
    let pal = theme::p();
    let (rect, _) = ui.allocate_exact_size(vec2(30.0, 16.0), egui::Sense::hover());
    let t = ui.input(|i| i.time);
    for k in 0..3 {
        // each dot brightens and lifts a little, a third of a cycle after the one before
        let phase = ((t * 4.0 - k as f64 * 0.9).sin() * 0.5 + 0.5) as f32;
        let centre = egui::pos2(rect.left() + 5.0 + k as f32 * 9.0, rect.center().y - phase * 2.0);
        ui.painter().circle_filled(centre, 2.8, pal.text_faint.lerp_to_gamma(pal.text, phase));
    }
    ui.ctx().request_repaint();
}

const MODEL_ROW_W: f32 = 254.0;

/// How many credits a model uses next to the one that uses the most: `Full`, `1/2`, `1/40`.
fn credit_share(share: f64) -> String {
    match (1.0 / share).round() {
        n if n > 1.0 && n.is_finite() => format!("1/{n}"),
        _ => "Full".into(),
    }
}

/// A row of the model menu: a check on the chosen one, its name over what it is good for, and
/// its use of credits on the right.
fn model_row(ui: &mut egui::Ui, name: &str, hint: &str, credits: &str, selected: bool) -> egui::Response {
    let pal = theme::p();
    let (rect, resp) = ui.allocate_exact_size(vec2(MODEL_ROW_W, 44.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if selected || resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(widgets::BUTTON_RADIUS), if resp.hovered() { pal.card_3 } else { pal.card_2 });
    }
    if selected {
        widgets::paint_icon(ui.painter(), egui::Rect::from_center_size(egui::pos2(rect.left() + 16.0, rect.center().y), vec2(12.0, 12.0)), widgets::Icon::Check, pal.accent_hover);
    }
    let x = rect.left() + 32.0;
    let text = ui.painter().with_clip_rect(rect.with_max_x(rect.right() - 52.0));
    text.text(egui::pos2(x, rect.top() + 14.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(14.0), pal.text);
    text.text(egui::pos2(x, rect.top() + 31.0), egui::Align2::LEFT_CENTER, hint, egui::FontId::proportional(11.5), pal.text_dim);
    ui.painter().text(egui::pos2(rect.right() - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, credits, egui::FontId::proportional(12.5), pal.text_dim);
    resp
}

/// Square icon button in the composer: accent for Send (when there is text) and Stop, quiet
/// when there is nothing to send.
fn square_button(ui: &mut egui::Ui, icon: widgets::Icon, primary: bool, tip: &str) -> egui::Response {
    let pal = theme::p();
    let (rect, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), egui::Sense::click());
    let (fill, fg) = match (primary, resp.hovered()) {
        (true, true) => (pal.accent_hover, pal.clip_text),
        (true, false) => (pal.accent, pal.clip_text),
        (false, true) => (pal.card_3, pal.text),
        (false, false) => (pal.card_3, pal.text_dim),
    };
    ui.painter().rect_filled(rect, CornerRadius::same(widgets::BUTTON_RADIUS), fill);
    // the stop square fills less of its box than the arrow: draw it larger so both read the same
    let size = if icon == widgets::Icon::Stop { 18.0 } else { 14.0 };
    widgets::paint_icon(ui.painter(), egui::Rect::from_center_size(rect.center(), vec2(size, size)), icon, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::{compact, credit_share, dollars, thousands};

    #[test]
    fn usage_reads_short() {
        assert_eq!([1.0, 0.5, 0.025].map(credit_share), ["Full", "1/2", "1/40"]);
        assert_eq!(compact(812), "812");
        assert_eq!(compact(38_587), "38.6K");
        assert_eq!(compact(2_000), "2K");
        assert_eq!(compact(1_270_000), "1.3M");
        assert_eq!(dollars(0.0412), "$0.04");
        assert_eq!(dollars(0.001), "<$0.01");
        assert_eq!((thousands(1979.4), thousands(999.0), thousands(1_250_000.0)), ("1,979".to_string(), "999".to_string(), "1,250,000".to_string()));
    }
}
