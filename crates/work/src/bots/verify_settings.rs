use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::store::{BotStore, StoreError};
use notchling_engine::store;

pub const MAC: &str = "mac";
pub const TRUSTED_MAX: usize = 50;
pub const MACHINE_CHARS: usize = 64;
pub const CAP_KINDS: [(&str, u32); 7] = [
    ("verdicts", 20),
    ("reproductions", 10),
    ("comments", 20),
    ("status", 30),
    ("labels", 3),
    ("cards", 10),
    ("rechecks", 3),
];
pub const CAP_MAX: u32 = 1_000;
const SETTINGS_KEY: &str = "bots.verify.settings:";
const ASK_PREFIX: &str = "bots.verify.ask:";
const WATCH_KEY: &str = "github.watch:";
pub(super) const POST_FAILS_KEY: &str = "bots.verify.post_fails:";
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Post {
    Auto,
    Ask,
    Off,
}

impl Post {
    pub fn as_str(self) -> &'static str {
        match self {
            Post::Auto => "auto",
            Post::Ask => "ask",
            Post::Off => "off",
        }
    }

    pub fn parse(text: &str) -> Option<Post> {
        [Post::Auto, Post::Ask, Post::Off]
            .into_iter()
            .find(|p| p.as_str() == text.trim())
    }

    fn width(self) -> u8 {
        match self {
            Post::Off => 0,
            Post::Ask => 1,
            Post::Auto => 2,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifySettings {
    pub post: Post,
    pub reproduce_on: String,
    pub auto_queue: bool,
    #[serde(default)]
    pub caps: BTreeMap<String, u32>,
    #[serde(default)]
    pub trusted: Vec<String>,
}

impl Default for VerifySettings {
    fn default() -> VerifySettings {
        VerifySettings {
            post: Post::Ask,
            reproduce_on: MAC.to_string(),
            auto_queue: false,
            caps: BTreeMap::new(),
            trusted: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsError {
    Post,
    Machine,
    CapKind(String),
    CapValue,
    Trusted,
}

pub fn valid_machine(name: &str) -> bool {
    (1..=MACHINE_CHARS).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn valid_login(name: &str) -> bool {
    (1..=39).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '[' | ']'))
}

impl VerifySettings {
    pub fn cap(&self, kind: &str) -> u32 {
        self.caps.get(kind).copied().unwrap_or_else(|| {
            CAP_KINDS
                .iter()
                .find(|(k, _)| *k == kind)
                .map_or(0, |(_, n)| *n)
        })
    }

    pub fn all_caps(&self) -> BTreeMap<String, u32> {
        CAP_KINDS
            .iter()
            .map(|(kind, _)| (kind.to_string(), self.cap(kind)))
            .collect()
    }

    pub fn check(&self) -> Result<(), SettingsError> {
        if !valid_machine(&self.reproduce_on) {
            return Err(SettingsError::Machine);
        }
        for (kind, n) in &self.caps {
            if !CAP_KINDS.iter().any(|(k, _)| k == kind) {
                return Err(SettingsError::CapKind(kind.clone()));
            }
            if *n > CAP_MAX {
                return Err(SettingsError::CapValue);
            }
        }
        if self.trusted.len() > TRUSTED_MAX || !self.trusted.iter().all(|n| valid_login(n)) {
            return Err(SettingsError::Trusted);
        }
        Ok(())
    }

    pub fn narrower_than(&self, before: &VerifySettings) -> bool {
        self.post.width() <= before.post.width()
            && (self.reproduce_on == before.reproduce_on || self.reproduce_on == MAC)
            && (!self.auto_queue || before.auto_queue)
            && CAP_KINDS
                .iter()
                .all(|(kind, _)| self.cap(kind) <= before.cap(kind))
            && self.trusted.iter().all(|name| {
                before
                    .trusted
                    .iter()
                    .any(|old| old.eq_ignore_ascii_case(name))
            })
    }
}

impl BotStore {
    pub fn verify_settings(&self, project: &str) -> Result<VerifySettings, StoreError> {
        let found = store::meta(&self.lock(), &format!("{SETTINGS_KEY}{project}"))
            .map_err(StoreError::Db)?;
        Ok(found
            .and_then(|text| serde_json::from_str::<VerifySettings>(&text).ok())
            .filter(|s| s.check().is_ok())
            .unwrap_or_default())
    }

    pub fn put_verify_settings(
        &self,
        project: &str,
        settings: &VerifySettings,
    ) -> Result<(), StoreError> {
        let text = serde_json::to_string(settings).map_err(|e| StoreError::Db(e.to_string()))?;
        store::set_meta(&self.lock(), &format!("{SETTINGS_KEY}{project}"), &text)
            .map_err(StoreError::Db)
    }

    pub fn count_post_failure(&self, project: &str) -> Result<u32, StoreError> {
        let key = format!("{POST_FAILS_KEY}{project}");
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let before = store::meta(&tx, &key)
            .map_err(StoreError::Db)?
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);
        let now = before.saturating_add(1);
        store::set_meta(&tx, &key, &now.to_string()).map_err(StoreError::Db)?;
        tx.commit()?;
        Ok(now)
    }

    pub fn clear_post_failures(&self, project: &str) -> Result<(), StoreError> {
        self.lock().execute(
            "DELETE FROM meta WHERE key = ?1",
            rusqlite::params![format!("{POST_FAILS_KEY}{project}")],
        )?;
        Ok(())
    }

    pub fn watch_state(&self, repo: &str) -> Result<Option<String>, StoreError> {
        store::meta(
            &self.lock(),
            &format!("{WATCH_KEY}{}", repo.to_ascii_lowercase()),
        )
        .map_err(StoreError::Db)
    }

    pub fn remember_ask(&self, id: &str, value: &str) -> Result<(), StoreError> {
        store::set_meta(&self.lock(), &format!("{ASK_PREFIX}{id}"), value).map_err(StoreError::Db)
    }

    pub fn remember_ask_within(
        &self,
        id: &str,
        value: &str,
        quota: (&str, &str, u32),
        now: i64,
    ) -> Result<bool, StoreError> {
        let (who, kind, cap) = quota;
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if !Self::reserve_quota(&tx, who, kind, cap, now)? {
            return Ok(false);
        }
        store::set_meta(&tx, &format!("{ASK_PREFIX}{id}"), value).map_err(StoreError::Db)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn open_asks(&self) -> Result<Vec<(String, String)>, StoreError> {
        let db = self.lock();
        let mut query =
            db.prepare("SELECT key,value FROM meta WHERE key GLOB 'bots.verify.ask:*'")?;
        let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (key, value) = row?;
            if let Some(id) = key.strip_prefix(ASK_PREFIX) {
                out.push((id.to_string(), value));
            }
        }
        Ok(out)
    }

    fn remove_ask(db: &rusqlite::Connection, id: &str, value: &str) -> Result<bool, StoreError> {
        Ok(db.execute(
            "DELETE FROM meta WHERE key=?1 AND value=?2",
            rusqlite::params![format!("{ASK_PREFIX}{id}"), value],
        )? == 1)
    }

    pub fn dismiss_ask(&self, id: &str, value: &str) -> Result<bool, StoreError> {
        Self::remove_ask(&self.lock(), id, value)
    }

    pub fn save_watch(
        &self,
        repo: &str,
        expected: Option<&str>,
        next: &str,
        quota: Option<(&str, u32, i64)>,
    ) -> Result<bool, StoreError> {
        self.commit_verification(repo, expected, next, quota, None)
    }

    pub fn commit_verification(
        &self,
        repo: &str,
        expected: Option<&str>,
        next: &str,
        quota: Option<(&str, u32, i64)>,
        ask: Option<&(String, String)>,
    ) -> Result<bool, StoreError> {
        let key = format!("{WATCH_KEY}{}", repo.to_ascii_lowercase());
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if store::meta(&tx, &key).map_err(StoreError::Db)?.as_deref() != expected {
            return Ok(false);
        }
        if let Some((id, value)) = ask {
            if !Self::remove_ask(&tx, id, value)? {
                return Ok(false);
            }
        }
        if let Some((who, cap, now)) = quota {
            if !Self::reserve_quota(&tx, who, "verdicts", cap, now)? {
                return Ok(false);
            }
        }
        store::set_meta(&tx, &key, next).map_err(StoreError::Db)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn put_watch_state(&self, repo: &str, json: &str) -> Result<(), StoreError> {
        store::set_meta(
            &self.lock(),
            &format!("{WATCH_KEY}{}", repo.to_ascii_lowercase()),
            json,
        )
        .map_err(StoreError::Db)
    }
}
