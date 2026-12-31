//! AI models and prices, as data instead of code, and the local database they are kept in.
//!
//! There are three layers, each used when the one before it is not there:
//!
//! 1. Supabase: `catalog_models` and `catalog_settings`, read through the `catalog` function
//!    when the app starts. A new model or price is a row there; no app release is needed.
//! 2. The local database ([`db::Db`], `screenforge.db`): what the last sync brought, so the
//!    app has it at once and offline.
//! 3. `backend/supabase/functions/_shared/catalog.json`, compiled in here and imported by the
//!    backend functions: what a fresh install that has never been online shows.
//!
//! [`current`] is the catalog in use. It is the compiled-in one until [`init`] reads the
//! database, so tests never see what is on the computer they run on.

pub mod db;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use db::Db;

const BUNDLED: &str = include_str!("../../../backend/supabase/functions/_shared/catalog.json");

/// A Claude model, with list prices in US$ per million tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub label: String,
    /// What it is good for, in the model menu ("Everyday edits").
    #[serde(default)]
    pub hint: String,
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    /// Accepts `fallbacks: "default"` (a declined request is retried on another model).
    #[serde(default)]
    pub fallbacks: bool,
    /// Listed in the model menu. A model that is not can still answer for another through the
    /// server-side fallback, so its price is needed.
    pub offered: bool,
    /// Place in the menu, lowest first.
    #[serde(default)]
    pub sort: i64,
}

/// What the app shows as prices. What is charged is Stripe's, and what is granted is the backend's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pricing {
    /// "US$7.99/month".
    pub pro: String,
    /// "US$49 once".
    pub lifetime: String,
    pub monthly_credits: u32,
    /// How many exports versions up to 0.1.78 allow without a license; later ones do not count.
    pub free_exports: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    /// Raised with every change to catalog.json: an app update that ships a newer one is not
    /// held back by an older copy in the database.
    pub revision: i64,
    /// The model "Auto" uses.
    pub default_model: String,
    pub models: Vec<Model>,
    pub pricing: Pricing,
}

impl Catalog {
    /// The catalog compiled into this build.
    pub fn bundled() -> Catalog {
        serde_json::from_str::<Catalog>(BUNDLED).expect("catalog.json").checked().expect("catalog.json")
    }

    /// The backend's reply, or why it cannot be used.
    pub fn parse(v: &Value) -> Result<Catalog, String> {
        serde_json::from_value::<Catalog>(v.clone()).map_err(|e| e.to_string())?.checked()
    }

    /// Refuse a catalog the app could not work with (a slip in a table must not take the model
    /// menu away), and put the models in menu order.
    fn checked(mut self) -> Result<Catalog, String> {
        for (i, m) in self.models.iter().enumerate() {
            if m.id.trim().is_empty() || m.label.trim().is_empty() {
                return Err("a model without an id or a label".into());
            }
            if [m.input, m.output, m.cache_read].iter().any(|p| !p.is_finite() || *p <= 0.0) {
                return Err(format!("{} has no price", m.id));
            }
            if self.models[..i].iter().any(|o| o.id == m.id) {
                return Err(format!("{} is listed twice", m.id));
            }
        }
        if !self.models.iter().any(|m| m.offered && m.id == self.default_model) {
            return Err(format!("the default model {} is not offered", self.default_model));
        }
        if self.pricing.pro.trim().is_empty() || self.pricing.lifetime.trim().is_empty() {
            return Err("a plan without a price".into());
        }
        self.models.sort_by_key(|m| m.sort);
        Ok(self)
    }

    /// The models the menu lists, in order.
    pub fn offered(&self) -> impl Iterator<Item = &Model> {
        self.models.iter().filter(|m| m.offered)
    }

    /// Any model with a known price, offered or not.
    pub fn model(&self, id: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.id == id)
    }

    pub fn default_model(&self) -> &Model {
        self.model(&self.default_model).expect("checked when the catalog was made")
    }
}

static CURRENT: RwLock<Option<Arc<Catalog>>> = RwLock::new(None);

