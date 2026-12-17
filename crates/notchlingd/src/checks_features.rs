use super::{bad, ChecksAsks};
use crate::checks_sets::required_path;
use crate::consent_ops::{retry_of, Opening};
use crate::setup_cards::{fact, forbidden, session_of};
use notchling_engine::checks::card;
use notchling_engine::checks::config::sha256_hex;
use notchling_engine::checks::features::{self, FeaturesFile, Loaded, FEATURES_PATH};
use notchling_engine::checks::features_draft::draft;
use notchling_engine::checks::files::DiskFiles;
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_local_api::{ops, ApiError, Caller};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const NO_CHANGE: &str = "features.json already holds exactly that, so there is nothing to change.";
const STALE: &str =
    "features.json changed since you read it. Read it again with checks.features and send the new sha256.";
const NOT_A_FILE: &str = "That content is not a valid features.json";
const LINKED: &str =
    "The .notchling folder or features.json is a link, so Notchling won't write it.";

pub fn shape(loaded: &Loaded) -> Value {
    json!({
        "file": FEATURES_PATH,
        "found": loaded.found,
        "valid": loaded.valid(),
        "sha256": loaded.sha256,
        "error": loaded.error,
        "features": loaded.file.as_ref().map_or(0, |f| f.features.len()),
        "journeys": loaded.file.as_ref().map_or(0, FeaturesFile::journey_count),
    })
}

fn expected(args: &Value) -> Result<Option<Option<String>>, ApiError> {
    match args.get("expectSha256") {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(s)) if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(Some(Some(s.to_ascii_lowercase())))
        }
        Some(_) => Err(bad(
            "expectSha256 is the 64-character sha256 checks.features returned, or null for no file",
        )),
    }
}

fn id_list(file: &FeaturesFile) -> String {
    let mut out = String::new();
    for (i, f) in file.features.iter().enumerate() {
        let next = if i == 0 {
            f.id.clone()
        } else {
            format!(", {}", f.id)
        };
        if !card::fits(&format!("{out}{next}"), card::LIST - 8) {
            out.push_str(", …");
            break;
        }
        out.push_str(&next);
    }
    out
}

fn link_in(root: &Path) -> bool {
    let dir = root.join(".notchling");
    let file = root.join(FEATURES_PATH);
    [dir, file]
        .iter()
        .any(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()))
}

pub fn write(root: &Path, bytes: &[u8]) -> Result<(), String> {
    if link_in(root) {
        return Err(LINKED.to_string());
    }
    let path = root.join(FEATURES_PATH);
    let dir = path
        .parent()
        .ok_or_else(|| "no folder for features.json".to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!(".features.json.{}.tmp", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

impl ChecksAsks {
    pub(super) fn features_get(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_path(args, ops::CHECKS_FEATURES)?;
        let loaded = features::load(&root);
        let mut reply = shape(&loaded);
        reply["project"] = json!(root.display().to_string());
        reply["content"] = json!(loaded.file);
        Ok(reply)
    }

    pub(super) fn features_draft(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_path(args, ops::CHECKS_FEATURES_DRAFT)?;
        let proposal = draft(&DiskFiles::new(&root));
        let current = features::load(&root);
        Ok(json!({
            "project": root.display().to_string(),
            "file": FEATURES_PATH,
            "draft": proposal.file,
            "sources": proposal.sources,
            "features": proposal.file.features.len(),
            "journeys": proposal.file.journey_count(),
            "current": shape(&current),
        }))
    }

    fn proposed(&self, root: &Path, args: &Value) -> Result<FeaturesFile, ApiError> {
        match args.get("content").filter(|v| !v.is_null()) {
            Some(value) => features::parse_value(value)
                .map_err(|e| bad(&format!("{NOT_A_FILE}: {e}")).with_reason("invalid")),
            None => Ok(draft(&DiskFiles::new(root)).file),
        }
    }

    pub(super) fn features_request(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let root = required_path(args, ops::CHECKS_FEATURES_REQUEST_SET)?;
        let project = root.display().to_string();
        let expect = expected(args)?;
        let file = self.proposed(&root, args)?;
        let bytes = file.to_bytes();
        if bytes.len() > features::MAX_BYTES {
            return Err(bad(&format!(
                "{NOT_A_FILE}: it is over {} KiB",
                features::MAX_BYTES / 1024
            ))
            .with_reason("too_long"));
        }
        let sha = sha256_hex(&bytes);
        let current = features::load(&root);
        if let Some(wanted) = expect {
            if wanted != current.sha256 {
                return Err(forbidden(STALE, "stale"));
            }
        }
        if current.sha256.as_deref() == Some(sha.as_str()) {
            return Err(bad(NO_CHANGE).with_reason("no_change"));
        }
        if link_in(&root) {
            return Err(forbidden(LINKED, "link"));
        }
        if !card::fits(&project, card::PROJECT) {
            return Err(
                bad("The project path is too long to show on a card.").with_reason("too_long")
            );
        }
        let content = serde_json::to_value(&file).map_err(|e| ApiError::internal(e.to_string()))?;
        let inner = json!({
            "path": project,
            "content": content,
            "sha256": sha,
            "before": current.sha256,
        });
        let request = json!({
            "op": ops::CHECKS_FEATURES_REQUEST_SET,
            "project": project,
            "sha256": sha,
            "before": current.sha256,
        });
        let vars = json!({
            "project": project,
            "count": file.features.len(),
            "journeys": file.journey_count(),
            "features": id_list(&file),
            "hash": sha,
        });
        let line = if current.found {
            "consent-checks-features-replace"
        } else {
            "consent-checks-features-new"
        };
        self.open_card(
            caller,
            args,
            ops::CHECKS_FEATURES_REQUEST_SET,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#features"),
                request,
                change: json!({
                    "action": "features_set",
                    "project": project,
                    "file": FEATURES_PATH,
                    "sha256": sha,
                    "before": current.sha256,
                    "features": file.features.len(),
                    "journeys": file.journey_count(),
                    "apply": {"op": ops::CHECKS_FEATURES_SET, "args": inner},
                }),
                facts: json!([fact(line, vars)]),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn features_fits(&self, row: &Consent) -> Result<(), String> {
        let project = row.change["project"].as_str().unwrap_or_default();
        let now = features::load(&PathBuf::from(project));
        if json!(now.sha256) == row.change["before"] {
            Ok(())
        } else {
            Err("features.json changed since the card was shown".to_string())
        }
    }

    pub(super) fn features_set(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_path(args, ops::CHECKS_FEATURES_SET)?;
        let file = features::parse_value(&args["content"])
            .map_err(|e| bad(&format!("{NOT_A_FILE}: {e}")).with_reason("invalid"))?;
        let bytes = file.to_bytes();
        let sha = sha256_hex(&bytes);
        if args["sha256"].as_str() != Some(sha.as_str()) {
            return Err(bad("The content does not match the sha256 shown.").with_reason("invalid"));
        }
        let now = features::load(&root);
        if json!(now.sha256) != args["before"] {
            return Err(forbidden(STALE, "stale"));
        }
        write(&root, &bytes).map_err(|e| ApiError::internal(e).with_reason("write_failed"))?;
        Ok(json!({
            "project": root.display().to_string(),
            "file": FEATURES_PATH,
            "sha256": sha,
            "features": file.features.len(),
            "journeys": file.journey_count(),
            "done": true,
        }))
    }
}

#[cfg(test)]
#[path = "checks_features_tests.rs"]
mod checks_features_tests;
