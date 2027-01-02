use super::features::shows;
use super::setup::resolve_project;
use super::setup_noted::Busy;
use super::{bad, ChecksAsks};
use crate::checks_sets::required_path;
use crate::consent_ops::{retry_of, Opening};
use crate::setup_cards::{fact, forbidden, session_of};
use notchling_engine::consent::{Consent, State as ConsentState, CHECKS_APPROVE, CHECKS_SETUP};
use notchling_engine::inbox::CHECKS_SETUP_ID_PREFIX;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, Tier};
use notchling_locale as t;
use notchling_work::checks::card;
use notchling_work::checks::turn_end::TurnTool;
use notchling_work::checks::undo::{self, JobNow, Now, Part, Plan, Reason, Record, Stay};
use serde_json::{json, Value};
use std::path::Path;

pub(crate) struct Chosen {
    pub(crate) record: Record,
    pub(crate) plan: Plan,
    pub(crate) now: Now,
}

enum Choice {
    Found(Box<Chosen>),
    TooOld,
    Nothing,
}

fn gate_value(field: &str, tool: Option<TurnTool>) -> String {
    match field {
        "maxRetries" => t::settings::checks_undo_gate_retries().to_string(),
        "onTimeout" => t::settings::checks_undo_gate_timeout().to_string(),
        "warmStart" => t::settings::checks_undo_gate_warm().to_string(),
        "feedback" => {
            t::settings::checks_undo_gate_feedback(super::gate_asks::tool_name(tool)).to_string()
        }
        _ => t::settings::checks_undo_gate_on().to_string(),
    }
}

pub(crate) fn back_line(part: &Part) -> String {
    match part {
        Part::Job { job, state } => match state {
            JobNow::Waiting => t::settings::checks_undo_back_waiting(job),
            JobNow::Running => t::settings::checks_undo_back_running(job),
        },
        Part::Branch { branch, folder, .. } => t::settings::checks_undo_back_branch(branch, folder),
        Part::Gate {
            field,
            tool,
            from,
            to,
        } => t::settings::checks_undo_back_gate(&gate_value(field, *tool), from, to),
        Part::Hook => t::settings::checks_undo_back_hook().to_string(),
        Part::Approval { set, .. } => t::settings::checks_undo_back_approval(set),
        Part::Aside { path, .. } => t::settings::checks_undo_back_aside(path),
        Part::File { path, .. } => t::settings::checks_undo_back_file(path),
    }
}

fn stay_line(stay: &Stay) -> String {
    let what = match &stay.what {
        Part::Job { job, .. } => job.clone(),
        Part::Branch { branch, folder, .. } => t::settings::checks_undo_what_branch(branch, folder),
        Part::Gate { field, tool, .. } => gate_value(field, *tool),
        Part::Hook => t::settings::checks_undo_what_hook().to_string(),
        Part::Approval { set, .. } => t::settings::checks_undo_what_approval(set),
        Part::Aside { path, .. } => t::settings::checks_undo_what_aside(path),
        Part::File { path, .. } => path.to_string(),
    };
    let pull = stay.pull.map(|n| n.to_string()).unwrap_or_default();
    let why = match stay.reason {
        Reason::Changed => t::settings::checks_undo_why_changed().to_string(),
        Reason::TrackedByGit => t::settings::checks_undo_why_tracked().to_string(),
        Reason::HasPullRequest => t::settings::checks_undo_why_pull(&pull),
        Reason::HasWork => t::settings::checks_undo_why_work().to_string(),
        Reason::Needed => t::settings::checks_undo_why_needed().to_string(),
        Reason::Unread => t::settings::checks_undo_why_unread().to_string(),
        Reason::FileThere => t::settings::checks_undo_why_there().to_string(),
    };
    t::settings::checks_undo_stays(&what, &why)
}

fn goes_line(part: &Part) -> String {
    t::settings::checks_undo_goes_back(&back_line(part))
}

fn went_line(part: &Part) -> String {
    t::settings::checks_undo_went_back(&back_line(part))
}

