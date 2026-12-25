use super::record::Delegation;
use crate::accounts::claude::{ClaudeAccount, LIST_DOC};
use crate::accounts::ids::AccountIds;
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
    record.tool == "claude" && record.account_label.is_some()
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
