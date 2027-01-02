use super::{bad, ChecksAsks};
use crate::checks_projects::project_root;
use crate::checks_sets::required_folder;
use crate::consent_ops::{retry_of, Opening};
use crate::setup_cards::{fact, forbidden, session_of};
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_local_api::{ops, ApiError, Caller};
use notchling_work::checks::card;
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::features::{self, FeaturesFile, Loaded, FEATURES_PATH};
use notchling_work::checks::features_draft::draft;
use notchling_work::checks::files::DiskFiles;
use notchling_work::checks::write_under::{self, WriteFail};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

const NO_CHANGE: &str = "features.json already holds exactly that, so there is nothing to change.";
const STALE: &str =
    "features.json changed since you read it. Read it again with checks.features and send the new sha256.";
const NOT_A_FILE: &str = "That content is not a valid features.json";
const LINKED: &str =
    "The .notchling folder or features.json is a link, so Notchling won't write it.";
const UNREADABLE: &str = "features.json is there but Notchling can't read it as a file, so it won't replace it. Move it aside or fix it, then ask again.";
const TOO_BIG: &str = "The card can't show all of this map: the project path, the targets or the journey titles are too long or too many. Shorten them or list fewer journeys, then ask again.";
const EMPTY: &str = "There are no features to write. The draft found none; send content with at least one feature and one journey.";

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

fn capped(items: impl Iterator<Item = String>) -> String {
    let mut out = String::new();
    for (i, item) in items.enumerate() {
        let next = if i == 0 { item } else { format!(", {item}") };
        if !card::fits(&format!("{out}{next}"), card::LIST - 8) {
            out.push_str(if i == 0 { "…" } else { ", …" });
            break;
        }
        out.push_str(&next);
    }
    out
}

fn id_list(file: &FeaturesFile) -> String {
    capped(file.features.iter().map(|f| f.id.clone()))
}

