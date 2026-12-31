use crate::bots_acts::change_asks::{would_apply, would_ask};
use crate::bots_asks::apply_card;
use crate::bots_dispatch::NowRefusal;
use crate::bots_ops::{bad, need, refuse, store_error, BotsOps};
use crate::bots_review::poll::OneHead;
use crate::bots_review::{ReviewHeads, BOT};
use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, BOT_CHANGE};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use notchling_work::bots::review_post::ReviewSettings;
use notchling_work::bots::templates::HEADS_RECIPE;
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};

const RUN_USAGE: &str = "bots.review.run takes {\"project\": text, \"pull\": number}";
const GET_USAGE: &str = "bots.review.settings.get takes {\"project\": text}";
const REQUEST_USAGE: &str = "bots.review.settings.request takes {\"project\": text, \"everyMinutes\": number?, \"post\": bool?, \"rulesFile\": text?, \"reason\": text?}";
const APPLY_USAGE: &str =
    "bots.review.settings.apply takes {\"project\": text, \"settings\": object}";

pub struct ReviewOps {
    bots: Arc<BotsOps>,
    heads: OnceLock<Arc<ReviewHeads>>,
}

fn settings_error(what: &str) -> ApiError {
    match what {
        "every" => bad("everyMinutes is 5 to 60.").with_reason("every"),
        _ => bad("rulesFile is a path inside the repository.").with_reason("rules_file"),
    }
}

pub(crate) fn changed(before: &ReviewSettings, args: &Value) -> Result<ReviewSettings, ApiError> {
    let mut after = before.clone();
    if let Some(every) = args.get("everyMinutes").filter(|v| !v.is_null()) {
        after.every_minutes = every
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| settings_error("every"))?;
    }
    if let Some(post) = args.get("post").filter(|v| !v.is_null()) {
        after.post = post.as_bool().ok_or_else(|| bad(REQUEST_USAGE))?;
    }
    if let Some(file) = args.get("rulesFile").filter(|v| !v.is_null()) {
        after.rules_file = file.as_str().ok_or_else(|| bad(REQUEST_USAGE))?.to_string();
    }
    after.check().map_err(settings_error)?;
    Ok(after)
}

pub(crate) fn difference(before: &ReviewSettings, after: &ReviewSettings) -> String {
    let mut parts = Vec::new();
    if before.every_minutes != after.every_minutes {
        parts.push(format!("everyMinutes={}", after.every_minutes));
    }
    if before.post != after.post {
        parts.push(format!("post={}", if after.post { "on" } else { "off" }));
    }
    if before.rules_file != after.rules_file {
        parts.push(format!("rulesFile={}", after.rules_file));
    }
    parts.join(" · ")
}

fn settings_json(project: &str, s: &ReviewSettings) -> Value {
    json!({
        "project": project,
        "everyMinutes": s.every_minutes,
        "post": s.post,
        "rulesFile": s.rules_file,
    })
}

fn now_refusal(why: NowRefusal) -> ApiError {
    match why {
        NowRefusal::Off => refuse("The bots switch is off.", "switch_off"),
        NowRefusal::NoBot => {
            bad("The Reviewer is not installed in that project.").with_reason("no_bot")
        }
        NowRefusal::Paused => refuse("The Reviewer is paused in that project.", "paused"),
        NowRefusal::NoTrigger => refuse(
            "The Reviewer has no pull request schedule in that project.",
            "no_trigger",
        ),
        NowRefusal::Busy => refuse(
            "The Reviewer is running in that project now. Try again when it ends.",
            "busy",
        ),
        NowRefusal::Skipped(_) => refuse(
            "The Reviewer cannot start now: limits, sessions or grants hold it back.",
            "not_now",
        ),
    }
}

impl ReviewOps {
    pub fn new(bots: Arc<BotsOps>) -> Arc<ReviewOps> {
        Arc::new(ReviewOps {
            bots,
            heads: OnceLock::new(),
        })
    }

    pub fn bind_heads(&self, heads: Arc<ReviewHeads>) {
        let _ = self.heads.set(heads);
    }

