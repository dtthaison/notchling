use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::disk::folders::{self as folders, Entry, GitMerged, Merged, Procs, SystemProcs};
use crate::inbox_ops::{Responder, Why};
use crate::setup_cards::{dry_run, fact, shown};
use notchling_engine::consent::{Consent, DISK_CLEAN};
use notchling_engine::delegate::build_target;
use notchling_engine::inbox::{ActionId, Item};
use notchling_events::kinds::choices::Answerer;
use notchling_local_api::{ops, ApiError, Caller, ClientKind, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};

const NO_CARDS: &str = "Build folders can't be asked about here.";
const TARGET: &str = "build-folders";

pub struct Cleaner {
    data_dir: PathBuf,
    root: PathBuf,
    merged: Arc<dyn Merged>,
    procs: Arc<dyn Procs>,
    consent: OnceLock<Weak<ConsentOps>>,
}

pub fn entry_json(entry: &Entry) -> Value {
    json!({
        "target": entry.record.target,
        "worktree": entry.record.worktree,
        "branch": entry.record.branch,
        "bytes": entry.size,
        "size": folders::size_text(entry.size),
        "state": entry.why.name(),
        "canDelete": entry.why.can_go(),
        "recordedMs": entry.record.recorded_ms,
    })
}

impl Cleaner {
    pub fn new(
        data_dir: PathBuf,
        root: PathBuf,
        merged: Arc<dyn Merged>,
        procs: Arc<dyn Procs>,
    ) -> Arc<Cleaner> {
        Arc::new(Cleaner {
            data_dir,
            root,
            merged,
            procs,
            consent: OnceLock::new(),
        })
    }

    pub fn for_daemon(data_dir: PathBuf) -> Arc<Cleaner> {
        Cleaner::new(
            data_dir,
            build_target::shared_root(),
            Arc::new(GitMerged),
            Arc::new(SystemProcs),
        )
    }

    pub fn set_consent(self: &Arc<Self>, consent: &Arc<ConsentOps>) {
        if self.consent.set(Arc::downgrade(consent)).is_ok() {
            consent.register(DISK_CLEAN, Arc::new(Apply(Arc::downgrade(self))));
        }
    }

    pub fn entries(&self) -> Vec<Entry> {
        folders::list(
            &self.data_dir,
            &self.root,
            self.merged.as_ref(),
            self.procs.as_ref(),
        )
    }

    pub fn overview(&self, count: usize) -> (Vec<Entry>, bool) {
        let mut found = self.entries();
        let can = found.iter().any(|e| e.why.can_go());
        found.sort_by(|a, b| {
            b.size
                .cmp(&a.size)
                .then_with(|| a.record.target.cmp(&b.record.target))
        });
        found.truncate(count);
        (found, can)
    }

    fn cards(&self) -> Result<Arc<ConsentOps>, ApiError> {
        self.consent
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal(NO_CARDS))
    }

    fn opening(&self, doomed: &[&Entry], args: &Value) -> Opening {
        let (reason, expires_in_ms, key) = options(args);
        let bytes: u64 = doomed.iter().map(|e| e.size).sum();
        Opening {
            parts: None,
            kind: DISK_CLEAN,
            target: TARGET.to_string(),
            request: json!({"op": ops::DISK_CLEAN, "folders": doomed.len(), "bytes": bytes}),
            change: json!({
                "folders": doomed
                    .iter()
                    .map(|e| json!({"target": e.record.target, "bytes": e.size}))
                    .collect::<Vec<_>>(),
                "bytes": bytes,
            }),
            facts: Value::Array(
                doomed
                    .iter()
                    .map(|e| {
                        fact(
                            "disk-clean-line",
                            json!({
                                "size": folders::size_text(e.size),
                                "folder": e.record.target,
                                "why": e.why.name(),
                                "branch": e.record.branch,
                            }),
                        )
                    })
                    .collect(),
            ),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        }
    }

    pub fn clean(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let entries = self.entries();
        let listed = Value::Array(entries.iter().map(entry_json).collect());
        let doomed: Vec<&Entry> = entries.iter().filter(|e| e.why.can_go()).collect();
        if doomed.is_empty() {
            return Ok(json!({
                "free": true,
                "dryRun": dry_run(args),
                "folders": listed,
                "request": null,
                "cleaned": 0,
                "freedBytes": 0,
            }));
        }
        let consent = self.cards()?;
        let opening = self.opening(&doomed, args);
        if dry_run(args) {
            let would = consent.would(&opening)?;
            return Ok(json!({
                "dryRun": true,
                "op": ops::DISK_CLEAN,
                "would": "ask",
                "folders": listed,
                "request": would,
                "error": null,
            }));
        }
        let opened = consent.open(caller, opening)?;
        let mut reply = shown(&consent, opened.row());
        reply["folders"] = listed;
        Ok(reply)
    }

    pub fn ask_for_user(&self) -> Result<Value, ApiError> {
        let own = Caller {
            tier: Tier::App,
            client: ClientKind::App,
            peer: None,
            pid: Some(std::process::id()),
        };
        self.clean(&own, &json!({}))
    }

    fn apply(&self, wanted: &[String]) -> Value {
        let mut count = 0u64;
        let mut freed = 0u64;
        for entry in self
            .entries()
            .iter()
            .filter(|e| wanted.contains(&e.record.target))
        {
            if folders::remove(&self.data_dir, &self.root, entry) {
                count += 1;
                freed = freed.saturating_add(entry.size);
            }
        }
        json!({"cleaned": count, "freedBytes": freed, "size": folders::size_text(freed)})
    }
}