fn target_list(file: &FeaturesFile) -> String {
    file.targets
        .iter()
        .map(|t| match &t.url {
            Some(url) => format!("{} {url}", t.id),
            None => t.id.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn step_count(file: &FeaturesFile) -> usize {
    file.features
        .iter()
        .flat_map(|f| &f.journeys)
        .map(|j| j.steps.len())
        .sum()
}

pub(super) fn shows(text: &str, max: usize) -> bool {
    card::fits(text, max) && !text.chars().any(|c| c.is_control() || features::hidden(c))
}

fn journey_items(file: &FeaturesFile) -> Vec<Value> {
    file.features
        .iter()
        .flat_map(|f| {
            f.journeys
                .iter()
                .map(|j| json!({"feature": f.id, "title": j.title, "count": j.steps.len()}))
        })
        .collect()
}

fn journeys_size(file: &FeaturesFile) -> usize {
    file.features
        .iter()
        .flat_map(|f| {
            f.journeys
                .iter()
                .map(|j| f.id.chars().count() + j.title.chars().count() + 24)
        })
        .sum()
}

fn unsupported() -> ApiError {
    bad(notchling_locale::consent::checks_features_unsupported()).with_reason("unsupported")
}

fn card_facts(
    line: &str,
    project: &str,
    file: &FeaturesFile,
    sha: &str,
) -> Result<Value, ApiError> {
    let targets = target_list(file);
    let journeys_fit = journeys_size(file) <= card::JOURNEYS
        && file
            .features
            .iter()
            .flat_map(|f| &f.journeys)
            .all(|j| shows(&j.title, features::MAX_TEXT));
    if !shows(project, card::PROJECT) || !shows(&targets, card::TARGETS) || !journeys_fit {
        return Err(bad(TOO_BIG).with_reason("too_long"));
    }
    let mut facts = vec![fact(
        line,
        json!({
            "project": project,
            "count": file.features.len(),
            "journeys": file.journey_count(),
            "features": id_list(file),
            "hash": sha,
        }),
    )];
    let steps = step_count(file);
    facts.push(if steps == 0 {
        fact("consent-checks-features-no-steps", json!({}))
    } else {
        fact("consent-checks-features-steps", json!({"count": steps}))
    });
    if !file.targets.is_empty() {
        facts.push(fact(
            "consent-checks-features-targets",
            json!({"count": file.targets.len(), "targets": targets}),
        ));
    }
    facts.push(fact(
        "consent-checks-features-journeys",
        json!({"count": file.journey_count(), "journeys": journey_items(file)}),
    ));
    Ok(json!(facts))
}

fn refuse_blocked(current: &Loaded) -> Result<(), ApiError> {
    if current.link {
        return Err(forbidden(LINKED, "link"));
    }
    if current.blocked() {
        let why = current.error.clone().unwrap_or_default();
        return Err(forbidden(&format!("{UNREADABLE} ({why})"), "unreadable"));
    }
    Ok(())
}

pub(crate) fn project_lock(root: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
    let mut locks = LOCKS
        .get_or_init(|| Mutex::new(BTreeMap::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    locks.entry(key).or_default().clone()
}

fn write(root: &Path, bytes: &[u8]) -> Result<(), ApiError> {
    features::save(root, bytes).map_err(|fail| match fail {
        WriteFail::Link => forbidden(LINKED, "link"),
        WriteFail::NotAFile => forbidden(UNREADABLE, "unreadable"),
        WriteFail::Exists => forbidden(STALE, "stale"),
        WriteFail::Io(why) => ApiError::internal(why).with_reason("write_failed"),
        WriteFail::Unsupported => unsupported(),
    })
}

pub fn replace(root: &Path, bytes: &[u8], before: &Value) -> Result<(), ApiError> {
    let lock = project_lock(root);
    let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let now = features::load(root);
    refuse_blocked(&now)?;
    if json!(now.sha256) != *before {
        return Err(forbidden(STALE, "stale"));
    }
    write(root, bytes)
}

impl ChecksAsks {
    pub(super) fn features_get(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_folder(args, ops::CHECKS_FEATURES)?;
        let loaded = features::load(&root);
        let mut reply = shape(&loaded);
        reply["project"] = json!(root.display().to_string());
        reply["content"] = json!(loaded.file);
        Ok(reply)
    }

    pub(super) fn features_draft(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_folder(args, ops::CHECKS_FEATURES_DRAFT)?;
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
        let value = match args.get("content").filter(|v| !v.is_null()) {
            Some(value) => value.clone(),
            None => {
                let file = draft(&DiskFiles::new(root)).file;
                if file.features.is_empty() {
                    return Err(bad(EMPTY).with_reason("empty"));
                }
                serde_json::to_value(&file).map_err(|e| ApiError::internal(e.to_string()))?
            }
        };
        if value["features"].as_array().is_some_and(Vec::is_empty) {
            return Err(bad(EMPTY).with_reason("empty"));
        }
        features::parse_value(&value)
            .map_err(|e| bad(&format!("{NOT_A_FILE}: {e}")).with_reason("invalid"))
    }

    pub(super) fn features_request(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let root = required_folder(args, ops::CHECKS_FEATURES_REQUEST_SET)?;
        if !write_under::SUPPORTED {
            return Err(unsupported());
        }
        let folder = root.display().to_string();
        let project = project_root(&root).display().to_string();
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
        refuse_blocked(&current)?;
        if let Some(wanted) = expect {
            if wanted != current.sha256 {
                return Err(forbidden(STALE, "stale"));
            }
        }
        if current.sha256.as_deref() == Some(sha.as_str()) {
            return Err(bad(NO_CHANGE).with_reason("no_change"));
        }
        if !card::fits(&folder, card::PROJECT) {
            return Err(
                bad("The project path is too long to show on a card.").with_reason("too_long")
            );
        }
        let content = serde_json::to_value(&file).map_err(|e| ApiError::internal(e.to_string()))?;
        let inner = json!({
            "path": folder,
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
        let line = if current.found {
            "consent-checks-features-replace"
        } else {
            "consent-checks-features-new"
        };
        let facts = card_facts(line, &folder, &file, &sha)?;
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
                facts,
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn features_fits(&self, row: &Consent) -> Result<(), String> {
        let project = row.change["project"].as_str().unwrap_or_default();
        let folder = row.change["apply"]["args"]["path"]
            .as_str()
            .unwrap_or(project);
        let now = features::load(&PathBuf::from(folder));
        if json!(now.sha256) == row.change["before"] {
            Ok(())
        } else {
            Err("features.json changed since the card was shown".to_string())
        }
    }

    pub(super) fn features_set(&self, args: &Value) -> Result<Value, ApiError> {
        let root = required_folder(args, ops::CHECKS_FEATURES_SET)?;
        let file = features::parse_value(&args["content"])
            .map_err(|e| bad(&format!("{NOT_A_FILE}: {e}")).with_reason("invalid"))?;
        let bytes = file.to_bytes();
        let sha = sha256_hex(&bytes);
        if args["sha256"].as_str() != Some(sha.as_str()) {
            return Err(bad("The content does not match the sha256 shown.").with_reason("invalid"));
        }
        replace(&root, &bytes, &args["before"])?;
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

#[cfg(all(test, unix))]
#[path = "features_tests.rs"]
mod checks_features_tests;
