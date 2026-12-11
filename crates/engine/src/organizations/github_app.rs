use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const MADE_BY_MANIFEST: &str = "manifest";
pub const MADE_BY_EXISTING: &str = "existing";
pub const MIGRATED_KEY: &str = "github-notchling-agents-app-key";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubApp {
    pub app_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_kind: Option<String>,
    pub key_entry: String,
    pub made_by: String,
    #[serde(default)]
    pub created_ms: i64,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

pub fn valid_app_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

pub fn valid_key_entry(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn valid_slug(slug: &str) -> bool {
    (1..=34).contains(&slug.len())
        && !slug.starts_with('-')
        && slug.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn valid_login(login: &str) -> bool {
    login.strip_suffix("[bot]").is_some_and(valid_slug)
}

impl GithubApp {
    pub fn problem(&self) -> Option<String> {
        if !valid_app_id(&self.app_id) {
            return Some("appId must be the App's number".into());
        }
        if !valid_key_entry(&self.key_entry) {
            return Some("keyEntry must be a Secret Vault entry name".into());
        }
        if ![MADE_BY_MANIFEST, MADE_BY_EXISTING].contains(&self.made_by.as_str()) {
            return Some("madeBy must be manifest or existing".into());
        }
        if self.slug.as_deref().is_some_and(|s| !valid_slug(s)) {
            return Some("slug is not an App slug".into());
        }
        if self.login.as_deref().is_some_and(|s| !valid_login(s)) {
            return Some("login must look like name[bot]".into());
        }
        if self
            .owner_kind
            .as_deref()
            .is_some_and(|k| !["user", "organization"].contains(&k))
        {
            return Some("ownerKind must be user or organization".into());
        }
        None
    }

    pub fn existing(app_id: &str, key_entry: &str, created_ms: i64) -> GithubApp {
        GithubApp {
            app_id: app_id.into(),
            slug: None,
            login: None,
            owner: None,
            owner_kind: None,
            key_entry: key_entry.into(),
            made_by: MADE_BY_EXISTING.into(),
            created_ms,
            extra: Map::new(),
        }
    }
}