struct Apply(Weak<Cleaner>);

impl Handler for Apply {
    fn apply(
        &self,
        row: &Consent,
        _by: Option<Answerer>,
        _device: Option<&str>,
    ) -> Result<Value, String> {
        let cleaner = self.0.upgrade().ok_or_else(|| NO_CARDS.to_string())?;
        let wanted: Vec<String> = row.change["folders"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f["target"].as_str().map(str::to_string))
            .collect();
        Ok(cleaner.apply(&wanted))
    }
}

pub struct CleanButton {
    cleaner: Arc<Cleaner>,
    why: Why,
}

impl CleanButton {
    pub fn new(cleaner: Arc<Cleaner>) -> CleanButton {
        CleanButton {
            cleaner,
            why: Why::default(),
        }
    }
}

impl Responder for CleanButton {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        match action {
            ActionId::Discard => match self.cleaner.ask_for_user() {
                Ok(reply) if reply["free"] == true => {
                    self.why.refuse(notchling_locale::disk::clean_nothing_now())
                }
                Ok(_) => true,
                Err(_) => self.why.refuse(notchling_locale::inbox::refused_clean()),
            },
            ActionId::Done => true,
            _ => false,
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

pub fn lines_of(reply: &Value) -> Vec<String> {
    use notchling_locale::disk as words;
    let folders = reply["folders"].as_array().cloned().unwrap_or_default();
    if folders.is_empty() {
        return vec![words::clean_none().to_string()];
    }
    let mut lines: Vec<String> = folders
        .iter()
        .map(|f| {
            let branch = f["branch"].as_str().unwrap_or_default();
            let why = match f["state"].as_str() {
                Some("gone") => words::clean_why_gone().to_string(),
                Some("merged") => words::clean_why_merged(branch),
                Some("open") => words::clean_why_open(branch),
                Some("running") => words::clean_why_running().to_string(),
                _ => words::clean_why_unknown().to_string(),
            };
            words::clean_line(
                f["size"].as_str().unwrap_or("0.0"),
                f["target"].as_str().unwrap_or_default(),
                &why,
            )
        })
        .collect();
    let deletable: u64 = folders
        .iter()
        .filter(|f| f["canDelete"] == true)
        .filter_map(|f| f["bytes"].as_u64())
        .sum();
    lines.push(if deletable == 0 {
        words::clean_nothing().to_string()
    } else if reply["dryRun"] == true {
        words::clean_would(&folders::size_text(deletable))
    } else {
        words::clean_asked(&folders::size_text(deletable))
    });
    lines
}

pub fn done_line(request: &Value) -> String {
    use notchling_locale::disk as words;
    let result = &request["result"];
    let count = result["cleaned"].as_u64().unwrap_or_default();
    let size = result["size"].as_str().unwrap_or("0.0");
    words::clean_done(&count.to_string(), size)
}

#[cfg(test)]
#[path = "clean_tests.rs"]
mod tests;