fn rows_of(back: &[Part], stays: &[Stay], line: fn(&Part) -> String) -> (Value, Value) {
    let with = |mut row: Value, text: String| {
        row["text"] = json!(text);
        row
    };
    let back: Vec<Value> = back.iter().map(|p| with(json!(p), line(p))).collect();
    let stays: Vec<Value> = stays.iter().map(|s| with(json!(s), stay_line(s))).collect();
    (json!(back), json!(stays))
}

fn made_by_setup(row: &Consent) -> bool {
    let action = row.change["action"].as_str();
    let whole = row.kind == CHECKS_SETUP && action == Some("setup_parts");
    let plain = row.kind == CHECKS_APPROVE && action == Some("setup");
    (whole || plain) && row.used_op_id.is_some() && row.state != ConsentState::Withdrawn
}

fn refusal(choice: &Choice) -> (&'static str, &'static str) {
    match choice {
        Choice::TooOld => (t::settings::checks_undo_too_old(), "too_old"),
        _ => (t::settings::checks_undo_nothing(), "nothing"),
    }
}

impl ChecksAsks {
    fn undo_project(&self, args: &Value, op: &str) -> Result<String, ApiError> {
        let given = required_path(args, op)?;
        let temp_roots = self.checks.offers.temp_roots();
        let home = self.checks.sets.home.as_deref();
        let root = resolve_project(&given, home, &temp_roots).unwrap_or(given);
        Ok(root.display().to_string())
    }

    fn undo_choice(&self, project: &str) -> Result<Choice, ApiError> {
        let records = self.checks.upgrades.undo.records.as_ref();
        let records =
            records.ok_or_else(|| ApiError::internal(t::settings::checks_upgrades_no_data()))?;
        let all = records.all().map_err(ApiError::internal)?;
        let ours = |r: &&Record| r.project == project;
        for record in all.iter().rev().filter(ours) {
            if record.undone_ms.is_some() {
                continue;
            }
            let now = self.checks.undo_now(record)?;
            let plan = undo::plan(record, &now);
            if !plan.back.is_empty() {
                return Ok(Choice::Found(Box::new(Chosen {
                    record: record.clone(),
                    plan,
                    now,
                })));
            }
        }
        let known = |id: &str| all.iter().any(|r| r.setup == id);
        let unknown = |row: &Consent| {
            made_by_setup(row) && row.change["project"] == json!(project) && !known(&row.id)
        };
        let cards = self.consent.store().all().map_err(ApiError::internal)?;
        let gate = || -> Result<bool, ApiError> {
            let waits = self.checks.pending_sets(project).is_some();
            Ok(waits || self.checks.gate_settings_of(project)?.on)
        };
        let bare = !all.iter().any(|r| ours(&r));
        Ok(match cards.iter().any(unknown) || (bare && gate()?) {
            true => Choice::TooOld,
            false => Choice::Nothing,
        })
    }

    pub(super) fn undo_plan(&self, args: &Value) -> Result<Value, ApiError> {
        let project = self.undo_project(args, ops::CHECKS_SETUP_UNDO_PLAN)?;
        let refused = |(message, reason): (&str, &str)| {
            json!({"project": project, "canUndo": false, "reason": reason,
                "message": message, "goesBack": [], "stays": []})
        };
        if self.checks.upgrades.undo.busy(&project).is_some() {
            return Ok(refused((t::settings::checks_undo_busy(), "busy")));
        }
        let chosen = match self.undo_choice(&project)? {
            Choice::Found(chosen) => chosen,
            none => return Ok(refused(refusal(&none))),
        };
        let (back, stays) = rows_of(&chosen.plan.back, &chosen.plan.stays, goes_line);
        Ok(json!({
            "project": project,
            "canUndo": true,
            "setup": chosen.record.setup,
            "atMs": chosen.record.at_ms,
            "plan": chosen.plan.hash(&chosen.record.setup),
            "goesBack": back,
            "stays": stays,
        }))
    }

