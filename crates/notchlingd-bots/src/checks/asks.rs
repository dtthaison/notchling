use self::setup_noted::Busy;
use crate::checks_ops::ChecksOps;
use crate::checks_projects::project_root;
use crate::checks_sets::{files_of, find, required_folder, set_name, state_of};
use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Failure, Handler, Opening};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, forbidden, session_of, shown};
use notchling_engine::consent::{Consent, CHECKS_APPROVE, CHECKS_SETUP};
use notchling_events::kinds::choices::AgentTool;
use notchling_local_api::{
    bind_identity, ops, AgentIdentity, ApiError, Caller, ClientKind, ErrorCode, OpSpec, Tier,
};
use notchling_work::checks::{card, config};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Weak};

pub const USAGE: &str = "checks.approval.request takes {\"path\": an absolute project folder, \"set\": the set name, \"reason\"?}";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const ALREADY: &str = "That set is approved on this Mac already, so there is nothing to ask.";
const TOO_LONG: &str =
    "The set is too long to show in full on a card, and a card never hides a step or a file.";
const NEEDS_CONSENT: &str = "That needs a request the user has allowed.";
const SETUP_UNDO: &str = "setup_undo";

pub struct ChecksAsks {
    me: Weak<ChecksAsks>,
    consent: Arc<ConsentOps>,
    pub(crate) checks: Arc<ChecksOps>,
}

#[path = "setup.rs"]
pub mod setup;

pub use notchling_work::checks::pending_gate as setup_pending;

#[path = "setup_parts.rs"]
pub(crate) mod setup_parts;

#[path = "setup_queue.rs"]
pub(crate) mod setup_queue;

#[path = "setup_end.rs"]
pub(crate) mod setup_end;

#[path = "setup_noted.rs"]
pub(crate) mod setup_noted;

#[path = "setup_undo.rs"]
pub(crate) mod setup_undo;

#[path = "setup_back.rs"]
pub(crate) mod setup_back;

#[cfg(all(test, unix))]
#[path = "setup_undo_tests.rs"]
mod setup_undo_tests;

#[cfg(all(test, unix))]
#[path = "setup_undo_meanwhile_tests.rs"]
mod setup_undo_meanwhile_tests;

#[cfg(all(test, unix))]
#[path = "setup_undo_hook_tests.rs"]
mod setup_undo_hook_tests;

#[cfg(all(test, unix))]
#[path = "setup_gate_hook_tests.rs"]
mod setup_gate_hook_tests;

#[cfg(all(test, unix))]
#[path = "setup_parts_tests.rs"]
mod setup_parts_tests;

#[cfg(all(test, unix))]
#[path = "setup_parts_review_tests.rs"]
mod setup_parts_review_tests;

#[cfg(all(test, unix))]
#[path = "setup_queue_tests.rs"]
mod setup_queue_tests;

#[cfg(all(test, unix))]
#[path = "setup_lanes_tests.rs"]
mod setup_lanes_tests;

#[cfg(all(test, unix))]
#[path = "setup_end_tests.rs"]
mod setup_end_tests;

#[cfg(all(test, unix))]
#[path = "setup_unread_tests.rs"]
mod setup_unread_tests;

#[cfg(all(test, unix))]
#[path = "setup_retry_tests.rs"]
mod setup_retry_tests;

#[cfg(all(test, unix))]
#[path = "setup_room_tests.rs"]
mod setup_room_tests;

#[cfg(all(test, unix))]
#[path = "setup_seat_tests.rs"]
mod setup_seat_tests;

#[cfg(all(test, unix))]
#[path = "setup_claude_tests.rs"]
mod setup_claude_tests;

#[cfg(all(test, unix))]
#[path = "setup_commit_tests.rs"]
mod setup_commit_tests;

#[cfg(all(test, unix))]
#[path = "setup_branch_tests.rs"]
mod setup_branch_tests;

#[cfg(all(test, unix))]
#[path = "setup_beside_tests.rs"]
mod setup_beside_tests;

#[cfg(all(test, unix))]
#[path = "setup_by_hand_tests.rs"]
mod setup_by_hand_tests;

#[cfg(all(test, unix))]
#[path = "setup_pull_tests.rs"]
mod setup_pull_tests;

