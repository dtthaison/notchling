use super::features::project_lock;
use super::setup_pending::PendingGate;
use super::{bad, card_vars, ChecksAsks, KEY_REUSED};
use crate::checks_gate::{edited, GATE_SET};
use crate::checks_projects::project_root;
use crate::checks_sets::{find, required_folder, required_path, state_of};
use crate::consent_ops::{options, retry_of, Opening};
use crate::setup_cards::{dry_run, fact, forbidden, session_of, shown, switch_off};
use crate::switches::INSTALL_OFF;
use notchling_engine::consent::{Consent, CHECKS_APPROVE};
use notchling_local_api::{ops, ApiError, Caller, ClientKind, Tier};
use notchling_locale as t;
use notchling_work::checks::config::{self, CONFIG_PATH};
use notchling_work::checks::draft::{
    draft_dir, package_scripts, script_preview, stack_hash, MAX_SCRIPT_SHOWN,
};
use notchling_work::checks::files::{probe_under, DiskFiles, Probe, MAX_SCRIPT};
use notchling_work::checks::gate::RETRIES_RANGE;
use notchling_work::checks::turn_gate_judge;
use notchling_work::checks::undo::Written;
use notchling_work::checks::write_under::{self, WriteFail};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type Installer = Arc<dyn Fn() -> Result<Value, ApiError> + Send + Sync>;
pub type SetupRunner = Arc<dyn Fn(&str, &str) -> Result<Value, ApiError> + Send + Sync>;

pub(super) const SET_UP: &str =
    "Checks are set up for this project already: every set is approved, Gate on Stop is on and the Stop hook is installed.";
pub(super) const WORKTREE_NO_FILE: &str =
    "Checks are set up in the main checkout, but this worktree has no .notchling/checks.json. Commit .notchling/checks.json in the main checkout so Gate on Stop runs here.";
const OFF_ALREADY: &str = "Gate on Stop is off for this project already.";
pub(super) const NIGHTLY: &str = "nightly";
const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_FAIL_LINES: usize = 5;
const MAX_LINE_CHARS: usize = 160;
const LINKED: &str = "The .notchling folder or checks.json is a link, so Notchling won't write it.";
const EXISTS: &str =
    "This project already has .notchling/checks.json; an existing file is never overwritten.";
const NOT_DIR: &str = ".notchling exists and is not a folder, so Notchling won't write there.";
const UNSUPPORTED: &str = "Writing .notchling/checks.json is not supported on this system yet.";

pub struct Missing {
    pub sets: Vec<(String, String)>,
    pub gate: Option<Value>,
    pub feedback: Vec<String>,
    pub hook: bool,
}

impl Missing {
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty() && self.gate.is_none() && !self.hook
    }
}

pub(super) struct WriteSpec {
    pub content: String,
    pub sha256: String,
    pub source: &'static str,
    pub stack_hash: Option<String>,
    pub dir_stamp: Option<String>,
}

pub(super) fn retries_of(args: &Value) -> Result<Option<u64>, ApiError> {
    match args.get("retries") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_u64() {
            Some(n) if (RETRIES_RANGE.0 as u64..=RETRIES_RANGE.1 as u64).contains(&n) => {
                Ok(Some(n))
            }
            _ => Err(ApiError::bad_request(format!(
                "retries is {} to {}",
                RETRIES_RANGE.0, RETRIES_RANGE.1
            ))),
        },
    }
}

pub(super) fn warm_of(args: &Value) -> Result<Option<bool>, ApiError> {
    match args.get("warm") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(on)) => Ok(Some(*on)),
        Some(_) => Err(ApiError::bad_request("warm is true or false")),
    }
}

fn file_arg(args: &Value) -> Result<Option<String>, ApiError> {
    match args.get("file") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            if text.len() > MAX_FILE_BYTES {
                return Err(bad("the check file is over 256 KiB").with_reason("too_long"));
            }
            Ok(Some(text.clone()))
        }
        Some(_) => Err(ApiError::bad_request(
            "file must be the JSON text of checks.json",
        )),
    }
}

