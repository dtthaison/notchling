use super::{refusal, VerifyOps};
use crate::bots_acts::change_asks::{would_apply, would_ask};
use crate::bots_ops::{bad, refuse, store_error, text_of};
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, BOT_CHANGE};
use notchling_local_api::{ops, ApiError, Caller};
use notchling_work::bots::work_status::{WorkWatch, CAP};
use serde_json::{json, Value};

const SET_USAGE: &str =
    "bots.work_status.set takes {\"project\": text?, \"on\": bool, \"reason\": text?}";
const APPLY_USAGE: &str = "bots.work_status.apply takes {\"project\": text, \"on\": bool}";

impl VerifyOps {
    pub(super) fn work_status_json(
        &self,
        project: &str,
        repo: &str,
        now: i64,
    ) -> Result<Value, ApiError> {
        let store = &self.bots.store;
        let on = store.work_status_on(project).map_err(store_error)?;
        let moved = store.work_moves_today(project, now).map_err(store_error)?;
        let generation = store.work_status_generation(project).map_err(store_error)?;
        let held = store
            .work_watch(repo)
            .map_err(store_error)?
            .as_deref()
            .map(WorkWatch::from_json)
            .filter(|watch| on && watch.generation == generation)
            .and_then(|watch| watch.hold)
            .map(|hold| hold.kind.name());
        Ok(json!({"on": on, "movedToday": moved, "cap": CAP, "held": held}))
    }

    pub(super) fn work_status_set(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(SET_USAGE))?;
        let target = self
            .verifier
            .pick(text_of(args, "project"))
            .map_err(refusal)?;
        self.bots.visible(caller, &target.project)?;
        if on && self.verifier.app_view(&target).id.is_none() {
            return Err(refuse(
                "Work Status needs the GitHub App for this project. Set it up first.",
                "no_app_id",
            ));
        }
        let store = &self.bots.store;
        let was = store.work_status_on(&target.project).map_err(store_error)?;
        let repo = target.repo.full();
        if on == was || !on {
            if dry_run(args) {
                return Ok(would_apply(ops::BOTS_WORK_STATUS_SET));
            }
            store
                .put_work_status(&target.project, on)
                .map_err(store_error)?;
            return Ok(json!({"project": target.project, "repo": repo, "on": on, "applied": true}));
        }
        let consent = &self.bots.consent;
        session_of(&consent.who(caller))?;
        let apply_args = json!({"project": target.project, "on": true, "was": was});
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        let (reason, expires_in_ms, key) = options(args);
        let opening = Opening {
            kind: BOT_CHANGE,
            target: format!("work-status:{}", target.project),
            change: json!({"action": BotChangeAction::WorkStatus,
                "apply": {"op": ops::BOTS_WORK_STATUS_APPLY, "args": apply_args}}),
            facts: json!([fact(
                BotChangeAction::WorkStatus.line(),
                json!({"project": target.project})
            )]),
            request: json!({"op": ops::BOTS_WORK_STATUS_SET,
                "action": BotChangeAction::WorkStatus, "digest": digest}),
            parts: None,
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            return would_ask(consent, ops::BOTS_WORK_STATUS_SET, &opening);
        }
        let opened = consent.open(caller, opening)?;
        Ok(shown(consent, opened.row()))
    }

    pub(super) fn work_status_apply(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let project = text_of(args, "project").ok_or_else(|| bad(APPLY_USAGE))?;
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(APPLY_USAGE))?;
        let target = self.verifier.pick(Some(project)).map_err(refusal)?;
        let store = &self.bots.store;
        if let Some(was) = args.get("was").and_then(Value::as_bool) {
            let now = store.work_status_on(&target.project).map_err(store_error)?;
            if now != was {
                return Err(refuse(
                    "Work Status changed since this card was opened. Ask again.",
                    "settings_changed",
                ));
            }
        }
        store
            .put_work_status(&target.project, on)
            .map_err(store_error)?;
        Ok(
            json!({"project": target.project, "repo": target.repo.full(), "on": on, "applied": true}),
        )
    }
}
