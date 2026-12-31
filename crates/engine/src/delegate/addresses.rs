use super::record::Delegation;
use crate::accounts::claude::{ClaudeAccount, LIST_DOC};
use crate::accounts::ids::{is_hex_id, AccountIds};
use crate::contract::accounts::provider_of;
use crate::docfile::DocFile;
use crate::providers::ProviderId;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_secs(30);

struct Kept {
    from: Arc<Vec<Delegation>>,
    shown: Arc<Vec<Delegation>>,
    whole: bool,
    at: Instant,
}

fn cache() -> &'static Mutex<HashMap<PathBuf, Kept>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Kept>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

fn masked(record: &Delegation) -> bool {
    record.account_label.is_some()
}

fn known(data_dir: &Path) -> Option<HashMap<String, String>> {
    let daemon = data_dir.join("daemon");
    let ids = AccountIds::kept_in(&daemon)?;
    let text = DocFile::new(data_dir, LIST_DOC, daemon.join("accounts.json"))
        .read()
        .ok()??;
    let saved: Vec<ClaudeAccount> = serde_json::from_str(&text).ok()?;
    Some(
        saved
            .into_iter()
            .filter(|a| !a.email.is_empty())
            .filter_map(|a| Some((ids.id(ProviderId::CLAUDE_CODE, &a.id)?, a.email)))
            .collect(),
    )
}

#[derive(Default)]
pub(super) struct Keys {
    ids: Option<AccountIds>,
    emails: HashMap<String, Option<String>>,
}

impl Keys {
    pub(super) fn of(data_dir: &Path) -> Keys {
        Keys {
            ids: AccountIds::kept_in(&data_dir.join("daemon")),
            emails: HashMap::new(),
        }
    }

    pub(super) fn with_emails(data_dir: &Path) -> Keys {
        let mut emails: HashMap<String, Option<String>> = HashMap::new();
        for (id, email) in known(data_dir).unwrap_or_default() {
            emails
                .entry(email)
                .and_modify(|id| *id = None)
                .or_insert(Some(id));
        }
        Keys {
            emails,
            ..Keys::of(data_dir)
        }
    }

    pub(super) fn of_account(&self, tool: &str, name: &str) -> String {
        if name.is_empty() || is_hex_id(name, "acct-") {
            return name.to_string();
        }
        let provider = provider_of(tool);
        let of_email = self.emails.get(name);
        if let Some(id) = of_email.filter(|_| provider == Some(ProviderId::CLAUDE_CODE)) {
            return id.clone().unwrap_or_default();
        }
        provider
            .and_then(|provider| self.ids.as_ref()?.id(provider, name))
            .unwrap_or_else(|| name.to_string())
    }
}

pub fn in_full(data_dir: &Path, records: Arc<Vec<Delegation>>) -> Arc<Vec<Delegation>> {
    if !records.iter().any(masked) {
        return records;
    }
    let mut cache = cache().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(kept) = cache.get(data_dir) {
        if Arc::ptr_eq(&kept.from, &records) && (kept.whole || kept.at.elapsed() < RETRY) {
            return kept.shown.clone();
        }
    }
    let known = known(data_dir).unwrap_or_default();
    let mut whole = true;
    let mut shown = records.as_ref().clone();
    for record in shown.iter_mut().filter(|r| masked(r)) {
        match record.account.as_ref().and_then(|id| known.get(id)) {
            Some(email) => {
                record.account = Some(email.clone());
                record.account_label = None;
            }
            None => whole = false,
        }
    }
    let shown = Arc::new(shown);
    cache.insert(
        data_dir.to_path_buf(),
        Kept {
            from: records,
            shown: shown.clone(),
            whole,
            at: Instant::now(),
        },
    );
    shown
}
