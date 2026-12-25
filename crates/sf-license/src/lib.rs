//! License keys gate video export (in the app and from `bs mcp`) and the AI agent panel.
//! Recording, editing, the ElevenLabs voices and share links are free; a key
//! (US$49 once, lifetime) is checked offline against the embedded Ed25519 public key.
//!
//! Key format: `SF1.<base64url payload>.<base64url signature>`, payload JSON:
//! `{ "email": "...", "plan": "monthly" | "lifetime", "expires": "2026-11-12" | null, "issued": "2026-10-12", "device": "<sha-256 hex>" }`
//!
//! One license works on one computer at a time. The backend signs a key for the computer it
//! activates (`device`, see [`device_id`]); [`verify`] only accepts a key bound to this
//! computer, so a copied key file does not export elsewhere, even offline. Keys without a
//! device (issued before device activation) need activating once.
//! (only lifetime keys are sold now; monthly keys from earlier subscriptions stay valid until
//! they expire and keep renewing while the subscription is active)
//!
//! Keys are produced by `bs license sign` with the private key (kept in the payment backend);
//! nothing in the app can mint keys.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use chrono::{NaiveDate, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

/// Public key of the Bastet Studio license issuer (replace with yours before shipping;
/// `bs license keygen` prints a matching pair).
pub const ISSUER_PUBLIC_KEY_B64: &str = "fq9T9G8fJeZSPJtnjCsgO1V0BzXYds8UxAqAEjir4CM";

/// The lifetime license's price, from the synced catalog ("US$49 once").
pub fn price_lifetime() -> String {
    sf_catalog::current().pricing.lifetime.clone()
}

/// Pro's price: export and the AI agent (a monthly key, renewed while subscribed).
pub fn price_pro() -> String {
    sf_catalog::current().pricing.pro.clone()
}

/// Agent credits Pro includes each month.
pub fn monthly_credits() -> u32 {
    sf_catalog::current().pricing.monthly_credits
}

/// Free exports a computer has without a license (the backend's `export-allowance` has the
/// final say).
pub fn free_exports() -> u32 {
    sf_catalog::current().pricing.free_exports
}

pub const PURCHASE_URL: &str = "https://screenforge.studio/pricing.html";

/// Supabase project hosting the edge functions in `backend/` (see backend/README.md).
/// Without the anon key (see below) activation reports a clear error.
pub const SUPABASE_URL: &str = "https://kxpppjdcqkxpybdawxum.supabase.co";
/// The project's public anon key. It is not kept in the source: build.rs takes it from
/// `SF_SUPABASE_ANON_KEY` (a CI secret), `scripts/build-deps.sh` (the Supabase CLI) or
/// `~/Library/Application Support/ScreenForge/supabase-anon-key`.
/// Without it the build works offline and backend calls report that the backend is not set up.
pub const SUPABASE_ANON_KEY: &str = env!("SF_SUPABASE_ANON_KEY");

fn backend_configured() -> bool {
    !SUPABASE_URL.contains("SUPABASE_PROJECT_REF") && !SUPABASE_ANON_KEY.is_empty()
}

/// POST `body` to edge function `name`: the JSON reply, or the HTTP status (0 for a network
/// failure) and a message.
fn request(name: &str, body: serde_json::Value) -> Result<serde_json::Value, (u16, String)> {
    request_within(name, body, 15)
}

fn request_within(name: &str, body: serde_json::Value, secs: u64) -> Result<serde_json::Value, (u16, String)> {
    if !backend_configured() {
        return Err((0, "The license server is not configured in this build.".into()));
    }
    let url = format!("{SUPABASE_URL}/functions/v1/{name}");
    let resp = ureq::post(&url)
        .set("apikey", SUPABASE_ANON_KEY)
        .set("Authorization", &format!("Bearer {SUPABASE_ANON_KEY}"))
        .timeout(std::time::Duration::from_secs(secs))
        .send_json(body);
    match resp {
        Ok(r) => r.into_json().map_err(|e| (0, e.to_string())),
        Err(ureq::Error::Status(code, r)) => Err((code, r.into_json::<serde_json::Value>().ok().and_then(|v| v.get("error").and_then(|e| e.as_str()).map(String::from)).unwrap_or_else(|| format!("server returned {code}")))),
        // the transport error text repeats itself ("Network Error: Network Error: …"): say
        // what happened, keep the cause short
        Err(ureq::Error::Transport(t)) if t.kind() == ureq::ErrorKind::Io || t.kind() == ureq::ErrorKind::ConnectionFailed || t.kind() == ureq::ErrorKind::Dns => {
            Err((0, "You appear to be offline: Bastet Studio could not reach its server. This works again once you are connected.".into()))
        }
        Err(e) => Err((0, format!("The license server did not answer ({}). Try again in a moment.", e.kind()))),
    }
}

/// License calls: a 404 from these functions means there is no license.
fn call_function(name: &str, body: serde_json::Value) -> Result<serde_json::Value, String> {
    request(name, body).map_err(|(code, msg)| if code == 404 { "no license".into() } else { msg })
}