fn dir_stamp(root: &Path) -> Result<Option<String>, WriteFail> {
    let dir = root.join(".notchling");
    let meta = match std::fs::symlink_metadata(&dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(WriteFail::Io(e.to_string())),
    };
    if meta.file_type().is_symlink() {
        return Err(WriteFail::Link);
    }
    if !meta.is_dir() {
        return Err(WriteFail::NotAFile);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(Some(format!("{}:{}", meta.dev(), meta.ino())))
    }
    #[cfg(not(unix))]
    {
        Ok(Some("dir".to_string()))
    }
}

fn write_error(fail: WriteFail) -> ApiError {
    match fail {
        WriteFail::Link => forbidden(LINKED, "link"),
        WriteFail::Exists => bad(EXISTS).with_reason("file_exists"),
        WriteFail::NotAFile => forbidden(NOT_DIR, "not_a_file"),
        WriteFail::Unsupported => bad(UNSUPPORTED).with_reason("unsupported"),
        WriteFail::Io(why) => ApiError::internal(why).with_reason("write_failed"),
    }
}

pub fn require_applied(reply: Value) -> Result<Value, ApiError> {
    if reply.get("applied").and_then(Value::as_bool) == Some(true) {
        return Ok(reply);
    }
    let message = reply
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or(INSTALL_OFF);
    Err(switch_off(message))
}

pub(crate) fn check_hook_reply(reply: Value) -> Result<Value, ApiError> {
    if reply.get("applied").is_some() {
        return require_applied(reply);
    }
    Ok(reply)
}

pub(crate) fn resolve_project(
    folder: &Path,
    home: Option<&Path>,
    temp_roots: &[PathBuf],
) -> Option<PathBuf> {
    let mut stop_at = temp_roots.to_vec();
    if let Some(h) = home {
        stop_at.push(std::fs::canonicalize(h).unwrap_or_else(|_| h.to_path_buf()));
    }
    let repo = crate::checks_project::repo_or_dir(folder, &stop_at)?;
    let found = crate::checks_project::project_of(folder)
        .filter(|existing| existing.starts_with(&repo))
        .unwrap_or(repo);
    Some(project_root(&found))
}

fn only_a_worktree_has_it(given: &Path, root: &Path) -> Result<(), ApiError> {
    if !matches!(
        probe_under(root, CONFIG_PATH, MAX_FILE_BYTES),
        Probe::Missing
    ) {
        return Ok(());
    }
    let own = crate::checks_project::project_of(given).filter(|own| own != root);
    let Some(own) = own.filter(|own| project_root(own) == root) else {
        return Ok(());
    };
    let words = t::settings::checks_setup_worktree_file(
        &own.display().to_string(),
        &root.display().to_string(),
        GATE_SET,
    );
    Err(bad(&words).with_reason("worktree_own_file"))
}

pub(crate) fn script_facts(root: &Path, set: &config::ResolvedSet) -> (Vec<Value>, bool) {
    let mut out = Vec::new();
    let mut not_all_shown = false;
    for s in &set.steps {
        let Some(found) = package_scripts(root, &s.run) else {
            continue;
        };
        not_all_shown |= found.not_all_shown;
        for (name, raw) in found.entries {
            let command = if name == found.root {
                s.run.join(" ")
            } else {
                format!("{} run {name}", found.pm)
            };
            let (runs, more) = script_preview(&raw, MAX_SCRIPT_SHOWN);
            let mut args = json!({
                "command": command,
                "runs": runs,
            });
            if more > 0 {
                args["more"] = json!(more);
            }
            out.push(fact("consent-checks-setup-script", args));
        }
    }
    (out, not_all_shown)
}

fn validate_write_file(loaded: &config::Loaded) -> Result<(), ApiError> {
    if let Some(err) = &loaded.error {
        return Err(bad(&format!(
            "The check file passed with --file is invalid: {err}. Fix it and pass it again."
        ))
        .with_reason("invalid_file"));
    }
    for entry in &loaded.sets {
        match entry {
            Err((name, err)) => {
                return Err(bad(&format!(
                    "The '{name}' set cannot be read: {err}. Fix or remove it from the file passed with --file."
                ))
                .with_reason("invalid_set"));
            }
            Ok((set, _)) if set.name == NIGHTLY => {
                return Err(bad(
                    "A check file passed with --file cannot define a 'nightly' set. Remove 'nightly' from the file and pass it again, or configure nightly separately.",
                )
                .with_reason("nightly_not_allowed"));
            }
            Ok(_) => {}
        }
    }
    find(loaded, GATE_SET)?;
    Ok(())
}