/// The catalog in use.
pub fn current() -> Arc<Catalog> {
    if let Some(c) = CURRENT.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return c.clone();
    }
    CURRENT.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| Arc::new(Catalog::bundled())).clone()
}

fn use_catalog(c: Catalog) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(c));
}

/// The cached catalog, unless this build ships a newer one.
fn pick(bundled: Catalog, cached: Option<Catalog>) -> Catalog {
    cached.filter(|c| c.revision >= bundled.revision).unwrap_or(bundled)
}

/// Use what the last sync left in the database. Does nothing before the first sync.
pub fn init() {
    let Some(path) = db_path().filter(|p| p.is_file()) else { return };
    match Db::open(&path).and_then(|db| db.catalog()) {
        Ok(cached) => use_catalog(pick(Catalog::bundled(), cached.and_then(|c| c.checked().ok()))),
        Err(e) => tracing::warn!("reading {}: {e}", path.display()),
    }
}

/// Take the backend's catalog: used from now on, and saved for the next start.
pub fn accept(reply: &Value) -> Result<(), String> {
    let c = Catalog::parse(reply)?;
    let saved = open().and_then(|mut db| db.save_catalog(&c).map_err(|e| e.to_string()));
    use_catalog(pick(Catalog::bundled(), Some(c)));
    saved
}

/// Bastet Studio's folder for the license, settings and the database.
pub fn data_dir() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        return Some(PathBuf::from(std::env::var_os("APPDATA")?).join("ScreenForge"));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support/ScreenForge"))
}

pub fn db_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("screenforge.db"))
}

/// Open the app's database, creating it when it is not there.
pub fn open() -> Result<Db, String> {
    Db::open(&db_path().ok_or("no home folder")?).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_bundled_catalog_is_complete() {
        let c = Catalog::bundled();
        assert_eq!(c.default_model().label, "Claude Opus 5.6");
        assert!(c.offered().count() >= 3);
        assert!(c.offered().all(|m| !m.hint.is_empty()), "the menu says what each model is for");
        assert!(c.models.windows(2).all(|w| w[0].sort <= w[1].sort));
    }

    #[test]
    fn a_new_model_needs_no_code() {
        let mut v = serde_json::to_value(Catalog::bundled()).unwrap();
        v["models"].as_array_mut().unwrap().push(json!({ "id": "claude-next", "label": "Claude Next", "hint": "New", "input": 3, "output": 15, "cacheRead": 0.3, "offered": true, "sort": 1 }));
        let c = Catalog::parse(&v).unwrap();
        assert_eq!(c.offered().next().unwrap().id, "claude-next");
    }

    #[test]
    fn a_broken_reply_is_refused() {
        let good = serde_json::to_value(Catalog::bundled()).unwrap();
        let broken = |f: &dyn Fn(&mut Value)| {
            let mut v = good.clone();
            f(&mut v);
            Catalog::parse(&v).is_err()
        };
        assert!(!broken(&|_| {}));
        assert!(broken(&|v| v["models"] = json!([])));
        assert!(broken(&|v| v["defaultModel"] = "gone".into()));
        assert!(broken(&|v| v["defaultModel"] = "claude-fable-5-1".into()), "the default must be offered");
        assert!(broken(&|v| v["models"][0]["output"] = 0.into()));
        assert!(broken(&|v| v["models"][1] = v["models"][0].clone()));
        assert!(broken(&|v| v["pricing"]["pro"] = "".into()));
        assert!(broken(&|v| *v = json!({ "error": "no" })));
    }

    #[test]
    fn an_app_update_beats_an_older_cache() {
        let old = Catalog { revision: 1, ..Catalog::bundled() };
        let new = Catalog { revision: 2, ..Catalog::bundled() };
        assert_eq!(pick(new.clone(), Some(old.clone())).revision, 2);
        assert_eq!(pick(old.clone(), Some(new)).revision, 2);
        assert_eq!(pick(old, None).revision, 1);
    }
}