#[cfg(all(test, unix))]
#[path = "setup_limit_tests.rs"]
mod setup_limit_tests;

#[cfg(all(test, unix))]
#[path = "setup_lessons_tests.rs"]
mod setup_lessons_tests;

#[cfg(all(test, unix))]
#[path = "setup_lessons_rev_tests.rs"]
mod setup_lessons_rev_tests;

#[cfg(all(test, unix))]
#[path = "lessons_asks_tests.rs"]
mod lessons_asks_tests;

#[cfg(all(test, unix))]
#[path = "lessons_off_tests.rs"]
mod lessons_off_tests;

#[cfg(all(test, unix))]
#[path = "setup_lesson_first_tests.rs"]
mod setup_lesson_first_tests;

#[cfg(all(test, unix))]
#[path = "setup_untrusted_tests.rs"]
mod setup_untrusted_tests;

#[path = "offers.rs"]
pub(crate) mod offers;

#[path = "gate_asks.rs"]
pub(crate) mod gate_asks;

#[path = "corrections_asks.rs"]
pub(crate) mod corrections_asks;
#[path = "features.rs"]
pub(crate) mod features;
#[path = "lessons_asks.rs"]
pub(crate) mod lessons_asks;

#[path = "../projects_rules.rs"]
pub mod rules;

pub fn cites(op: &str, args: &Value) -> bool {
    match op {
        ops::CHECKS_SETUP_APPLY | ops::CHECKS_FEATURES_SET => true,
        ops::CHECKS_CONFIG_APPROVE
        | ops::CHECKS_GATE_SET
        | ops::CHECKS_GATE_PAUSE
        | ops::CHECKS_CORRECTIONS_SET
        | ops::CHECKS_LESSONS_SET
        | ops::CHECKS_SETUP_UNDO_APPLY
        | ops::PROJECTS_RULES_SET => args.get("consentId").is_some_and(|id| !id.is_null()),
        _ => false,
    }
}

