//! Claude Messages API over HTTP (there is no Rust SDK): how requests reach Claude, the models
//! (from the synced catalog, `sf_catalog`), and one request with retries.
//!
//! Every build goes through Bastet Studio's `agent` function on Supabase, which holds the
//! Anthropic key as a secret ([`Route`]); the app never sees the key.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sf_catalog::current;
pub use sf_catalog::Model;

/// Room for a long answer plus several tool calls in one reply (non-streaming stays well
/// under the HTTP timeout at this size).
pub const MAX_TOKENS: u32 = 16_000;

/// The panel's first choice: the catalog's default model, the most capable one.
pub const AUTO: &str = "auto";
pub const DEFAULT_MODEL: &str = AUTO;

/// What [`send`] answers when the server cannot be reached.
pub const OFFLINE: &str = "You're offline, so the AI agent could not answer.";

/// The models the panel lists after Auto.
pub fn models() -> Vec<Model> {
    current().offered().cloned().collect()
}

/// A model the agent may call.
pub fn model(id: &str) -> Option<Model> {
    current().offered().find(|m| m.id == id).cloned()
}

/// Label for a model id ("Claude Opus 5.6"), or the id itself.
pub fn label(id: &str) -> String {
    current().model(id).map_or_else(|| id.to_string(), |m| m.label.clone())
}

/// The label without "Claude ", for the model menu.
pub fn short_label(id: &str) -> String {
    label(id).trim_start_matches("Claude ").to_string()
}

/// The model Auto uses.
pub fn auto_model() -> Model {
    current().default_model().clone()
}

/// How fast `id` uses credits next to Auto's model, by output price: Sonnet 0.5, Haiku 0.025.
pub fn credit_rate(id: &str) -> f64 {
    let c = current();
    c.model(id).map_or(1.0, |m| m.output / c.default_model().output)
}

/// How requests reach Claude: the Bastet Studio backend's `agent` function (`url`), which adds
/// the Anthropic key and checks the computer (`device`) is allowed to use the agent.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub url: String,
    pub anon_key: String,
    pub device: String,
}

/// The agent's preferences, saved as JSON next to the license key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub model: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { model: DEFAULT_MODEL.into() }
    }
}

impl Settings {
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)
    }

    /// The chosen model: Auto, or one from [`models`]. For a model no longer offered, the one
    /// offered now from its family (`claude-opus-…`); anything else is Auto.
    pub fn choice(&self) -> String {
        let m = self.model.trim();
        if let Some(m) = model(m) {
            return m.id;
        }
        let family = m.splitn(3, '-').take(2).collect::<Vec<_>>().join("-") + "-";
        models().into_iter().find(|o| m.starts_with("claude-") && o.id.starts_with(&family)).map_or_else(|| AUTO.to_string(), |o| o.id)
    }

    /// The model to call: the chosen one, or the catalog's default for Auto.
    pub fn pick(&self) -> String {
        match self.choice() {
            c if c == AUTO => auto_model().id,
            id => id,
        }
    }
}

/// Tokens of one or more requests and what they cost at list price.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost_usd: f64,
}

impl Usage {
    /// From a response's `usage`, priced for the model that answered.
    pub fn from_response(resp: &Value) -> Self {
        let u = &resp["usage"];
        let n = |k: &str| u[k].as_u64().unwrap_or(0);
        let mut usage = Usage { input_tokens: n("input_tokens"), output_tokens: n("output_tokens"), cache_read_tokens: n("cache_read_input_tokens"), cache_write_tokens: n("cache_creation_input_tokens"), cost_usd: 0.0 };
        let id = resp["model"].as_str().unwrap_or("");
        if let Some(m) = current().model(id) {
            let per = |tokens: u64, price: f64| tokens as f64 * price / 1_000_000.0;
            // cache writes (5 minute) cost 1.25× the input price
            usage.cost_usd = per(usage.input_tokens, m.input) + per(usage.output_tokens, m.output) + per(usage.cache_read_tokens, m.cache_read) + per(usage.cache_write_tokens, m.input * 1.25);
        }
        usage
    }

    pub fn add(&mut self, o: Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cache_read_tokens += o.cache_read_tokens;
        self.cache_write_tokens += o.cache_write_tokens;
        self.cost_usd += o.cost_usd;
    }
}