/// Call another Bastet Studio backend function (e.g. the `unsplash` proxy).
pub fn call_backend(name: &str, body: serde_json::Value) -> Result<serde_json::Value, String> {
    call_backend_within(name, body, 15)
}

/// [`call_backend`] for a function that takes long to answer (an ElevenLabs reading).
pub fn call_backend_within(name: &str, body: serde_json::Value, secs: u64) -> Result<serde_json::Value, String> {
    request_within(name, body, secs).map_err(|(code, msg)| if code == 404 { format!("the {name} service is not available yet") } else { msg })
}

/// [`call_backend`] keeping the HTTP status of a refusal (0: no answer), for callers that tell
/// a 404 from the function apart from a missing function.
pub fn call_backend_status(name: &str, body: serde_json::Value) -> Result<serde_json::Value, (u16, String)> {
    request(name, body)
}

/// [`call_backend_status`] for a function that takes long to answer.
pub fn call_backend_status_within(name: &str, body: serde_json::Value, secs: u64) -> Result<serde_json::Value, (u16, String)> {
    request_within(name, body, secs)
}

/// Check in with the backend for the license of the email saved on this computer, without
/// emailing anything: a renewed key is saved, a key that went missing here is fetched again, and
/// when the license was moved to another computer the saved key is removed (`Ok(Some(false))`).
/// `Ok(None)`: no email saved, or no key and no license for this computer either. A network
/// problem is an `Err` and changes nothing, so the key keeps working offline.
pub fn check_in() -> Result<Option<bool>, String> {
    let Some(email) = load_email() else { return Ok(None) };
    let had_key = load_saved().is_some();
    let answer = activate(&email, false)?;
    if had_key && license_gone(&answer) {
        forget().map_err(|e| e.to_string())?;
    }
    Ok(checked_in(had_key, &answer))
}

/// No license for this computer any more (credits only, or moved to another one): a saved key is
/// dropped. An expired key is kept, its owner can still list and delete old links with it.
fn license_gone(answer: &Activation) -> bool {
    !matches!(answer, Activation::Done(_))
}

/// What the backend's answer means for this computer: `Some(true)` a valid key is saved now,
/// `Some(false)` the key it had is no good any more, `None` there was no key to lose.
fn checked_in(had_key: bool, answer: &Activation) -> Option<bool> {
    match answer {
        Activation::Done(status) if status.is_valid() => Some(true),
        _ => had_key.then_some(false),
    }
}

/// Outcome of [`activate`].
#[derive(Debug, Clone, PartialEq)]
pub enum Activation {
    /// This computer is activated: the key was fetched, verified and saved.
    Done(Status),
    /// A 6-digit code was emailed to the license address; finish with [`confirm_code`].
    CodeSent,
    /// This computer is not activated yet and `send_code` was false (nothing was emailed).
    NeedsCode,
    /// Signed in to an email that has bought agent credits but holds no license: the email is
    /// saved (the agent spends its credits), and export stays unlicensed.
    Credits,
}

/// Activate this computer for the license bought with `email`. The backend only returns a key
/// to a computer already activated for that license; otherwise, with `send_code`, it emails a
/// code to the license address that [`confirm_code`] takes. The silent renewal check passes
/// `send_code: false` so it never sends email by itself.
pub fn activate(email: &str, send_code: bool) -> Result<Activation, String> {
    let email = checked_email(email)?;
    let device = device_id().ok_or_else(|| "Bastet Studio cannot identify this computer, so the license cannot be activated.".to_string())?;
    let v = call_function("license-activate", serde_json::json!({ "email": email, "device": device, "send": send_code }))?;
    match v.get("status").and_then(|s| s.as_str()) {
        Some("code_sent") => Ok(Activation::CodeSent),
        Some("verify") => Ok(Activation::NeedsCode),
        _ if credits_only(&v, email) => Ok(Activation::Credits),
        _ => store_key(&v, email).map(Activation::Done),
    }
}