fn setup_failed(result: &Value) -> ApiError {
    let failed = result["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|s| s["ok"] != json!(true)));
    let step = failed.and_then(|s| s["step"].as_str()).unwrap_or("setup");
    let detail = failed
        .and_then(|s| s["error"].as_str())
        .filter(|s| !s.is_empty());
    let reason = failed
        .and_then(|s| s["reason"].as_str())
        .unwrap_or("step_failed");
    let code = if reason == "switch_off" {
        ErrorCode::Forbidden
    } else {
        ErrorCode::Failed
    };
    let message = match detail {
        Some(why) => format!("{step} failed: {why}"),
        None => format!("{step} failed"),
    };
    ApiError::new(code, message)
        .with_reason(reason)
        .with_field("step", json!(step))
        .with_field("steps", result["steps"].clone())
}

fn bad(text: &str) -> ApiError {
    ApiError::bad_request(text.to_string())
}

fn reason_of(error: &ApiError) -> Option<&str> {
    error.data.as_ref().and_then(|data| data["reason"].as_str())
}

fn refuses(error: &ApiError) -> bool {
    error.code == ErrorCode::BadRequest && reason_of(error).is_some()
}

pub fn step_lines(steps: &[config::Step]) -> String {
    steps
        .iter()
        .map(|s| {
            format!(
                "{}{}: {}",
                s.id,
                s.machines
                    .as_ref()
                    .map(|m| format!(" [{m}]"))
                    .unwrap_or_default(),
                s.run.join(" ")
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn file_lines(files: &Value) -> String {
    files
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| {
                    let path = f["path"].as_str()?;
                    Some(match f["sha256"].as_str() {
                        Some(sha) => format!("{path} {sha}"),
                        None => path.to_string(),
                    })
                })
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

pub fn ci_lines(ci: &std::collections::BTreeMap<String, Vec<String>>) -> String {
    ci.iter()
        .map(|(role, names)| format!("{role}: {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; ")
}

pub fn card_vars(project: &str, set: &config::ResolvedSet, hash: &str) -> Result<Value, ApiError> {
    let vars = json!({
        "ci": ci_lines(&set.ci),
        "project": project,
        "set": set.name,
        "hash": hash,
        "steps": step_lines(&set.steps),
        "files": file_lines(&files_of(set)),
        "network": set.network,
        "loopback": set.loopback,
        "writes": set.writes.join(", "),
        "env": set.env_pass.join(", "),
    });
    let limits = [
        ("project", card::PROJECT),
        ("set", card::SET),
        ("hash", card::HASH),
        ("steps", card::STEPS),
        ("files", card::FILES),
        ("writes", card::LIST),
        ("env", card::LIST),
        ("ci", card::LIST),
    ];
    for (key, max) in limits {
        let text = vars[key].as_str().unwrap_or_default();
        if !card::fits(text, max) {
            return Err(
                bad(TOO_LONG).with_data(json!({"reason": "too_long", "field": key, "max": max}))
            );
        }
    }
    Ok(vars)
}

impl ChecksAsks {
    pub fn new(consent: Arc<ConsentOps>, checks: Arc<ChecksOps>) -> Arc<ChecksAsks> {
        let asks = Arc::new_cyclic(|me| ChecksAsks {
            me: me.clone(),
            consent: consent.clone(),
            checks,
        });
        let _ = asks.checks.upgrades.asks.set(asks.me.clone());
        let _ = asks.checks.upgrades.consent.set(Arc::downgrade(&consent));
        consent.register(CHECKS_APPROVE, Arc::new(Apply(asks.me.clone())));
        consent.register(CHECKS_SETUP, Arc::new(Apply(asks.me.clone())));
        asks
    }

    fn request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        session_of(&who)?;
        let root = required_folder(args, ops::CHECKS_APPROVAL_REQUEST)?;
        self.checks.inherit(&root);
        let (loaded, scope) = self.checks.nightly.configuration(&root);
        self.request_for(caller, args, &root, &loaded, scope.as_ref())
    }

    pub(crate) fn request_for(
        &self,
        caller: &Caller,
        args: &Value,
        root: &std::path::Path,
        loaded: &config::Loaded,
        scope: Option<&crate::checks_nightly::Scope>,
    ) -> Result<Value, ApiError> {
        let name = set_name(args)?;
        let project = project_root(root).display().to_string();
        let (set, hash) = find(loaded, &name)?;
        let approved = self
            .checks
            .sets
            .approvals_ref()
            .and_then(|a| a.get(&project, &name, hash));
        let state = state_of(approved.as_ref(), hash);
        if state == "approved" {
            return Err(bad(ALREADY).with_reason("already_approved"));
        }
        let (reason, expires_in_ms, key) = options(args);
        let inner = json!({"path": root.display().to_string(), "set": name, "hash": hash});
        let request = json!({"op": ops::CHECKS_APPROVAL_REQUEST, "project": project, "set": name, "hash": hash});
        if !dry_run(args) {
            if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
                match self.consent.earlier(caller, CHECKS_APPROVE, key)? {
                    Some(first) if first.request == request => {
                        return Ok(shown(&self.consent, &first))
                    }
                    Some(_) => return Err(bad(KEY_REUSED).with_reason("key_reused")),
                    None => {}
                }
            }
        }
        let files = files_of(set);
        let label = match scope.filter(|_| name == "nightly") {
            Some(s) => notchling_locale::inbox::nightly_scope(&project, &s.org, &s.repo),
            None => project.clone(),
        };
        let vars = card_vars(&label, set, hash)?;
        let mut facts = vec![fact("consent-checks-approve", vars)];
        let (script_lines, unshown) = setup::script_facts(root, set);
        facts.extend(script_lines);
        if unshown {
            facts.push(fact("consent-checks-setup-script-unshown", json!({})));
        }
        let opening = Opening {
            parts: None,
            kind: CHECKS_APPROVE,
            target: format!("{project}#{name}"),
            request,
            change: json!({
                "action": "approve",
                "project": project,
                "set": name,
                "hash": hash,
                "state": state,
                "steps": set.steps,
                "network": set.network,
                "loopback": set.loopback,
                "writes": set.writes,
                "env": set.env_pass,
                "files": files,
                "ci": set.ci,
                "apply": {"op": ops::CHECKS_CONFIG_APPROVE, "args": inner},
            }),
            facts: Value::Array(facts),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": ops::CHECKS_APPROVAL_REQUEST,
                "would": "ask", "change": opening.change, "request": would, "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    pub(crate) fn ask_own(
        &self,
        args: &Value,
        root: &std::path::Path,
        loaded: &config::Loaded,
        scope: Option<&crate::checks_nightly::Scope>,
    ) -> Result<Value, ApiError> {
        let name = set_name(args)?;
        let project = root.display().to_string();
        let target = format!("{project}#{name}");
        let session = format!(
            "notchling-checks:{}",
            &config::sha256_hex(target.as_bytes())[..16]
        );
        let (_, hash) = find(loaded, &name)?;
        let now = self.consent.now();
        if let Some(row) = self
            .consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .find(|r| {
                r.kind == CHECKS_APPROVE
                    && r.target == target
                    && r.session.as_deref() == Some(session.as_str())
                    && r.change["hash"] == hash
                    && r.state.open()
                    && r.expires_ms > now
            })
        {
            return Ok(shown(&self.consent, &row));
        }
        let _own = bind_identity(Some(AgentIdentity {
            tool: AgentTool::Notchling,
            session: Some(session),
            verified: true,
            root: Some(project),
            folder: None,
            organization: None,
            cmd_hash: None,
            out_hash: None,
        }));
        let caller = Caller {
            tier: Tier::App,
            client: ClientKind::App,
            peer: None,
            pid: Some(std::process::id()),
        };
        self.request_for(&caller, args, root, loaded, scope)
    }

    pub(crate) fn still_fits(&self, row: &Consent) -> Result<(), String> {
        if row.kind == CHECKS_SETUP {
            return Ok(());
        }
        match row.change["action"].as_str() {
            Some("setup") => return self.setup_fits(row),
            Some("gate_off") | Some("gate_pause") | Some(SETUP_UNDO) => return Ok(()),
            Some("gate_set") => return self.gate_set_fits(row),
            Some("corrections_set") => return self.corrections_fits(row),
            Some("features_set") => return self.features_fits(row),
            Some("rule_set") => return self.rule_set_fits(row),
            Some("lesson_set") => return self.lesson_fits(row),
            _ => {}
        }
        if row.change["action"].as_str() != Some("approve") {
            return Err("that is not a check set request".to_string());
        }
        let project = row.change["project"].as_str().unwrap_or_default();
        let name = row.change["set"].as_str().unwrap_or_default();
        let shown_hash = row.change["hash"].as_str().unwrap_or_default();
        let from = row.change["apply"]["args"]["path"]
            .as_str()
            .unwrap_or(project);
        let (loaded, _) = self.checks.nightly.configuration(&PathBuf::from(from));
        match find(&loaded, name) {
            Ok((_, hash)) if hash == shown_hash => Ok(()),
            Ok(_) => Err(format!("the {name} set changed since the card was shown")),
            Err(e) => Err(e.message),
        }
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| forbidden(NEEDS_CONSENT, "needs_consent"))?;
        let mut given = args.clone();
        if let Some(map) = given.as_object_mut() {
            map.remove("consentId");
        }
        let stored = self
            .consent
            .get_row(id)
            .map_err(|_| forbidden("That request is gone.", "needs_consent"))?;
        if op == ops::CHECKS_SETUP_APPLY && stored.kind == CHECKS_SETUP {
            return self.setup_parts_apply(caller, &stored, args);
        }
        if stored.kind != CHECKS_APPROVE
            || (op == ops::CHECKS_SETUP_APPLY && stored.change["action"] != "setup")
            || (op == ops::CHECKS_FEATURES_SET && stored.change["action"] != "features_set")
            || stored.change["apply"] != json!({"op": op, "args": given})
        {
            return Err(forbidden(
                "That request is for something else.",
                "needs_consent",
            ));
        }
        let busy = match op {
            ops::CHECKS_SETUP_APPLY => Some(Busy::Setup),
            ops::CHECKS_SETUP_UNDO_APPLY => Some(Busy::Undo),
            _ => None,
        };
        let project = stored.change["project"].as_str().unwrap_or_default();
        let _held = busy
            .map(|busy| self.checks.hold_setup(project, busy))
            .transpose()?;
        let row = self
            .consent
            .take_for_app(caller, id, CHECKS_APPROVE, Some(&stored.target))?;
        let stale = |why: &str| {
            self.consent.withdraw_use(&row);
            Err(forbidden(&format!("It no longer fits: {why}."), "stale"))
        };
        let fits_as_it_runs = op == ops::CHECKS_LESSONS_SET;
        if !fits_as_it_runs {
            if let Err(why) = self.still_fits(&row) {
                return stale(&why);
            }
        }
        let outcome = if op == ops::CHECKS_SETUP_APPLY {
            self.checks.begin_noted(&row.id, project);
            self.setup_apply(caller, &given, &row.id)
        } else if op == ops::CHECKS_SETUP_UNDO_APPLY {
            self.undo_held(&given)
        } else if op == ops::CHECKS_FEATURES_SET {
            self.features_set(&given)
        } else {
            run(&given)
        };
        match outcome {
            Ok(result) => {
                if row.change["action"] == "setup" && result["done"] != json!(true) {
                    let e = setup_failed(&result);
                    self.consent
                        .finish_use_failing(&row, Err(Failure::of_api(&e)));
                    return Err(e);
                }
                let note = match row.change["action"].as_str() {
                    Some("setup") => json!({
                        "action": "setup",
                        "project": row.change["project"],
                        "done": result["done"],
                        "gateOn": result.get("gateOn"),
                        "pendingGate": result.get("pendingGate"),
                        "failedStep": result.get("failedStep"),
                        "firstLines": result.get("firstLines"),
                        "steps": result["steps"],
                    }),
                    Some("features_set") => json!({
                        "action": "features_set",
                        "project": row.change["project"],
                        "sha256": result["sha256"],
                        "features": result["features"],
                        "done": true,
                    }),
                    Some(SETUP_UNDO) => json!({
                        "action": SETUP_UNDO,
                        "project": row.change["project"],
                        "setup": row.change["setup"],
                        "wentBack": result["wentBack"],
                        "stays": result["stays"],
                        "done": true,
                    }),
                    Some("gate_off") => json!({
                        "action": "gate_off",
                        "project": row.change["project"],
                        "done": true,
                    }),
                    Some("gate_set") => json!({
                        "action": "gate_set",
                        "project": row.change["project"],
                        "changes": row.change["changes"],
                        "done": true,
                    }),
                    Some("gate_pause") => json!({
                        "action": "gate_pause",
                        "project": row.change["project"],
                        "session": row.change["session"],
                        "done": true,
                    }),
                    Some("corrections_set") => json!({
                        "action": "corrections_set",
                        "project": row.change["project"],
                        "on": row.change["on"],
                        "done": true,
                    }),
                    Some("lesson_set") => json!({
                        "action": "lesson_set",
                        "project": row.change["project"],
                        "lesson": row.change["lesson"],
                        "on": row.change["on"],
                        "done": true,
                    }),
                    Some("rule_set") => json!({
                        "action": "rule_set",
                        "project": row.change["project"],
                        "rule": row.change["rule"],
                        "changes": row.change["changes"],
                        "done": true,
                    }),
                    _ => json!({
                        "action": "approve",
                        "set": row.change["set"],
                        "hash": row.change["hash"],
                        "done": true,
                    }),
                };
                self.consent.finish_use(&row, Ok(note));
                Ok(result)
            }
            Err(e) if fits_as_it_runs && refuses(&e) => stale(e.message.trim_end_matches('.')),
            Err(e) if reason_of(&e) == Some("changed") => {
                self.consent.withdraw_use(&row);
                Err(e)
            }
            Err(e) => {
                self.consent
                    .finish_use_failing(&row, Err(Failure::of_api(&e)));
                Err(e)
            }
        }
    }
}

struct Apply(Weak<ChecksAsks>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        match self.0.upgrade() {
            Some(asks) => asks.still_fits(row),
            None => Err("stopping".to_string()),
        }
    }

    fn ended(
        &self,
        row: &Consent,
        then: notchling_events::kinds::choices::ConsentThen,
        _device: Option<&str>,
    ) {
        if then == notchling_events::kinds::choices::ConsentThen::Denied
            && (row.change["action"] == "setup" || row.kind == CHECKS_SETUP)
        {
            if let Some(asks) = self.0.upgrade() {
                if let Some(project) = row.change["project"].as_str().filter(|p| !p.is_empty()) {
                    asks.checks
                        .clear_pending_setup(std::path::Path::new(project));
                }
            }
        }
    }
}

impl OpGroup for ChecksAsks {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::CHECKS_APPROVAL_REQUEST
            | ops::CHECKS_SETUP_REQUEST
            | ops::CHECKS_SETUP_UNDO_REQUEST
            | ops::CHECKS_GATE_REQUEST_OFF
            | ops::CHECKS_GATE_REQUEST_SET
            | ops::CHECKS_GATE_REQUEST_PAUSE
            | ops::CHECKS_CORRECTIONS_REQUEST_SET
            | ops::CHECKS_FEATURES_REQUEST_SET
            | ops::CHECKS_LESSONS_REQUEST_SET
            | ops::PROJECTS_RULES_REQUEST_SET => Some(OpSpec::AGENT_ACTS),
            ops::CHECKS_SETUP_APPLY
            | ops::CHECKS_SETUP_UNDO_APPLY
            | ops::CHECKS_CORRECTIONS_SET
            | ops::CHECKS_FEATURES_SET
            | ops::PROJECTS_RULES_SET => Some(OpSpec::APP),
            ops::CHECKS_OFFERS_LIST
            | ops::CHECKS_SETUP_UNDO_PLAN
            | ops::CHECKS_CORRECTIONS
            | ops::CHECKS_FEATURES
            | ops::CHECKS_FEATURES_DRAFT
            | ops::PROJECTS_RULES => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::CHECKS_CORRECTIONS => self.corrections_read(caller, args),
            ops::CHECKS_CORRECTIONS_REQUEST_SET => self.corrections_request(caller, args),
            ops::CHECKS_CORRECTIONS_SET => self.checks.corrections_set(args),
            ops::CHECKS_APPROVAL_REQUEST => self.request(caller, args),
            ops::CHECKS_SETUP_REQUEST => self.setup_request(caller, args),
            ops::CHECKS_GATE_REQUEST_OFF => self.off_request(caller, args),
            ops::CHECKS_GATE_REQUEST_SET => self.set_request(caller, args),
            ops::CHECKS_GATE_REQUEST_PAUSE => self.pause_request(caller, args),
            ops::CHECKS_OFFERS_LIST => self.offers_list(args),
            ops::CHECKS_FEATURES => self.features_get(args),
            ops::CHECKS_FEATURES_DRAFT => self.features_draft(args),
            ops::CHECKS_FEATURES_REQUEST_SET => self.features_request(caller, args),
            ops::CHECKS_LESSONS_REQUEST_SET => self.lessons_request(caller, args),
            ops::PROJECTS_RULES => self.checks.rules_read(args),
            ops::PROJECTS_RULES_REQUEST_SET => self.rules_request(caller, args),
            ops::PROJECTS_RULES_SET => self.checks.rules_set(args),
            ops::CHECKS_SETUP_APPLY => self.apply(caller, op, args, &|_| {
                Err(forbidden(NEEDS_CONSENT, "needs_consent"))
            }),
            ops::CHECKS_SETUP_UNDO_PLAN => self.undo_plan(args),
            ops::CHECKS_SETUP_UNDO_REQUEST => self.undo_request(caller, args),
            ops::CHECKS_SETUP_UNDO_APPLY if cites(op, args) => {
                self.apply(caller, op, args, &|given| self.undo_held(given))
            }
            ops::CHECKS_SETUP_UNDO_APPLY => self.undo_apply(caller, args),
            ops::CHECKS_FEATURES_SET => {
                self.apply(caller, op, args, &|given| self.features_set(given))
            }
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

impl Cited for ChecksAsks {
    fn claims(&self, op: &str, args: &Value) -> bool {
        cites(op, args)
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        ChecksAsks::apply(self, caller, op, args, run)
    }
}

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "asks_tests.rs"]
pub mod checks_asks_tests;

#[cfg(all(test, unix))]
#[path = "setup_nothing_tests.rs"]
mod setup_nothing_tests;

#[cfg(all(test, unix))]
#[path = "setup_r2_tests.rs"]
mod setup_r2_tests;

#[cfg(all(test, unix))]
#[path = "setup_r3_tests.rs"]
mod setup_r3_tests;

#[cfg(all(test, unix))]
#[path = "setup_r4_tests.rs"]
mod setup_r4_tests;