    pub(super) fn undo_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        session_of(&self.consent.who(caller))?;
        let project = self.undo_project(args, ops::CHECKS_SETUP_UNDO_REQUEST)?;
        if self.checks.upgrades.undo.busy(&project).is_some() {
            return Err(forbidden(t::settings::checks_undo_busy(), "busy"));
        }
        let chosen = match self.undo_choice(&project)? {
            Choice::Found(chosen) => chosen,
            none => {
                let (message, reason) = refusal(&none);
                return Err(bad(message).with_reason(reason));
            }
        };
        let setup = &chosen.record.setup;
        let plan = chosen.plan.hash(setup);
        let back = chosen.plan.back.iter().map(goes_line);
        let lines: Vec<String> = back
            .chain(chosen.plan.stays.iter().map(stay_line))
            .collect();
        let whole = lines.iter().all(|line| shows(line, card::LIST));
        if !whole || !shows(&project, card::PROJECT) {
            return Err(bad(t::settings::checks_undo_unshown()).with_reason("unshown"));
        }
        let mut facts = vec![fact("consent-checks-undo", json!({"project": project}))];
        let line = |line: &String| fact("consent-checks-undo-line", json!({"line": line}));
        facts.extend(lines.iter().map(line));
        let (back, stays) = rows_of(&chosen.plan.back, &chosen.plan.stays, goes_line);
        let op = ops::CHECKS_SETUP_UNDO_REQUEST;
        self.open_card(
            caller,
            args,
            op,
            Opening {
                parts: None,
                kind: CHECKS_APPROVE,
                target: format!("{project}#setup-undo"),
                request: json!({"op": op, "project": project, "setup": setup, "plan": plan}),
                change: json!({
                    "action": "setup_undo",
                    "project": project,
                    "setup": setup,
                    "goesBack": back,
                    "stays": stays,
                    "apply": {
                        "op": ops::CHECKS_SETUP_UNDO_APPLY,
                        "args": {"path": project, "setup": setup, "plan": plan},
                    },
                }),
                facts: json!(facts),
                reason: None,
                expires_in_ms: None,
                key: None,
                retry_of: retry_of(args),
            },
        )
    }

    pub(super) fn undo_apply(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier != Tier::App {
            return Err(forbidden(super::NEEDS_CONSENT, "needs_consent"));
        }
        let project = self.undo_project(args, ops::CHECKS_SETUP_UNDO_APPLY)?;
        let _held = self.checks.hold_setup(&project, Busy::Undo)?;
        self.undo_held(args)
    }

    pub(super) fn undo_held(&self, args: &Value) -> Result<Value, ApiError> {
        let project = self.undo_project(args, ops::CHECKS_SETUP_UNDO_APPLY)?;
        let Choice::Found(chosen) = self.undo_choice(&project)? else {
            return Err(forbidden(t::settings::checks_undo_changed(), "changed"));
        };
        let setup = chosen.record.setup.as_str();
        if args["setup"] != json!(setup) || args["plan"] != json!(chosen.plan.hash(setup)) {
            return Err(forbidden(t::settings::checks_undo_changed(), "changed"));
        }
        let taken = self.checks.take_back(&chosen);
        let (went, stays) = rows_of(&taken.went, &taken.stays, went_line);
        if !taken.failed.is_empty() {
            let words = |(part, why): &(Part, String)| {
                t::settings::checks_undo_failed_part(&back_line(part), why)
            };
            let parts: Vec<String> = taken.failed.iter().map(words).collect();
            let failed: Vec<Value> = taken
                .failed
                .iter()
                .zip(&parts)
                .map(|((part, why), text)| {
                    let mut row = json!(part);
                    row["error"] = json!(why);
                    row["text"] = json!(text);
                    row
                })
                .collect();
            let message = t::settings::checks_undo_failed(&parts.join("; "));
            return Err(ApiError::new(ErrorCode::Failed, message)
                .with_reason("undo_failed")
                .with_field("wentBack", went)
                .with_field("stays", stays)
                .with_field("failed", json!(failed)));
        }
        let now = (self.checks.clock)();
        self.checks.noted(setup).note(|r| r.undone_ms = Some(now));
        if let Some(inbox) = self.checks.gate.inbox.get() {
            inbox.withdraw(&format!("{CHECKS_SETUP_ID_PREFIX}{setup}"));
        }
        if let Some((root, hash, _)) = self.offer_target(Path::new(&project)) {
            self.mark_offer_handled(&root, &hash, "");
        }
        Ok(json!({
            "project": project,
            "setup": setup,
            "done": true,
            "wentBack": went,
            "stays": stays,
        }))
    }
}
