use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, session_of, shown};
use notchling_engine::consent::{Consent, FILE_EDIT};
use notchling_engine::file_edit::{self, Refused};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub const USAGE: &str = "file.edit_request takes {\"path\": an absolute file path, \"reason\": why the user should edit it}";
pub const DONE_USAGE: &str = "file.edit_done takes {\"consentId\": text, \"saved\": true|false}";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const NO_REASON: &str = "Say why the user should edit the file (--reason).";
const MISSING: &str = "There is no file at that path.";
const FOLDER: &str = "That is a folder. Name a file.";
const TOO_BIG: &str = "Only text files up to 1 MB can be edited in Chat.";
const BINARY: &str = "That isn't a text file, so it can't be edited in Chat.";
const UNREADABLE: &str = "That file can't be read.";

pub struct FileAsks {
    me: Weak<FileAsks>,
    consent: Arc<ConsentOps>,
}

fn bad(text: &str, reason: &str) -> ApiError {
    ApiError::bad_request(text.to_string()).with_reason(reason)
}

pub fn checked_path(args: &Value) -> Result<PathBuf, ApiError> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| bad(USAGE, "usage"))?;
    if !path.is_absolute() {
        return Err(bad(USAGE, "usage"));
    }
    editable(&path)?;
    Ok(path)
}

pub fn editable(path: &Path) -> Result<(), ApiError> {
    match file_edit::open(path) {
        Ok(_) => Ok(()),
        Err(Refused::Missing) => Err(bad(MISSING, "missing")),
        Err(Refused::Folder) => Err(bad(FOLDER, "folder")),
        Err(Refused::TooBig(_)) => Err(bad(TOO_BIG, "too_big")),
        Err(Refused::Binary) => Err(bad(BINARY, "binary")),
        Err(Refused::Unreadable(_)) => Err(bad(UNREADABLE, "unreadable")),
    }
}

impl FileAsks {
    pub fn new(consent: Arc<ConsentOps>) -> Arc<FileAsks> {
        let asks = Arc::new_cyclic(|me| FileAsks {
            me: me.clone(),
            consent: consent.clone(),
        });
        consent.register(FILE_EDIT, Arc::new(Apply(asks.me.clone())));
        asks
    }

    fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let path = checked_path(args)?;
        let (reason, expires_in_ms, key) = options(args);
        if reason.as_deref().is_none_or(|r| r.trim().is_empty()) {
            return Err(bad(NO_REASON, "no_reason"));
        }
        let shown_path = path.display().to_string();
        let request = json!({"op": ops::FILE_EDIT_REQUEST, "path": shown_path});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, FILE_EDIT, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED, "key_reused")),
                    None => {}
                }
            }
        }
        let opening = Opening {
            parts: None,
            kind: FILE_EDIT,
            target: shown_path.clone(),
            request,
            change: json!({
                "action": "edit",
                "path": shown_path,
                "secret": file_edit::is_secret(&path),
            }),
            facts: json!([]),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": ops::FILE_EDIT_REQUEST,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn done(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| bad(DONE_USAGE, "usage"))?;
        let saved = args
            .get("saved")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(DONE_USAGE, "usage"))?;
        let row = self.consent.take_for_app(caller, id, FILE_EDIT, None)?;
        let result = outcome(saved);
        self.consent.finish_use(&row, Ok(result.clone()));
        Ok(result)
    }
}

pub fn outcome(saved: bool) -> Value {
    json!({"action": "edit", "saved": saved, "done": true})
}

pub fn said(request: &Value) -> &'static str {
    if request.pointer("/result/saved").and_then(Value::as_bool) == Some(true) {
        "Saved: the user saved the file."
    } else {
        "Cancelled: the user closed the editor without saving."
    }
}

struct Apply(Weak<FileAsks>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        if self.0.upgrade().is_none() {
            return Err("stopping".to_string());
        }
        editable(Path::new(&row.target)).map_err(|e| e.message)
    }
}

impl OpGroup for FileAsks {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::FILE_EDIT_REQUEST => Some(OpSpec::AGENT_ACTS),
            ops::FILE_EDIT_DONE => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::FILE_EDIT_REQUEST => self.request(caller, args),
            ops::FILE_EDIT_DONE => self.done(caller, args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }
}

pub fn wire(ops: crate::daemon_wiring::Ops, consent: Arc<ConsentOps>) -> crate::daemon_wiring::Ops {
    ops.with_group(FileAsks::new(consent))
}

#[cfg(all(test, unix))]
#[path = "file_asks_tests.rs"]
mod file_asks_tests;