/// A sign-in answer for an email with credits but no license (`{ plan: "credits" }`): saves the
/// email, as the agent's account, and says so.
fn credits_only(v: &serde_json::Value, email: &str) -> bool {
    let yes = v.get("plan").and_then(|p| p.as_str()) == Some("credits") && v.get("key").is_none();
    if yes {
        let _ = save_email(v.get("email").and_then(|e| e.as_str()).filter(|e| !e.is_empty()).unwrap_or(email));
        LICENSE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    yes
}

/// Finish activation with the emailed `code`: verifies and saves the key on success
/// ([`Activation::Credits`] for an email with credits only).
pub fn confirm_code(email: &str, code: &str) -> Result<Activation, String> {
    let email = checked_email(email)?;
    let code: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
    if code.len() != 6 {
        return Err("Enter the 6-digit code from the email.".into());
    }
    let device = device_id().ok_or_else(|| "Bastet Studio cannot identify this computer.".to_string())?;
    let v = call_function("license-activate", serde_json::json!({ "email": email, "device": device, "code": code }))?;
    if credits_only(&v, email) {
        return Ok(Activation::Credits);
    }
    store_key(&v, email).map(Activation::Done)
}

fn checked_email(email: &str) -> Result<&str, String> {
    let email = email.trim();
    if email.is_empty() || !email.contains('@') {
        return Err("Enter the email you used at checkout.".into());
    }
    Ok(email)
}

/// Verify the key in a backend reply and save it (and the email) when valid.
fn store_key(v: &serde_json::Value, email: &str) -> Result<Status, String> {
    let key = v.get("key").and_then(|k| k.as_str()).ok_or_else(|| "no license".to_string())?;
    let status = verify(key);
    if status.is_valid() {
        save(key).map_err(|e| e.to_string())?;
        let _ = save_email(email);
    }
    Ok(status)
}

/// Start a Stripe checkout for `plan` (only "lifetime" is sold) and return the URL to open.
pub fn checkout_url(email: &str, plan: &str) -> Result<String, String> {
    let v = call_function("create-checkout", serde_json::json!({ "email": email.trim(), "plan": plan }))?;
    v.get("url").and_then(|u| u.as_str()).map(String::from).ok_or_else(|| "no checkout url".to_string())
}

/// Start a checkout for a `plan` ("pro", "lifetime", or a credit pack "topup_NN") that signs this computer in by
/// itself once paid: a fresh secret is saved here (see [`pending_claim`]) and only its SHA-256
/// goes to the backend; [`claim_checkout`] then fetches the key. `email` (optional) prefills
/// Checkout, `promo` (optional) is a promotion code; an invalid one is an `Err` with the reason.
pub fn start_checkout(plan: &str, email: Option<&str>, promo: Option<&str>) -> Result<String, String> {
    use rand::RngCore;
    let device = device_id().ok_or_else(|| "Bastet Studio cannot identify this computer.".to_string())?;
    let mut secret = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut secret);
    let secret = hex(&secret);
    let mut body = serde_json::json!({ "plan": plan, "device": device, "claim": hex(&Sha256::digest(secret.as_bytes())) });
    if let Some(e) = email.map(str::trim).filter(|e| e.contains('@')) {
        body["email"] = e.into();
    }
    if let Some(p) = promo.map(str::trim).filter(|p| !p.is_empty()) {
        body["promo"] = p.into();
    }
    let v = call_function("create-checkout", body)?;
    let url = v.get("url").and_then(|u| u.as_str()).map(String::from).ok_or_else(|| "no checkout url".to_string())?;
    // kept on disk, so paying after a restart still activates
    if let Some(p) = claim_file() {
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = write_whole(&p, &secret);
    }
    Ok(url)
}

fn claim_file() -> Option<std::path::PathBuf> {
    key_file().map(|p| p.with_file_name("checkout-claim"))
}

/// A checkout started here that has not activated this computer yet.
pub fn pending_claim() -> bool {
    claim_file().and_then(|p| std::fs::read_to_string(p).ok()).is_some_and(|s| s.trim().len() == 64)
}

fn drop_claim() {
    if let Some(p) = claim_file() {
        let _ = std::fs::remove_file(p);
    }
}

/// Outcome of [`claim_checkout`].
#[derive(Debug, Clone, PartialEq)]
pub enum Claim {
    /// Paid: this computer is activated (key and email saved).
    Done(Status),
    /// Not paid yet: ask again in a moment.
    Pending,
    /// Paid with an address that had a license already: sign in with the emailed code.
    Verify(String),
    /// A credit pack paid with a new address: signed in to its credits (no license).
    Credits,
}

/// Ask whether the checkout from [`start_checkout`] was paid, activating this computer when it
/// was. The saved secret is removed once it is used up (or refused).
pub fn claim_checkout() -> Result<Claim, String> {
    let secret = claim_file().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| s.trim().to_string()).filter(|s| s.len() == 64).ok_or("no checkout")?;
    let device = device_id().ok_or_else(|| "Bastet Studio cannot identify this computer.".to_string())?;
    let v = match request("license-claim", serde_json::json!({ "device": device, "claim": secret })) {
        Ok(v) => v,
        Err((410, msg)) => {
            drop_claim();
            // claimed already, by the agent panel or Export watching the same checkout
            let saved = load_saved().map(|k| verify(&k)).filter(Status::is_valid);
            return saved.map(Claim::Done).ok_or(msg);
        }
        Err((_, msg)) => return Err(msg),
    };
    match v.get("status").and_then(|s| s.as_str()) {
        Some("pending") => Ok(Claim::Pending),
        Some("verify") => {
            drop_claim();
            Ok(Claim::Verify(v.get("email").and_then(|e| e.as_str()).unwrap_or_default().to_string()))
        }
        _ => {
            let email = v.get("email").and_then(|e| e.as_str()).unwrap_or_default().to_string();
            if credits_only(&v, &email) {
                drop_claim();
                return Ok(Claim::Credits);
            }
            let status = store_key(&v, &email)?;
            drop_claim();
            Ok(Claim::Done(status))
        }
    }
}

/// Where builds up to 0.1.73 counted the free exports the server had not been told about; still
/// used when the database cannot be opened.
fn unsent_exports_file() -> Option<std::path::PathBuf> {
    key_file().map(|p| p.with_file_name("free-exports-unsent"))
}