/// POST a Messages API `body` to `model_id` (see [`Settings::pick`]). Rate limits, overload and
/// server errors are retried twice; the error text is for the user.
pub fn send(route: &Route, model_id: &str, mut body: Value) -> Result<Value, String> {
    body["model"] = Value::from(model_id);
    let mut attempt = 0;
    loop {
        attempt += 1;
        // the function adds the key and the fallback option itself
        let resp = ureq::post(&route.url)
            .set("apikey", &route.anon_key)
            .set("Authorization", &format!("Bearer {}", route.anon_key))
            .timeout(std::time::Duration::from_secs(600))
            .send_json(json!({ "device": route.device, "request": body }));
        match resp {
            Ok(r) => return r.into_json::<Value>().map_err(|e| format!("Claude sent a reply that could not be read: {e}")),
            Err(ureq::Error::Status(code, r)) => {
                let retry_after = r.header("retry-after").and_then(|s| s.parse::<u64>().ok());
                let err: Value = r.into_json().unwrap_or(Value::Null);
                let message = err["error"]["message"].as_str().or(err["error"].as_str()).unwrap_or("").to_string();
                let retryable = code == 429 || code == 529 || code >= 500;
                if retryable && attempt <= 2 {
                    std::thread::sleep(std::time::Duration::from_secs(retry_after.unwrap_or(2 * attempt as u64).min(30)));
                    continue;
                }
                return Err(match code {
                    // the backend's own refusals (allowance used up, unknown device) are worded for the user
                    _ if (400..500).contains(&code) && code != 429 && !message.is_empty() => message,
                    404 => "The agent is not available on the Bastet Studio server yet.".into(),
                    429 => "Too many requests right now. Wait a moment and try again.".into(),
                    529 => "Claude is overloaded right now. Try again in a moment.".into(),
                    _ if message.is_empty() => format!("Claude returned an error ({code})."),
                    _ => format!("Claude returned an error ({code}): {message}"),
                });
            }
            Err(ureq::Error::Transport(t)) => {
                if attempt <= 2 {
                    std::thread::sleep(std::time::Duration::from_secs(2 * attempt as u64));
                    continue;
                }
                tracing::info!("agent request: {t}");
                return Err(match t.kind() {
                    ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed => OFFLINE.into(),
                    // it may have reached Claude: not to be sent again without asking
                    _ => "The connection was lost before the agent answered. Send your request again to carry on.".into(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_is_priced_by_the_answering_model() {
        let resp = json!({ "model": "claude-sonnet-5-6", "usage": { "input_tokens": 1_000_000, "output_tokens": 100_000, "cache_read_input_tokens": 1_000_000, "cache_creation_input_tokens": 0 } });
        let u = Usage::from_response(&resp);
        assert!((u.cost_usd - (2.0 + 1.0 + 0.10)).abs() < 1e-9);
        // a reply from a fallback model is priced at that model's rates
        let fallback = Usage::from_response(&json!({ "model": "claude-opus-5-6", "usage": { "output_tokens": 1_000_000 } }));
        assert!((fallback.cost_usd - 20.0).abs() < 1e-9);
        assert!(model("claude-fable-5-1").is_none(), "Fable is never asked for");
        assert!(models().iter().all(|m| m.id != "claude-fable-5-1"));
        let unknown = Usage::from_response(&json!({ "model": "x", "usage": { "input_tokens": 5 } }));
        assert_eq!((unknown.input_tokens, unknown.cost_usd), (5, 0.0));
    }

    #[test]
    fn settings_round_trip_and_fall_back_to_a_known_model() {
        let dir = std::env::temp_dir().join(format!("sf-agent-test-{}", std::process::id()));
        let path = dir.join("agent.json");
        let s = Settings { model: "claude-haiku-5-5".into() };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);
        // files from the first preview builds also had an endpoint and key: ignored; a model
        // no longer offered (Opus, Fable picked by hand) becomes Auto
        std::fs::write(&path, r#"{"endpoint":"x","api_key":"y","model":"claude-fable-5-1"}"#).unwrap();
        assert_eq!(Settings::load(&path).choice(), AUTO);
        assert_eq!(Settings::default().choice(), AUTO);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn auto_is_opus_and_smaller_models_burn_credits_slower() {
        assert_eq!(Settings::default().pick(), "claude-opus-5-6");
        assert_eq!(Settings { model: "claude-opus-5-6".into() }.pick(), "claude-opus-5-6");
        assert_eq!(Settings { model: "claude-haiku-5-5".into() }.pick(), "claude-haiku-5-5");
        // chosen before it was taken off the menu
        assert_eq!(Settings { model: "claude-opus-5-5".into() }.pick(), "claude-opus-5-6");
        assert_eq!((credit_rate("claude-sonnet-5-6"), credit_rate("claude-opus-5-6")), (0.5, 1.0));
        assert!(credit_rate("claude-haiku-5-5") < 0.1);
        // the same tokens cost twice the credits on Opus
        let usage = |m: &str| Usage::from_response(&json!({ "model": m, "usage": { "input_tokens": 10_000, "output_tokens": 2_000 } })).cost_usd;
        assert!((usage("claude-opus-5-6") - 2.0 * usage("claude-sonnet-5-6")).abs() < 1e-12);
        assert_eq!(label("claude-opus-5-6"), "Claude Opus 5.6");
    }
}