fn step(name: &str, extra: Value, result: Result<Value, ApiError>) -> (Value, bool) {
    let mut row = json!({"step": name});
    if let (Some(row), Some(extra)) = (row.as_object_mut(), extra.as_object()) {
        row.extend(extra.clone());
    }
    match result {
        Ok(reply) => {
            row["ok"] = json!(true);
            row["result"] = reply;
            (row, true)
        }
        Err(e) => {
            row["ok"] = json!(false);
            row["error"] = json!(e.message);
            if let Some(reason) = e
                .data
                .as_ref()
                .and_then(|d| d.get("reason"))
                .and_then(Value::as_str)
            {
                row["reason"] = json!(reason);
            }
            (row, false)
        }
    }
}

fn first_lines(output: &str) -> Vec<String> {
    output
        .lines()
        .map(|line| {
            let cleaned: String = line
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let trimmed = cleaned.trim();
            trimmed.chars().take(MAX_LINE_CHARS).collect::<String>()
        })
        .filter(|line| !line.is_empty())
        .take(MAX_FAIL_LINES)
        .collect()
}

fn run_verdict(reply: &Value) -> (String, Option<String>, Vec<String>) {
    let result = reply.pointer("/run/result");
    let verdict = result
        .and_then(|r| r.get("verdict"))
        .and_then(Value::as_str)
        .unwrap_or("error")
        .to_string();
    if verdict == "pass" {
        return (verdict, None, Vec::new());
    }
    let failed = result
        .and_then(|r| r.get("steps"))
        .and_then(Value::as_array)
        .and_then(|steps| {
            steps
                .iter()
                .find(|s| s.get("verdict").and_then(Value::as_str) != Some("pass"))
        });
    let step_id = failed
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let lines = failed
        .and_then(|s| s.get("output"))
        .and_then(Value::as_str)
        .map(first_lines)
        .unwrap_or_default();
    (verdict, step_id, lines)
}

fn verify_write_target(
    root: &Path,
    content: &str,
    sha256: &str,
    source: &str,
    want_stack_hash: Option<&str>,
    want_dir_stamp: Option<&str>,
    sets: &[Value],
) -> Result<(), (String, &'static str)> {
    if config::sha256_hex(content.as_bytes()) != sha256 {
        return Err((
            "the check file content no longer matches the approved hash".to_string(),
            "stale",
        ));
    }
    match probe_under(root, CONFIG_PATH, MAX_FILE_BYTES) {
        Probe::Missing => {}
        Probe::File(_) => {
            return Err((
                "a .notchling/checks.json file appeared since the card was shown".to_string(),
                "file_exists",
            ))
        }
        Probe::Refused(why) => return Err((format!("{CONFIG_PATH} {why}"), "link")),
        Probe::Folder => return Err((format!("{CONFIG_PATH} is a folder"), "not_a_file")),
    }
    match dir_stamp(root) {
        Ok(now) if now.as_deref() == want_dir_stamp => {}
        Ok(_) => {
            return Err((
                "the .notchling folder changed since the card was shown".to_string(),
                "stale",
            ))
        }
        Err(WriteFail::Link) => return Err((LINKED.to_string(), "link")),
        Err(WriteFail::NotAFile) => return Err((NOT_DIR.to_string(), "not_a_file")),
        Err(WriteFail::Io(why)) => return Err((why, "stale")),
        Err(WriteFail::Exists) => return Err((EXISTS.to_string(), "file_exists")),
        Err(WriteFail::Unsupported) => return Err((UNSUPPORTED.to_string(), "unsupported")),
    }
    if source == "draft" {
        if let Some(want) = want_stack_hash {
            if stack_hash(&DiskFiles::new(root)) != want {
                return Err((
                    "the project's stack files changed since the card was shown".to_string(),
                    "stale",
                ));
            }
        }
    }
    let loaded = config::load_from(Some(content.as_bytes().to_vec()), &|p| {
        probe_under(root, p, MAX_SCRIPT)
    });
    for shown in sets {
        let name = shown["set"].as_str().unwrap_or_default();
        match find(&loaded, name) {
            Ok((_, hash)) if shown["hash"] == hash => {}
            Ok(_) => {
                return Err((
                    format!("the {name} set changed since the card was shown"),
                    "stale",
                ))
            }
            Err(e) => return Err((e.message, "stale")),
        }
    }
    Ok(())
}

