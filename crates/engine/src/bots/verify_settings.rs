use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::store::{BotStore, StoreError};
use crate::store;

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
const WATCH_KEY: &str = "github.watch:";
const ALLOW_KEY: &str = "bots.verify.allow:";

fn allow_key(repo: &str, number: u64) -> String {
    format!("{ALLOW_KEY}{}#{number}", repo.to_ascii_lowercase())
}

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

    pub fn watch_state(&self, repo: &str) -> Result<Option<String>, StoreError> {
        store::meta(
            &self.lock(),
            &format!("{WATCH_KEY}{}", repo.to_ascii_lowercase()),
        )
        .map_err(StoreError::Db)
    }

    pub fn allow_reproduce(&self, repo: &str, number: u64) -> Result<(), StoreError> {
        store::set_meta(&self.lock(), &allow_key(repo, number), "yes").map_err(StoreError::Db)
    }

    pub fn reproduce_allowed(&self, repo: &str, number: u64) -> bool {
        store::meta(&self.lock(), &allow_key(repo, number))
            .ok()
            .flatten()
            .is_some_and(|v| v == "yes")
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
