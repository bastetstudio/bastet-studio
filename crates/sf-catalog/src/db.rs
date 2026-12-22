//! `screenforge.db`, a SQLite file next to the license key. The app and `sf mcp` may have it
//! open at the same time.

use std::path::Path;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension, Result, TransactionBehavior};

use crate::{Catalog, Model};

const SCHEMA: &str = "
create table if not exists models (
  id text primary key,
  label text not null,
  hint text not null,
  input real not null,
  output real not null,
  cache_read real not null,
  fallbacks integer not null,
  offered integer not null,
  sort integer not null
);
create table if not exists settings (key text primary key, value text not null);
create table if not exists export_allowance (
  device_id text primary key,
  token text,
  unsent integer not null default 0
);
";

/// What this computer knows about its free exports.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Allowance {
    /// The backend's last answer, signed for this device (checked by `sf-license`).
    pub token: Option<String>,
    /// Free exports finished that the backend has not been told about.
    pub unsent: u32,
}

pub struct Db(Connection);

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match Self::connect(path) {
            // everything in it can be fetched again: put a damaged file aside and start over
            Err(e) if matches!(e.sqlite_error_code(), Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)) => {
                tracing::warn!("{} is damaged ({e}); starting a new one", path.display());
                let _ = std::fs::rename(path, path.with_extension("db.damaged"));
                Self::connect(path)
            }
            r => r,
        }
    }

    fn connect(path: &Path) -> Result<Db> {
        let c = Connection::open(path)?;
        c.busy_timeout(Duration::from_secs(3))?;
        c.execute_batch(SCHEMA)?;
        Ok(Db(c))
    }

    fn setting(&self, key: &str) -> Result<Option<String>> {
        self.0.query_row("select value from settings where key = ?1", [key], |r| r.get(0)).optional()
    }

    /// The catalog of the last sync, or `None` before the first.
    pub fn catalog(&self) -> Result<Option<Catalog>> {
        let (Some(revision), Some(default_model), Some(pricing)) = (self.setting("revision")?, self.setting("default_model")?, self.setting("pricing")?) else { return Ok(None) };
        let (Ok(revision), Ok(pricing)) = (revision.parse(), serde_json::from_str(&pricing)) else { return Ok(None) };
        let mut q = self.0.prepare("select id, label, hint, input, output, cache_read, fallbacks, offered, sort from models order by sort")?;
        let models = q
            .query_map([], |r| Ok(Model { id: r.get(0)?, label: r.get(1)?, hint: r.get(2)?, input: r.get(3)?, output: r.get(4)?, cache_read: r.get(5)?, fallbacks: r.get(6)?, offered: r.get(7)?, sort: r.get(8)? }))?
            .collect::<Result<Vec<_>>>()?;
        Ok(Some(Catalog { revision, default_model, models, pricing }))
    }

    /// Replace the catalog, all of it or nothing.
    pub fn save_catalog(&mut self, c: &Catalog) -> Result<()> {
        let tx = self.0.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("delete from models", [])?;
        for m in &c.models {
            tx.execute(
                "insert into models (id, label, hint, input, output, cache_read, fallbacks, offered, sort) values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![m.id, m.label, m.hint, m.input, m.output, m.cache_read, m.fallbacks, m.offered, m.sort],
            )?;
        }
        let pricing = serde_json::to_string(&c.pricing).expect("prices are plain data");
        for (k, v) in [("revision", c.revision.to_string()), ("default_model", c.default_model.clone()), ("pricing", pricing)] {
            tx.execute("insert into settings (key, value) values (?1, ?2) on conflict (key) do update set value = excluded.value", [k, &v])?;
        }
        tx.execute("insert into settings (key, value) values ('synced_at', datetime('now')) on conflict (key) do update set value = excluded.value", [])?;
        tx.commit()
    }

    /// The last sync was less than `hours` ago.
    pub fn synced_within(&self, hours: u32) -> Result<bool> {
        self.0.query_row("select exists (select 1 from settings where key = 'synced_at' and value > datetime('now', ?1))", [format!("-{hours} hours")], |r| r.get(0))
    }

    pub fn allowance(&self, device: &str) -> Result<Allowance> {
        let row = self.0.query_row("select token, unsent from export_allowance where device_id = ?1", [device], |r| Ok(Allowance { token: r.get(0)?, unsent: r.get(1)? })).optional()?;
        Ok(row.unwrap_or_default())
    }

    pub fn save_allowance_token(&self, device: &str, token: &str) -> Result<()> {
        self.0.execute("insert into export_allowance (device_id, token) values (?1, ?2) on conflict (device_id) do update set token = excluded.token", [device, token])?;
        Ok(())
    }

    /// Count `n` finished free exports the backend has not been told about (negative: told).
    pub fn add_unsent(&self, device: &str, n: i32) -> Result<()> {
        self.0.execute(
            "insert into export_allowance (device_id, unsent) values (?1, max(?2, 0)) on conflict (device_id) do update set unsent = max(unsent + ?2, 0)",
            params![device, n],
        )?;
        Ok(())
    }

    /// The backend counted one unsent export and answered with `token`: both are saved together,
    /// so a crash in between cannot count it twice.
    pub fn sent_one(&mut self, device: &str, token: Option<&str>) -> Result<()> {
        let tx = self.0.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("update export_allowance set unsent = max(unsent - 1, 0), token = coalesce(?2, token) where device_id = ?1", params![device, token])?;
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/screenforge.db");
        let mut db = Db::open(&path).unwrap();
        assert_eq!(db.catalog().unwrap(), None);
        assert!(!db.synced_within(24).unwrap());
        let mut c = Catalog::bundled();
        db.save_catalog(&c).unwrap();
        // a model taken off the list is gone after the next sync
        c.models.retain(|m| m.id != "claude-haiku-5-5");
        c.pricing.pro = "US$9/month".into();
        db.save_catalog(&c).unwrap();
        drop(db);
        let db = Db::open(&path).unwrap();
        assert_eq!(db.catalog().unwrap(), Some(c));
        assert!(db.synced_within(24).unwrap());
    }

    #[test]
    fn free_exports_are_kept_per_device() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Db::open(&dir.path().join("a.db")).unwrap();
        db.add_unsent("one", 1).unwrap();
        db.add_unsent("one", 1).unwrap();
        db.save_allowance_token("one", "t1").unwrap();
        assert_eq!(db.allowance("one").unwrap(), Allowance { token: Some("t1".into()), unsent: 2 });
        assert_eq!(db.allowance("two").unwrap(), Allowance::default());
        db.sent_one("one", Some("t2")).unwrap();
        assert_eq!(db.allowance("one").unwrap(), Allowance { token: Some("t2".into()), unsent: 1 });
        // an older backend signs nothing: what is known stays
        db.sent_one("one", None).unwrap();
        db.sent_one("one", None).unwrap();
        assert_eq!(db.allowance("one").unwrap(), Allowance { token: Some("t2".into()), unsent: 0 });
    }

    #[test]
    fn a_damaged_file_is_put_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.db");
        std::fs::write(&path, "this is not a database, and it is long enough to be read as a header by SQLite, which wants 100 bytes").unwrap();
        let mut db = Db::open(&path).unwrap();
        db.save_catalog(&Catalog::bundled()).unwrap();
        assert!(db.catalog().unwrap().is_some());
        assert!(path.with_extension("db.damaged").exists());
    }
}