pub(super) struct SetupFacts {
    pub facts: Vec<Value>,
    pub shown_sets: Vec<Value>,
    pub sets: Vec<Value>,
}

pub(super) fn setup_facts(
    root: &Path,
    project: &str,
    loaded: &config::Loaded,
    missing: &Missing,
    write: Option<&WriteSpec>,
) -> Result<SetupFacts, ApiError> {
    let mut facts = Vec::new();
    if let Some(spec) = write {
        facts.push(fact(
            "consent-checks-setup-write",
            json!({"project": project, "file": CONFIG_PATH, "hash": spec.sha256}),
        ));
        facts.push(fact("consent-checks-setup-worktrees", json!({})));
    }
    let mut shown_sets = Vec::new();
    let mut scripts_unshown = false;
    for (name, hash) in &missing.sets {
        let (set, _) = find(loaded, name)?;
        facts.push(fact(
            "consent-checks-approve",
            card_vars(project, set, hash)?,
        ));
        let (script_lines, unshown) = script_facts(root, set);
        facts.extend(script_lines);
        scripts_unshown |= unshown;
        shown_sets.push(json!({"set": name, "hash": hash, "steps": set.steps}));
    }
    if scripts_unshown {
        facts.push(fact("consent-checks-setup-script-unshown", json!({})));
    }
    if let Some(gate) = &missing.gate {
        facts.push(fact(
            "consent-checks-setup-gate",
            json!({"project": project, "set": GATE_SET, "retries": gate["maxRetries"].to_string()}),
        ));
    }
    if !missing.feedback.is_empty() {
        facts.push(fact(
            "consent-checks-setup-feedback",
            json!({"project": project, "tools": missing.feedback.join(", ")}),
        ));
    }
    if missing.hook {
        facts.push(fact("consent-checks-setup-hook", json!({})));
    }
    let sets: Vec<Value> = missing
        .sets
        .iter()
        .map(|(name, hash)| json!({"set": name, "hash": hash}))
        .collect();
    Ok(SetupFacts {
        facts,
        shown_sets,
        sets,
    })
}

impl ChecksAsks {
    pub(crate) fn missing(
        &self,
        root: &Path,
        loaded: &config::Loaded,
        retries: Option<u64>,
        warm: Option<bool>,
    ) -> Result<Missing, ApiError> {
        find(loaded, GATE_SET)?;
        let project = root.display().to_string();
        let approvals = self.checks.sets.approvals_ref();
        let sets = loaded
            .sets
            .iter()
            .filter_map(|entry| entry.as_ref().ok())
            .filter(|(set, _)| set.name != NIGHTLY)
            .filter(|(set, hash)| {
                let approved = approvals.and_then(|a| a.get(&project, &set.name, hash));
                state_of(approved.as_ref(), hash) != "approved"
            })
            .map(|(set, hash)| (set.name.clone(), hash.clone()))
            .collect();
        let now = self.checks.gate_settings_of(&project)?;
        let mut feedback = Vec::new();
        let gate = (!now.on).then(|| {
            let mut gate =
                json!({"on": true, "maxRetries": retries.unwrap_or(u64::from(now.retries()))});
            if let Some(warm) = warm {
                gate["warmStart"] = json!(warm);
            }
            let tools = turn_gate_judge::missing_feedback(&now);
            if !tools.is_empty() {
                let mut map = Map::new();
                for tool in tools {
                    map.insert(tool.as_str().to_string(), Value::Bool(true));
                    feedback.push(tool.as_str().to_string());
                }
                gate["feedback"] = Value::Object(map);
            }
            gate
        });
        let hook = self.checks.hook_missing();
        Ok(Missing {
            sets,
            gate,
            feedback,
            hook,
        })
    }