fn unsent_in_file() -> u32 {
    unsent_exports_file().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| s.trim().parse().ok()).unwrap_or(0)
}

fn set_unsent_in_file(n: u32) {
    if let Some(p) = unsent_exports_file() {
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = if n == 0 { std::fs::remove_file(p) } else { std::fs::write(p, n.to_string()) };
    }
}

/// The local database, with the count of an older build moved into it.
fn allowance_db(device: &str) -> Option<sf_catalog::Db> {
    let db = sf_catalog::open().map_err(|e| tracing::warn!("the local database: {e}")).ok()?;
    let old = unsent_in_file();
    if old > 0 && db.add_unsent(device, old as i32).is_ok() {
        set_unsent_in_file(0);
    }
    Some(db)
}

/// The backend's answer about this computer's free exports, signed like a license key and for
/// one device, so the copy in the local database can be trusted offline: an edited count or a
/// database from another computer does not verify.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct AllowancePayload {
    device: String,
    used: u32,
    free: u32,
}

const ALLOWANCE_PREFIX: &str = "SFA1";

/// Free exports left according to a saved answer, less those finished since.
fn left_from(saved: &sf_catalog::Allowance, device: &str, issuer_b64: &str) -> Option<u32> {
    let p: AllowancePayload = verify_signed(ALLOWANCE_PREFIX, saved.token.as_deref()?, issuer_b64).ok()?;
    (p.device == device).then(|| p.free.saturating_sub(p.used).saturating_sub(saved.unsent))
}

/// Free exports this computer has left, from the local database alone (no waiting): checked
/// against this computer's device id. `None` until the backend has answered once.
pub fn free_exports_left_here() -> Option<u32> {
    let device = device_id()?;
    left_from(&allowance_db(&device)?.allowance(&device).ok()?, &device, ISSUER_PUBLIC_KEY_B64)
}

/// Free exports this computer has left: the backend's count, which is saved here. When it
/// cannot be reached the saved one answers, so a computer that has been online once can use its
/// free exports offline. Free exports recorded while offline are sent first.
pub fn free_exports_left() -> Result<u32, String> {
    let _one = FREE_EXPORTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    free_exports_left_locked()
}

/// One check or record at a time: two sending the same unsent export would count it twice.
static FREE_EXPORTS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn free_exports_left_locked() -> Result<u32, String> {
    let device = device_id().ok_or_else(|| "Bastet Studio cannot identify this computer.".to_string())?;
    match ask_allowance(&device) {
        Ok(left) => Ok(left),
        // offline, or the server has a problem
        Err((code, msg)) if code == 0 || code >= 500 => free_exports_left_here().ok_or(msg),
        Err((_, msg)) => Err(msg),
    }
}

fn ask_allowance(device: &str) -> Result<u32, (u16, String)> {
    let mut db = allowance_db(device);
    let mut unsent = match &db {
        Some(db) => db.allowance(device).map(|a| a.unsent).unwrap_or(0),
        None => unsent_in_file(),
    };
    let mut v = None;
    while unsent > 0 {
        let reply = request("export-allowance", serde_json::json!({ "device": device, "record": true }))?;
        unsent -= 1;
        match &mut db {
            Some(db) => {
                if let Err(e) = db.sent_one(device, reply["allowance"].as_str()) {
                    return Err((0, format!("The local database could not be written: {e}")));
                }
            }
            None => set_unsent_in_file(unsent),
        }
        v = Some(reply);
    }
    let v = match v {
        Some(v) => v,
        None => {
            let reply = request("export-allowance", serde_json::json!({ "device": device }))?;
            if let (Some(db), Some(token)) = (&db, reply["allowance"].as_str()) {
                let _ = db.save_allowance_token(device, token);
            }
            reply
        }
    };
    let used = v.get("used").and_then(|u| u.as_u64()).unwrap_or(u64::from(free_exports())) as u32;
    let free = v.get("free").and_then(|f| f.as_u64()).map(|f| f as u32).unwrap_or_else(free_exports);
    Ok(free.saturating_sub(used))
}

/// A free export finished: count it (kept here until the server can be told). Returns what
/// is left, as far as this computer knows.
pub fn record_free_export() -> Result<u32, String> {
    let _one = FREE_EXPORTS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(device) = device_id() {
        if !allowance_db(&device).is_some_and(|db| db.add_unsent(&device, 1).is_ok()) {
            set_unsent_in_file(unsent_in_file() + 1);
        }
    }
    free_exports_left_locked()
}

/// How [`sync`] went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sync {
    Done,
    Offline,
    /// The server answered, but not with something usable; the saved data stays in use.
    Failed,
}

/// Bring the models and prices up to date in the local database.
pub fn sync_catalog() -> Sync {
    match request_within("catalog", serde_json::json!({}), 8).map(|v| sf_catalog::accept(&v)) {
        Ok(Ok(())) => Sync::Done,
        Ok(Err(e)) => {
            tracing::warn!("syncing models and prices: {e}");
            Sync::Failed
        }
        Err((0, e)) => {
            tracing::info!("models and prices not synced: {e}");
            Sync::Offline
        }
        Err((code, e)) => {
            tracing::warn!("syncing models and prices: {code} {e}");
            Sync::Failed
        }
    }
}