    fn project<'a>(
        &self,
        caller: &Caller,
        args: &'a Value,
        usage: &str,
    ) -> Result<&'a str, ApiError> {
        let project = need(args, "project", usage)?;
        self.bots.visible(caller, project)?;
        if self
            .bots
            .store
            .project_repo(project)
            .map_err(store_error)?
            .is_none()
        {
            return Err(
                bad("There is no such project, or no repository is set up for it.")
                    .with_reason("no_project"),
            );
        }
        Ok(project)
    }

    fn run(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let project = self.project(caller, args, RUN_USAGE)?;
        let pull = args
            .get("pull")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .ok_or_else(|| bad(RUN_USAGE))?;
        let heads = self
            .heads
            .get()
            .cloned()
            .ok_or_else(|| refuse("The Reviewer is not set up on this Mac.", "no_reviewer"))?;
        let dispatcher = self
            .bots
            .dispatcher()
            .ok_or_else(|| refuse("The bots switch is off.", "switch_off"))?;
        let run = dispatcher
            .run_now(BOT, project, HEADS_RECIPE, Some(OneHead::new(heads, pull)))
            .map_err(now_refusal)?;
        let post = self
            .bots
            .store
            .review_settings(project)
            .map_err(store_error)?
            .post;
        Ok(json!({"project": project, "pull": pull, "state": "working", "run": run, "post": post}))
    }

    fn settings(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = self.project(caller, args, GET_USAGE)?;
        let s = self
            .bots
            .store
            .review_settings(project)
            .map_err(store_error)?;
        Ok(settings_json(project, &s))
    }

    fn settings_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let project = self.project(caller, args, REQUEST_USAGE)?;
        let store = &self.bots.store;
        let before = store.review_settings(project).map_err(store_error)?;
        let after = changed(&before, args)?;
        if after == before || after.narrower_than(&before) {
            if dry_run(args) {
                return Ok(would_apply(ops::BOTS_REVIEW_SETTINGS_REQUEST));
            }
            store
                .put_review_settings(project, &after)
                .map_err(store_error)?;
            let mut out = settings_json(project, &after);
            out["applied"] = json!(true);
            return Ok(out);
        }
        let consent = &self.bots.consent;
        session_of(&consent.who(caller))?;
        let apply_args = json!({"project": project, "settings": after, "was": before});
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        let (reason, expires_in_ms, key) = options(args);
        let opening = Opening {
            kind: BOT_CHANGE,
            target: format!("review-settings:{project}"),
            change: json!({"action": BotChangeAction::ReviewSettings,
                "apply": {"op": ops::BOTS_REVIEW_SETTINGS_APPLY, "args": apply_args}}),
            facts: json!([fact(
                BotChangeAction::ReviewSettings.line(),
                json!({"project": project, "text": difference(&before, &after)})
            )]),
            request: json!({"op": ops::BOTS_REVIEW_SETTINGS_REQUEST,
                "action": BotChangeAction::ReviewSettings, "digest": digest}),
            parts: None,
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            return would_ask(consent, ops::BOTS_REVIEW_SETTINGS_REQUEST, &opening);
        }
        let opened = consent.open(caller, opening)?;
        Ok(shown(consent, opened.row()))
    }

    fn settings_apply(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let project = need(args, "project", APPLY_USAGE)?;
        let settings: ReviewSettings = args
            .get("settings")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .ok_or_else(|| bad(APPLY_USAGE))?;
        settings.check().map_err(settings_error)?;
        let store = &self.bots.store;
        if let Some(was) = args.get("was").filter(|v| !v.is_null()) {
            let was: ReviewSettings =
                serde_json::from_value(was.clone()).map_err(|_| bad(APPLY_USAGE))?;
            if store.review_settings(project).map_err(store_error)? != was {
                return Err(refuse(
                    "The settings changed since this card was opened. Ask again.",
                    "settings_changed",
                ));
            }
        }
        store
            .put_review_settings(project, &settings)
            .map_err(store_error)?;
        let mut out = settings_json(project, &settings);
        out["applied"] = json!(true);
        Ok(out)
    }
}

impl OpGroup for ReviewOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::BOTS_REVIEW_RUN => Some(OpSpec::AGENT_ACTS),
            ops::BOTS_REVIEW_SETTINGS_GET => Some(OpSpec::AGENT_READ),
            ops::BOTS_REVIEW_SETTINGS_REQUEST => Some(OpSpec::AGENT_ACTS),
            ops::BOTS_REVIEW_SETTINGS_APPLY => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_REVIEW_RUN => self.run(caller, args),
            ops::BOTS_REVIEW_SETTINGS_GET => self.settings(caller, args),
            ops::BOTS_REVIEW_SETTINGS_REQUEST => self.settings_request(caller, args),
            ops::BOTS_REVIEW_SETTINGS_APPLY => self.settings_apply(caller, args),
            _ => Err(ApiError::bad_request("Unknown op.")),
        }
    }
}

impl Cited for ReviewOps {
    fn claims(&self, op: &str, args: &Value) -> bool {
        op == ops::BOTS_REVIEW_SETTINGS_APPLY
            && args.get("consentId").is_some_and(|id| !id.is_null())
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        apply_card(&self.bots.consent, caller, op, args, run)
    }
}

#[cfg(test)]
#[path = "review_ops_tests.rs"]
mod tests;