    pub(super) fn setup_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier == Tier::App
            && caller.client == ClientKind::App
            && args.get("ask").and_then(Value::as_bool) == Some(true)
        {
            let given = required_folder(args, ops::CHECKS_SETUP_REQUEST)?;
            let root = project_root(&given);
            only_a_worktree_has_it(&given, &root)?;
            return self.set_up_from(&root, args["lesson"].as_str());
        }
        let who = self.consent.who(caller);
        session_of(&who)?;
        let given_root = required_folder(args, ops::CHECKS_SETUP_REQUEST)?;
        let temp_roots = self.checks.offers.temp_roots();
        let home = self.checks.sets.home.as_deref();
        let root =
            resolve_project(&given_root, home, &temp_roots).unwrap_or_else(|| given_root.clone());
        only_a_worktree_has_it(&given_root, &root)?;
        let given = file_arg(args)?;
        match probe_under(&root, CONFIG_PATH, MAX_FILE_BYTES) {
            Probe::Refused(why) => return Err(forbidden(&format!("{CONFIG_PATH} {why}"), "link")),
            Probe::Folder => {
                return Err(forbidden(
                    &format!("{CONFIG_PATH} is a folder"),
                    "not_a_file",
                ))
            }
            Probe::File(_) => {
                if given.is_some() {
                    return Err(bad(EXISTS).with_reason("file_exists"));
                }
                self.checks.inherit(&root);
                let (loaded, _) = self.checks.nightly.configuration(&root);
                let worktree_missing = crate::checks_project::project_of(&given_root).is_none();
                return self.setup_open(caller, args, &root, &loaded, None, worktree_missing);
            }
            Probe::Missing => {}
        }
        if !write_under::SUPPORTED {
            return Err(bad(UNSUPPORTED).with_reason("unsupported"));
        }
        let (content, source, stack_hash) = match given {
            Some(text) => (text, "file", None),
            None => {
                let draft = draft_dir(&root).map_err(|e| bad(&e.reason).with_reason("no_draft"))?;
                (draft.text, "draft", Some(draft.stack_hash))
            }
        };
        let bytes = content.as_bytes().to_vec();
        let loaded = config::load_from(Some(bytes.clone()), &|p| probe_under(&root, p, MAX_SCRIPT));
        validate_write_file(&loaded)?;
        let stamp = dir_stamp(&root).map_err(write_error)?;
        let spec = WriteSpec {
            content,
            sha256: config::sha256_hex(&bytes),
            source,
            stack_hash,
            dir_stamp: stamp,
        };
        self.setup_open(caller, args, &root, &loaded, Some(spec), false)
    }

    pub(crate) fn setup_for(
        &self,
        caller: &Caller,
        args: &Value,
        root: &Path,
        loaded: &config::Loaded,
    ) -> Result<Value, ApiError> {
        self.setup_open(caller, args, root, loaded, None, false)
    }

    fn setup_open(
        &self,
        caller: &Caller,
        args: &Value,
        root: &Path,
        loaded: &config::Loaded,
        write: Option<WriteSpec>,
        worktree_missing: bool,
    ) -> Result<Value, ApiError> {
        if super::setup_parts::wants_parts(args) {
            return self.setup_parts_request(caller, args, root, loaded, write, worktree_missing);
        }
        let retries = retries_of(args)?;
        let warm = warm_of(args)?;
        let project = root.display().to_string();
        let mut missing = self.missing(root, loaded, retries, warm)?;
        if write.is_some() {
            missing.sets = loaded
                .sets
                .iter()
                .filter_map(|entry| entry.as_ref().ok())
                .filter(|(set, _)| set.name != NIGHTLY)
                .map(|(set, hash)| (set.name.clone(), hash.clone()))
                .collect();
        }
        if write.is_none() && missing.is_empty() {
            if worktree_missing {
                return Err(bad(WORKTREE_NO_FILE).with_reason("worktree_missing_file"));
            }
            return Err(bad(SET_UP).with_reason("already_set_up"));
        }
        let SetupFacts {
            facts,
            shown_sets,
            sets,
        } = setup_facts(root, &project, loaded, &missing, write.as_ref())?;
        let run = write.is_some();
        let mut inner =
            json!({"path": project, "sets": sets, "gate": missing.gate, "hook": missing.hook});
        let mut request = json!({"op": ops::CHECKS_SETUP_REQUEST, "project": project, "sets": sets, "gate": missing.gate, "hook": missing.hook});
        let mut change = json!({
            "action": "setup",
            "project": project,
            "sets": shown_sets,
            "gate": missing.gate,
            "hook": missing.hook,
        });
        if let Some(spec) = write {
            let meta = json!({
                "path": CONFIG_PATH,
                "sha256": spec.sha256,
                "source": spec.source,
                "stackHash": spec.stack_hash,
                "dirStamp": spec.dir_stamp,
            });
            inner["file"] = json!({
                "content": spec.content,
                "sha256": spec.sha256,
                "source": spec.source,
                "stackHash": spec.stack_hash,
                "dirStamp": spec.dir_stamp,
            });
            inner["run"] = json!(run);
            request["writeFile"] = json!({"path": CONFIG_PATH, "sha256": spec.sha256});
            change["writeFile"] = meta;
            change["run"] = json!(run);
        }
        change["apply"] = json!({"op": ops::CHECKS_SETUP_APPLY, "args": inner});
        self.open_card(
            caller,
            args,
            ops::CHECKS_SETUP_REQUEST,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#setup"),
                request,
                change,
                facts: Value::Array(facts),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn off_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let given_root = required_path(args, ops::CHECKS_GATE_REQUEST_OFF)?;
        let temp_roots = self.checks.offers.temp_roots();
        let home = self.checks.sets.home.as_deref();
        let root = resolve_project(&given_root, home, &temp_roots).unwrap_or(given_root);
        let project = root.display().to_string();
        let gate_on = self.checks.gate_settings_of(&project)?.on;
        let has_pending = self.checks.pending_setup(&root).is_some();
        if !gate_on && !has_pending {
            return Err(bad(OFF_ALREADY).with_reason("already_off"));
        }
        let inner = json!({"path": project, "on": false});
        let request = json!({"op": ops::CHECKS_GATE_REQUEST_OFF, "project": project});
        self.open_card(
            caller,
            args,
            ops::CHECKS_GATE_REQUEST_OFF,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#gate-off"),
                request,
                change: json!({
                    "action": "gate_off",
                    "project": project,
                    "apply": {"op": ops::CHECKS_GATE_SET, "args": inner},
                }),
                facts: json!([fact("consent-checks-gate-off", json!({"project": project}))]),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn open_card(
        &self,
        caller: &Caller,
        args: &Value,
        op: &str,
        mut opening: Opening,
    ) -> Result<Value, ApiError> {
        let (reason, expires_in_ms, key) = options(args);
        opening.reason = reason;
        opening.expires_in_ms = expires_in_ms;
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, CHECKS_APPROVE, key)? {
                    Some(first) if first.request == opening.request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        opening.key = key;
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": op,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    pub(super) fn setup_fits(&self, row: &Consent) -> Result<(), String> {
        let project = row.change["project"].as_str().unwrap_or_default();
        let root = PathBuf::from(project);
        if let Some(meta) = row.change.get("writeFile").filter(|v| v.is_object()) {
            let content = row
                .change
                .pointer("/apply/args/file/content")
                .and_then(Value::as_str)
                .ok_or_else(|| "the drafted check file is missing from the card".to_string())?;
            let sha256 = meta["sha256"].as_str().unwrap_or_default();
            let source = meta["source"].as_str().unwrap_or_default();
            let want_stack = meta["stackHash"].as_str();
            let want_dir = meta["dirStamp"].as_str();
            let sets = row.change["sets"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            return verify_write_target(&root, content, sha256, source, want_stack, want_dir, sets)
                .map_err(|(msg, _)| msg);
        }
        let (loaded, _) = self.checks.nightly.configuration(&root);
        for shown in row.change["sets"].as_array().into_iter().flatten() {
            let name = shown["set"].as_str().unwrap_or_default();
            match find(&loaded, name) {
                Ok((_, hash)) if shown["hash"] == hash => {}
                Ok(_) => return Err(format!("the {name} set changed since the card was shown")),
                Err(e) => return Err(e.message),
            }
        }
        Ok(())
    }

    fn failing_sets(&self, root: &Path) -> BTreeMap<String, String> {
        let project = root.display().to_string();
        let (loaded, _) = self.checks.nightly.configuration(root);
        let mut failed = false;
        let sets = loaded.sets.iter().filter_map(|entry| entry.as_ref().ok());
        let ran = sets.filter(|(set, _)| set.name != NIGHTLY);
        let ran = ran.filter_map(|(set, hash)| {
            let last = self.checks.sets.last_run(&project, &set.name);
            failed |= last.filter(|last| last.hash == *hash)?.verdict != "pass";
            Some((set.name.clone(), hash.clone()))
        });
        let mut ran: BTreeMap<_, _> = ran.collect();
        ran.retain(|_, _| failed);
        ran
    }

    pub(super) fn setup_apply(
        &self,
        caller: &Caller,
        args: &Value,
        setup: &str,
    ) -> Result<Value, ApiError> {
        let root = required_path(args, ops::CHECKS_SETUP_APPLY)?;
        let project = root.display().to_string();
        let noted = self.checks.noted(setup);
        let mut steps = Vec::new();
        let mut done = true;
        let sets_arg = args["sets"].as_array().cloned().unwrap_or_default();

        if let Some(file) = args.get("file").filter(|f| f.is_object()) {
            let lock = project_lock(&root);
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            let content = file["content"].as_str().unwrap_or_default();
            let sha256 = file["sha256"].as_str().unwrap_or_default();
            let source = file["source"].as_str().unwrap_or_default();
            let want_stack = file["stackHash"].as_str();
            let want_dir = file["dirStamp"].as_str();
            let ours = Written {
                sha256: sha256.to_string(),
                new_folder: want_dir.is_none(),
            };
            noted.note(|r| r.file = Some(ours));
            let write_result = verify_write_target(
                &root, content, sha256, source, want_stack, want_dir, &sets_arg,
            )
            .map_err(|(msg, reason)| bad(&msg).with_reason(reason))
            .and_then(|()| {
                write_under::write_under_new(
                    &root,
                    &[".notchling"],
                    "checks.json",
                    content.as_bytes(),
                )
                .map_err(write_error)
            })
            .map(|()| json!({"path": CONFIG_PATH, "sha256": sha256}));
            let (row, ok) = step(
                "write",
                json!({"path": CONFIG_PATH, "sha256": sha256}),
                write_result,
            );
            steps.push(row);
            done = ok;
            if !ok {
                noted.note(|r| r.file = None);
            }
        }

        if done {
            for shown in &sets_arg {
                let body = json!({"path": project, "set": shown["set"], "hash": shown["hash"]});
                let (row, ok) = step(
                    "approve",
                    json!({"set": shown["set"], "hash": shown["hash"]}),
                    self.checks.approve_noted(caller, &body, &noted),
                );
                steps.push(row);
                if !ok {
                    done = false;
                    break;
                }
            }
        }

        let mut failed_step: Option<String> = None;
        let mut first_lines: Vec<String> = Vec::new();
        let mut run_failed = false;
        if done && args.get("run").and_then(Value::as_bool) == Some(true) {
            let mut results = Vec::new();
            let mut verdict_all = "pass".to_string();
            for shown in &sets_arg {
                let name = shown["set"].as_str().unwrap_or_default();
                let res = match self.checks.gate.setup_runner.get() {
                    Some(runner) => runner(&project, name),
                    None => self.checks.run_op(&json!({"path": project, "set": name})),
                };
                match res {
                    Ok(reply) => {
                        let (verdict, step_id, lines) = run_verdict(&reply);
                        if verdict != "pass" && !run_failed {
                            run_failed = true;
                            verdict_all = verdict.clone();
                            failed_step = step_id.clone();
                            first_lines = lines.clone();
                        }
                        results.push(json!({
                            "set": name,
                            "verdict": verdict,
                            "failedStep": step_id,
                            "firstLines": lines,
                        }));
                    }
                    Err(e) => {
                        let (row, _) = step("run", json!({"set": name}), Err(e));
                        steps.push(row);
                        done = false;
                        break;
                    }
                }
            }
            if done {
                steps.push(json!({
                    "step": "run",
                    "ok": true,
                    "verdict": verdict_all,
                    "failedStep": failed_step,
                    "firstLines": first_lines,
                    "results": results,
                }));
            }
        }

        let hook = args.get("hook").and_then(Value::as_bool) == Some(true);
        let turns_on = done && args.get("gate").is_some_and(Value::is_object);
        let failing = turns_on.then(|| self.failing_sets(&root));
        let failing = failing.unwrap_or_default();
        if done && (run_failed || !failing.is_empty()) {
            let mut want_sets: BTreeMap<String, String> = sets_arg
                .iter()
                .filter_map(|s| {
                    Some((
                        s["set"].as_str()?.to_string(),
                        s["hash"].as_str()?.to_string(),
                    ))
                })
                .collect();
            want_sets.extend(failing);
            let gate_value = args
                .get("gate")
                .cloned()
                .unwrap_or_else(|| json!({"on": true}));
            let waiting_for: Vec<String> = want_sets.keys().cloned().collect();
            let waits = self.checks.with_hook_shown(&root, hook, || {
                noted.note(|r| r.pending = Some(want_sets.clone()));
                let pending = PendingGate {
                    sets: want_sets,
                    gate: gate_value,
                    hook,
                    no_hook: false,
                };
                if let Some(store) = &self.checks.gate.pending {
                    let _ = store.put(&project, pending);
                }
                Ok(())
            });
            if let Err(e) = waits {
                steps.push(step("gate", json!({}), Err(e)).0);
                done = false;
            } else {
                steps.push(json!({
                    "step": "gate",
                    "ok": true,
                    "pending": true,
                    "waitingFor": waiting_for,
                }));
                return Ok(json!({
                    "project": project,
                    "done": true,
                    "gateOn": false,
                    "pendingGate": true,
                    "failedStep": failed_step,
                    "firstLines": first_lines,
                    "steps": steps,
                }));
            }
        }

        let mut gate_before = None;
        if let Some(gate) = args.get("gate").filter(|g| done && g.is_object()) {
            let was = self.checks.gate_settings_of(&project).ok();
            let mut body = gate.clone();
            body["path"] = json!(project);
            if let Some(before) = was.clone() {
                if let Ok(after) = edited(before.clone(), &body) {
                    noted.gate(before, after);
                }
            }
            let set = || self.checks.gate_set_held(&body);
            let result = self.checks.with_hook_shown(&root, hook, set);
            let (row, ok) = step("gate", json!({}), result);
            if !ok {
                noted.note(|r| r.gate = None);
            }
            if ok
                && was.as_ref().is_some_and(|g| !g.on)
                && self.checks.gate_settings_of(&project).is_ok_and(|g| g.on)
            {
                gate_before = was.zip(self.checks.gate_settings_of(&project).ok());
            }
            steps.push(row);
            done = ok;
        }
        if done && hook {
            let result = match self.checks.gate.install_hook.get() {
                Some(install) => self.checks.hook_noted(install, &noted),
                None => Err(ApiError::internal("no installer for the Stop hook")),
            };
            let (row, ok) = step("hook", json!({}), result);
            steps.push(row);
            done = ok;
        }
        if let (false, Some((before, after)), Some(settings)) =
            (done, gate_before, self.checks.gate.settings.as_ref())
        {
            let _ = settings.restore_if(&project, &after, before);
        }
        let gate_on = self.checks.gate_settings_of(&project).is_ok_and(|g| g.on);
        Ok(json!({
            "project": project,
            "done": done,
            "gateOn": gate_on,
            "pendingGate": false,
            "steps": steps,
        }))
    }
}