/// [`sync_catalog`], unless that was done less than `hours` ago (for `bs mcp`, which may run
/// without the app).
pub fn sync_catalog_if_older(hours: u32) {
    if !sf_catalog::open().is_ok_and(|db| db.synced_within(hours).unwrap_or(false)) {
        sync_catalog();
    }
}

/// What the app needs from the backend when it starts: models and prices, and without a license
/// this computer's free exports, so the export dialog has its answer without asking.
pub fn sync() -> Sync {
    let allowance = (!saved_status().is_valid()).then(|| std::thread::spawn(free_exports_left));
    let r = sync_catalog();
    if let Some(t) = allowance {
        let _ = t.join();
    }
    r
}

fn email_file() -> Option<std::path::PathBuf> {
    key_file().map(|p| p.with_file_name("email"))
}

pub fn save_email(email: &str) -> std::io::Result<()> {
    let p = email_file().ok_or_else(|| std::io::Error::other("no home dir"))?;
    std::fs::create_dir_all(p.parent().unwrap())?;
    write_whole(&p, email.trim())
}

pub fn load_email() -> Option<String> {
    std::fs::read_to_string(email_file()?).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Payload {
    pub email: String,
    /// `monthly` | `lifetime`
    pub plan: String,
    pub expires: Option<NaiveDate>,
    pub issued: NaiveDate,
    /// The computer the key is for ([`device_id`]); `None` on keys from before activation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Valid(Payload),
    Expired(Payload),
    Invalid(String),
}

impl Status {
    pub fn is_valid(&self) -> bool {
        matches!(self, Status::Valid(_))
    }

    /// A valid Pro key (the monthly plan): export and the agent.
    pub fn is_pro(&self) -> bool {
        matches!(self, Status::Valid(p) if p.plan == "monthly")
    }

    /// Why this license does not work here, as a sentence for the user (`None`: it does).
    pub fn problem(&self) -> Option<String> {
        match self {
            Status::Valid(_) => None,
            Status::Expired(p) => {
                let ended = p.expires.map(|d| format!(" on {}", d.format("%-d %B %Y"))).unwrap_or_default();
                Some(format!("The license for {} ended{ended}. Renew it, or sign in with another email.", p.email))
            }
            Status::Invalid(why) => Some(why.clone()),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("malformed key")]
    Malformed,
    #[error("bad signature")]
    BadSignature,
    #[error("{0}")]
    Other(String),
}

fn issuer_key(b64: &str) -> Result<VerifyingKey, Error> {
    let bytes = B64.decode(b64).map_err(|_| Error::Other("bad issuer key".into()))?;
    let arr: [u8; 32] = bytes.try_into().map_err(|_| Error::Other("bad issuer key length".into()))?;
    VerifyingKey::from_bytes(&arr).map_err(|_| Error::Other("bad issuer key".into()))
}

/// Verify a key against the embedded issuer key, for this computer: a key bound to another
/// computer, or to none, is not valid here.
pub fn verify(key: &str) -> Status {
    for_device(verify_with(key, ISSUER_PUBLIC_KEY_B64), device_id().as_deref())
}

/// `status` for the computer `device`: only a key bound to it stays valid or expired.
pub fn for_device(status: Status, device: Option<&str>) -> Status {
    let payload = match &status {
        Status::Valid(p) | Status::Expired(p) => p,
        Status::Invalid(_) => return status,
    };
    match (payload.device.as_deref(), device) {
        (Some(bound), Some(here)) if bound == here => status,
        (Some(_), _) => Status::Invalid("This license is activated on another computer. Press Activate to move it here.".into()),
        (None, _) => Status::Invalid("Licenses now work on one computer at a time. Press Activate to activate this computer.".into()),
    }
}

/// The payload of `<prefix>.<payload>.<signature>` when the issuer signed it.
fn verify_signed<T: serde::de::DeserializeOwned>(prefix: &str, token: &str, issuer_b64: &str) -> Result<T, Error> {
    let mut parts = token.trim().split('.');
    if parts.next() != Some(prefix) {
        return Err(Error::Malformed);
    }
    let payload = B64.decode(parts.next().ok_or(Error::Malformed)?).map_err(|_| Error::Malformed)?;
    let sig = B64.decode(parts.next().ok_or(Error::Malformed)?).map_err(|_| Error::Malformed)?;
    let sig = Signature::from_slice(&sig).map_err(|_| Error::Malformed)?;
    issuer_key(issuer_b64)?.verify(&payload, &sig).map_err(|_| Error::BadSignature)?;
    serde_json::from_slice(&payload).map_err(|_| Error::Malformed)
}

/// Verify a key's signature and dates against `issuer_b64` (any computer).
pub fn verify_with(key: &str, issuer_b64: &str) -> Status {
    match verify_signed::<Payload>("SF1", key, issuer_b64) {
        Err(e) => Status::Invalid(e.to_string()),
        Ok(p) => match p.expires {
            Some(d) if d < Utc::now().date_naive() => Status::Expired(p),
            _ => Status::Valid(p),
        },
    }
}

/// Issue a key (backend side). `signing_key_b64` is the 32-byte Ed25519 secret, base64url.
pub fn sign(signing_key_b64: &str, payload: &Payload) -> Result<String, Error> {
    sign_as("SF1", signing_key_b64, payload)
}

fn sign_as<T: Serialize>(prefix: &str, signing_key_b64: &str, payload: &T) -> Result<String, Error> {
    let bytes = B64.decode(signing_key_b64).map_err(|_| Error::Other("bad signing key".into()))?;
    let arr: [u8; 32] = bytes.try_into().map_err(|_| Error::Other("bad signing key length".into()))?;
    let sk = SigningKey::from_bytes(&arr);
    let json = serde_json::to_vec(payload).map_err(|e| Error::Other(e.to_string()))?;
    let sig = sk.sign(&json);
    Ok(format!("{prefix}.{}.{}", B64.encode(&json), B64.encode(sig.to_bytes())))
}

/// Generate an issuer key pair: `(secret_b64, public_b64)`.
pub fn keygen() -> (String, String) {
    let sk = SigningKey::generate(&mut rand::rngs::OsRng);
    (B64.encode(sk.to_bytes()), B64.encode(sk.verifying_key().to_bytes()))
}

/// Where the app stores the entered key.
pub fn key_file() -> Option<std::path::PathBuf> {
    sf_catalog::data_dir().map(|d| d.join("license.key"))
}

/// Stable, anonymous identifier for this machine: SHA-256 of the platform UUID
/// (`IOPlatformUUID` on macOS, `/etc/machine-id` on Linux, `MachineGuid` on Windows), hex.
/// The raw UUID never leaves the machine. `None` when the platform offers none.
pub fn device_id() -> Option<String> {
    static ID: OnceLock<Option<String>> = OnceLock::new();
    ID.get_or_init(|| platform_uuid().map(|u| hex(&Sha256::digest(u.trim().to_lowercase().as_bytes())))).clone()
}

fn platform_uuid() -> Option<String> {
    let raw = if cfg!(target_os = "macos") {
        let out = std::process::Command::new("ioreg").args(["-rd1", "-c", "IOPlatformExpertDevice"]).output().ok()?;
        parse_ioreg_uuid(&String::from_utf8_lossy(&out.stdout))?
    } else if cfg!(target_os = "windows") {
        let out = std::process::Command::new("reg").args(["query", r"HKLM\SOFTWARE\Microsoft\Cryptography", "/v", "MachineGuid"]).output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines().find(|l| l.contains("MachineGuid"))?.split_whitespace().last()?.to_string()
    } else {
        std::fs::read_to_string("/etc/machine-id").or_else(|_| std::fs::read_to_string("/var/lib/dbus/machine-id")).ok()?
    };
    let raw = raw.trim().to_string();
    (!raw.is_empty()).then_some(raw)
}

fn parse_ioreg_uuid(text: &str) -> Option<String> {
    let line = text.lines().find(|l| l.contains("\"IOPlatformUUID\""))?;
    let value = line.split('=').nth(1)?.trim().trim_matches('"');
    (!value.is_empty()).then(|| value.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn load_saved() -> Option<String> {
    std::fs::read_to_string(key_file()?).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The saved key verified for this computer (`Invalid` when there is none).
pub fn saved_status() -> Status {
    load_saved().map(|k| verify(&k)).unwrap_or_else(|| Status::Invalid("no key".into()))
}

/// What `share` needs to know whose links a request is about: this computer's id, and, when it
/// is signed in, the key signed for it (the links are then the license's; without a key they
/// are the computer's own, so sharing needs no license). `None` when the computer cannot be
/// identified. An expired key still counts, so its owner can list and delete old links.
pub fn owner_auth() -> Option<serde_json::Value> {
    let mut auth = serde_json::json!({ "device": device_id()? });
    if let Some(key) = load_saved().filter(|k| !matches!(verify(k), Status::Invalid(_))) {
        auth["key"] = key.into();
    }
    Some(auth)
}

/// Sign this computer out of its license: the backend forgets the activation (so the computer
/// stops using the license's agent credits and the license is free to activate elsewhere), then
/// the key and email are removed here. Offline, the computer is still signed out here and the
/// error says the server was not told.
pub fn sign_out() -> Result<(), String> {
    let remote = match (load_email(), device_id()) {
        (Some(email), Some(device)) => call_backend("license-deactivate", serde_json::json!({ "email": email, "device": device })).map(|_| ()),
        _ => Ok(()),
    };
    forget().map_err(|e| e.to_string())?;
    if let Some(p) = email_file().filter(|p| p.exists()) {
        std::fs::remove_file(p).map_err(|e| e.to_string())?;
    }
    remote.map_err(|e| format!("Signed out on this computer, but the license server was not told ({e}). Sign in again and out when online to free the license."))
}

/// A link to Stripe's customer portal for the signed-in Pro subscription (cancel, change the
/// card, invoices).
pub fn billing_portal_url() -> Result<String, String> {
    let email = load_email().ok_or("Sign in first.")?;
    let device = device_id().ok_or("Bastet Studio cannot identify this computer.")?;
    // keep the function's own 404 text ("There is no subscription for this email."): the
    // generic call_backend would turn it into "service not available"
    let v = request("billing-portal", serde_json::json!({ "email": email, "device": device })).map_err(|(_, msg)| msg)?;
    v.get("url").and_then(|u| u.as_str()).map(String::from).ok_or_else(|| "no portal url".to_string())
}

/// Bumped whenever the key on this computer is saved or removed (activated, renewed, signed
/// out, moved away), so every part of the app that shows the plan can refresh: the agent
/// panel and Export each check [`license_generation`] and re-read when it changed.
static LICENSE_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn license_generation() -> u64 {
    LICENSE_GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

fn license_changed() {
    LICENSE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Write a small file so that it always holds either the old contents or all of the new ones:
/// the new file is finished beside it, then takes its place. Writing in place empties the file
/// first, and a full disk then leaves it empty.
fn write_whole(path: &std::path::Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.new", std::process::id()));
    let new = path.with_file_name(name);
    let written = std::fs::File::create(&new).and_then(|mut f| {
        f.write_all(contents.as_bytes())?;
        f.sync_all()
    });
    let done = written.and_then(|()| std::fs::rename(&new, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

/// Remove the saved key (the license moved to another computer).
pub fn forget() -> std::io::Result<()> {
    match key_file() {
        Some(p) if p.exists() => {
            std::fs::remove_file(p)?;
            license_changed();
            Ok(())
        }
        _ => Ok(()),
    }
}

pub fn save(key: &str) -> std::io::Result<()> {
    let p = key_file().ok_or_else(|| std::io::Error::other("no home dir"))?;
    std::fs::create_dir_all(p.parent().unwrap())?;
    write_whole(&p, key.trim())?;
    license_changed();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_save_keeps_the_old_file() {
        let dir = std::env::temp_dir().join(format!("sf-license-write-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("license.key");
        write_whole(&file, "old key").unwrap();
        write_whole(&file, "new key").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new key");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing left beside it");
        // the new file cannot be written (a folder has its name): the saved key stays
        std::fs::create_dir(dir.join(format!("license.key.{}.new", std::process::id()))).unwrap();
        assert!(write_whole(&file, "newer key").is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new key");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_key_is_fetched_again_and_a_moved_license_dropped() {
        let p = Payload { email: "a@b.c".into(), plan: "lifetime".into(), expires: None, issued: Utc::now().date_naive(), device: None };
        let valid = Activation::Done(Status::Valid(p.clone()));
        assert_eq!(checked_in(false, &valid), Some(true));
        assert_eq!(checked_in(true, &valid), Some(true));
        // moved to another computer, or credits only: a saved key goes; an expired one is kept
        for (answer, gone) in [(Activation::NeedsCode, true), (Activation::Credits, true), (Activation::Done(Status::Expired(p)), false)] {
            assert_eq!(license_gone(&answer), gone);
            assert_eq!(checked_in(true, &answer), Some(false));
            assert_eq!(checked_in(false, &answer), None, "with no key there is nothing to say");
        }
    }

    #[test]
    fn sign_and_verify() {
        let (sk, pk) = keygen();
        let p = Payload { email: "a@b.c".into(), plan: "monthly".into(), expires: Some(Utc::now().date_naive() + chrono::Duration::days(30)), issued: Utc::now().date_naive(), device: None };
        let key = sign(&sk, &p).unwrap();
        assert!(matches!(verify_with(&key, &pk), Status::Valid(_)));
        let expired = Payload { expires: Some(Utc::now().date_naive() - chrono::Duration::days(1)), ..p.clone() };
        assert!(matches!(verify_with(&sign(&sk, &expired).unwrap(), &pk), Status::Expired(_)));
        assert!(matches!(verify_with("SF1.xx.yy", &pk), Status::Invalid(_)));
        let (_, other) = keygen();
        assert!(matches!(verify_with(&key, &other), Status::Invalid(_)));
    }

    #[test]
    fn a_license_problem_reads_as_a_sentence() {
        let p = Payload { email: "a@b.c".into(), plan: "monthly".into(), expires: NaiveDate::from_ymd_opt(2026, 12, 19), issued: NaiveDate::from_ymd_opt(2026, 11, 14).unwrap(), device: Some("ab".into()) };
        assert_eq!(Status::Valid(p.clone()).problem(), None);
        assert_eq!(Status::Expired(p).problem().unwrap(), "The license for a@b.c ended on 19 December 2026. Renew it, or sign in with another email.");
        assert_eq!(Status::Invalid("bad signature".into()).problem().unwrap(), "bad signature");
    }

    #[test]
    fn a_key_only_works_on_its_own_computer() {
        let (sk, pk) = keygen();
        let here = "a".repeat(64);
        let p = Payload { email: "a@b.c".into(), plan: "lifetime".into(), expires: None, issued: Utc::now().date_naive(), device: Some(here.clone()) };
        let key = sign(&sk, &p).unwrap();
        assert!(for_device(verify_with(&key, &pk), Some(&here)).is_valid());
        assert!(!for_device(verify_with(&key, &pk), Some(&"b".repeat(64))).is_valid());
        assert!(!for_device(verify_with(&key, &pk), None).is_valid());
        // keys from before activation are bound to no computer: activate once
        let old = sign(&sk, &Payload { device: None, ..p }).unwrap();
        assert!(matches!(for_device(verify_with(&old, &pk), Some(&here)), Status::Invalid(m) if m.contains("Activate")));
    }

    #[test]
    fn keys_from_the_backend_parse_with_or_without_a_device() {
        let old: Payload = serde_json::from_str(r#"{"email":"a@b.c","plan":"lifetime","expires":null,"issued":"2026-10-12"}"#).unwrap();
        assert_eq!(old.device, None);
        let new: Payload = serde_json::from_str(r#"{"email":"a@b.c","plan":"lifetime","expires":null,"issued":"2026-10-12","device":"ab"}"#).unwrap();
        assert_eq!(new.device.as_deref(), Some("ab"));
    }

    #[test]
    fn ioreg_uuid_parses() {
        let text = "+-o MacBookPro18,3  <class IOPlatformExpertDevice>\n  {\n    \"IOPlatformUUID\" = \"5A3C1F2E-0B6D-4E8A-9C7B-1234567890AB\"\n    \"model\" = <\"x\">\n  }\n";
        assert_eq!(parse_ioreg_uuid(text).as_deref(), Some("5A3C1F2E-0B6D-4E8A-9C7B-1234567890AB"));
        assert_eq!(parse_ioreg_uuid("nothing here"), None);
    }

    #[test]
    fn activation_checks_input_before_calling_the_server() {
        assert!(activate("not-an-email", true).unwrap_err().contains("email"));
        assert!(confirm_code("you@example.com", "12 34").unwrap_err().contains("6-digit"));
        assert!(confirm_code("you@example.com", "1234567").unwrap_err().contains("6-digit"));
    }

    #[test]
    fn a_reply_without_a_key_is_no_license() {
        assert_eq!(store_key(&serde_json::json!({ "status": "verify" }), "you@example.com").unwrap_err(), "no license");
    }

    #[test]
    fn a_saved_allowance_counts_only_on_its_own_device() {
        let (sk, pk) = keygen();
        let (here, there) = ("a".repeat(64), "b".repeat(64));
        let token = sign_as(ALLOWANCE_PREFIX, &sk, &AllowancePayload { device: here.clone(), used: 0, free: 2 }).unwrap();
        let saved = |unsent| sf_catalog::Allowance { token: Some(token.clone()), unsent };
        assert_eq!(left_from(&saved(0), &here, &pk), Some(2));
        // exports finished offline are taken off, and never below zero
        assert_eq!(left_from(&saved(1), &here, &pk), Some(1));
        assert_eq!(left_from(&saved(5), &here, &pk), Some(0));
        // copied to another computer, signed by someone else, or never online: nothing
        assert_eq!(left_from(&saved(0), &there, &pk), None);
        assert_eq!(left_from(&saved(0), &here, &keygen().1), None);
        assert_eq!(left_from(&sf_catalog::Allowance::default(), &here, &pk), None);
        // a license key is not an allowance, nor the other way round
        let key = sign(&sk, &Payload { email: "a@b.c".into(), plan: "lifetime".into(), expires: None, issued: Utc::now().date_naive(), device: Some(here.clone()) }).unwrap();
        assert_eq!(left_from(&sf_catalog::Allowance { token: Some(key), unsent: 0 }, &here, &pk), None);
        assert!(!verify_with(&token, &pk).is_valid());
    }

    #[test]
    fn the_backends_allowance_token_verifies() {
        // written by `signAllowance` (_shared/license.ts) with the test key [7; 32]
        let public = "6kpsY-KcUgq-9VB7Ey7F-ZVHdq6-vnuSQh7qaRRG0iw";
        let token = "SFA1.eyJkZXZpY2UiOiJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiYWJhYmFiIiwidXNlZCI6MSwiZnJlZSI6MiwiaXNzdWVkIjoiMjAyNi0xMi0yMiJ9.bqfLq5wvatv4tOXkvDtfAQb7OqdQaidpDXcNo60HHq0ItpDeZHPILH2bmy2UjsGuqtSKM_XkpwaAxpI3QfpdCQ";
        let saved = sf_catalog::Allowance { token: Some(token.into()), unsent: 0 };
        assert_eq!(left_from(&saved, &"ab".repeat(32), public), Some(1));
    }

    #[test]
    fn device_hash_is_stable_and_opaque() {
        let a = hex(&Sha256::digest("abc".as_bytes()));
        assert_eq!(a.len(), 64);
        assert_eq!(a, hex(&Sha256::digest("abc".as_bytes())));
        assert_ne!(a, hex(&Sha256::digest("abd".as_bytes())));
    }
}
