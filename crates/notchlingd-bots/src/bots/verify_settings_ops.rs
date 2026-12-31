use super::{refusal, VerifyOps};
use crate::bots_acts::change_asks::{would_apply, would_ask};
use crate::bots_asks::apply_card;
use crate::bots_ops::{bad, refuse, store_error, text_of};
use crate::bots_verify_repro::remote::{machine_refusal, project_organization};
use crate::cited::Cited;
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, BOT_CHANGE};
use notchling_local_api::{ops, ApiError, Caller};
use notchling_work::bots::verify_settings::{Post, SettingsError, VerifySettings, MAC};
use serde_json::{json, Value};

const REQUEST_USAGE: &str = "bots.verify.settings.request takes {\"project\": text?, \"post\": \"auto\"|\"ask\"|\"off\"?, \"reproduceOn\": text?, \"autoQueue\": bool?, \"caps\": {kind: number}?, \"trusted\": [text]?, \"reason\": text?}";
const APPLY_USAGE: &str =
    "bots.verify.settings.apply takes {\"project\": text, \"settings\": object}";

fn settings_error(error: SettingsError) -> ApiError {
    let (text, reason) = match error {
        SettingsError::Post => ("post is auto, ask or off.", "post"),
        SettingsError::Machine => ("reproduceOn names a machine.", "machine"),
        SettingsError::CapKind(_) => ("That cap has no such kind.", "cap_kind"),
        SettingsError::CapValue => ("That cap is too high.", "cap_value"),
        SettingsError::Trusted => ("trusted holds GitHub logins.", "trusted"),
    };
    bad(text).with_reason(reason)
}

pub(super) fn changed(before: &VerifySettings, args: &Value) -> Result<VerifySettings, ApiError> {
    let mut after = before.clone();
    if let Some(post) = args.get("post").filter(|v| !v.is_null()) {
        after.post = post
            .as_str()
            .and_then(Post::parse)
            .ok_or_else(|| settings_error(SettingsError::Post))?;
    }
    if let Some(on) = args.get("reproduceOn").filter(|v| !v.is_null()) {
        after.reproduce_on = on.as_str().ok_or_else(|| bad(REQUEST_USAGE))?.to_string();
    }
    if let Some(auto) = args.get("autoQueue").filter(|v| !v.is_null()) {
        after.auto_queue = auto.as_bool().ok_or_else(|| bad(REQUEST_USAGE))?;
    }
    if let Some(caps) = args.get("caps").filter(|v| !v.is_null()) {
        for (kind, n) in caps.as_object().ok_or_else(|| bad(REQUEST_USAGE))? {
            let n = n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| settings_error(SettingsError::CapValue))?;
            after.caps.insert(kind.clone(), n);
        }
    }
    if let Some(trusted) = args.get("trusted").filter(|v| !v.is_null()) {
        after.trusted = trusted
            .as_array()
            .ok_or_else(|| bad(REQUEST_USAGE))?
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| settings_error(SettingsError::Trusted))?;
    }
    after.check().map_err(settings_error)?;
    Ok(after)
}

pub(super) fn difference(before: &VerifySettings, after: &VerifySettings) -> String {
    let mut parts = Vec::new();
    if before.post != after.post {
        parts.push(format!("post={}", after.post.as_str()));
    }
    if before.reproduce_on != after.reproduce_on {
        parts.push(format!("reproduceOn={}", after.reproduce_on));
    }
    if before.auto_queue != after.auto_queue {
        parts.push(format!("autoQueue={}", after.auto_queue));
    }
    let (old, new) = (before.all_caps(), after.all_caps());
    for (kind, n) in &new {
        if old.get(kind) != Some(n) {
            parts.push(format!("caps.{kind}={n}"));
        }
    }
    if before.trusted != after.trusted {
        parts.push(format!("trusted={}", after.trusted.join(",")));
    }
    parts.join(" · ")
}

pub(super) fn settings_json(project: &str, repo: &str, s: &VerifySettings) -> Value {
    json!({
        "project": project,
        "repo": repo,
        "post": s.post.as_str(),
        "reproduceOn": s.reproduce_on,
        "autoQueue": s.auto_queue,
        "caps": s.all_caps(),
        "trusted": s.trusted,
    })
}

impl VerifyOps {
    fn refresh_cards(&self, project: &str, before: &VerifySettings, after: &VerifySettings) {
        if before.auto_queue != after.auto_queue {
            if let Some(poster) = self.poster.get() {
                poster.refresh_cards(project);
            }
        }
    }

    fn machine_ok(&self, project: &str, settings: &VerifySettings) -> Result<(), ApiError> {
        let machine = settings.reproduce_on.as_str();
        if machine.is_empty() || machine == MAC {
            return Ok(());
        }
        let store = &self.bots.store;
        let org = project_organization(store, project);
        let marks = store.marks(&org).map_err(store_error)?;
        let status = self
            .bots
            .checks
            .get()
            .map(|checks| checks.status(&org))
            .unwrap_or(Value::Null);
        match machine_refusal(&status, &marks, machine) {
            Some((text, reason)) => Err(refuse(text, reason)),
            None => Ok(()),
        }
    }

    pub(super) fn settings_request(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let target = self
            .verifier
            .pick(text_of(args, "project"))
            .map_err(refusal)?;
        self.bots.visible(caller, &target.project)?;
        let store = &self.bots.store;
        let before = store
            .verify_settings(&target.project)
            .map_err(store_error)?;
        let after = changed(&before, args)?;
        if after.reproduce_on != before.reproduce_on {
            self.machine_ok(&target.project, &after)?;
        }
        let repo = target.repo.full();
        if after == before || after.narrower_than(&before) {
            if dry_run(args) {
                return Ok(would_apply(ops::BOTS_VERIFY_SETTINGS_REQUEST));
            }
            store
                .put_verify_settings(&target.project, &after)
                .map_err(store_error)?;
            self.refresh_cards(&target.project, &before, &after);
            let mut shown = settings_json(&target.project, &repo, &after);
            shown["applied"] = json!(true);
            return Ok(shown);
        }
        let consent = &self.bots.consent;
        session_of(&consent.who(caller))?;
        let apply_args = json!({"project": target.project, "settings": after, "was": before});
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        let (reason, expires_in_ms, key) = options(args);
        let opening = Opening {
            kind: BOT_CHANGE,
            target: format!("verify-settings:{}", target.project),
            change: json!({"action": BotChangeAction::VerifySettings,
                "apply": {"op": ops::BOTS_VERIFY_SETTINGS_APPLY, "args": apply_args}}),
            facts: json!([fact(
                BotChangeAction::VerifySettings.line(),
                json!({"project": target.project, "text": difference(&before, &after)})
            )]),
            request: json!({"op": ops::BOTS_VERIFY_SETTINGS_REQUEST,
                "action": BotChangeAction::VerifySettings, "digest": digest}),
            parts: None,
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            return would_ask(consent, ops::BOTS_VERIFY_SETTINGS_REQUEST, &opening);
        }
        let opened = consent.open(caller, opening)?;
        Ok(shown(consent, opened.row()))
    }

    pub(super) fn settings_apply(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        ConsentOps::app_only(caller)?;
        let project = text_of(args, "project").ok_or_else(|| bad(APPLY_USAGE))?;
        let settings: VerifySettings = args
            .get("settings")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .ok_or_else(|| bad(APPLY_USAGE))?;
        settings.check().map_err(settings_error)?;
        let target = self.verifier.pick(Some(project)).map_err(refusal)?;
        let store = &self.bots.store;
        if let Some(was) = args.get("was").filter(|v| !v.is_null()) {
            let was: VerifySettings =
                serde_json::from_value(was.clone()).map_err(|_| bad(APPLY_USAGE))?;
            let now = store
                .verify_settings(&target.project)
                .map_err(store_error)?;
            if now != was {
                return Err(refuse(
                    "The settings changed since this card was opened. Ask again.",
                    "settings_changed",
                ));
            }
        }
        self.machine_ok(&target.project, &settings)?;
        let before = store
            .verify_settings(&target.project)
            .map_err(store_error)?;
        store
            .put_verify_settings(&target.project, &settings)
            .map_err(store_error)?;
        self.refresh_cards(&target.project, &before, &settings);
        let mut shown = settings_json(&target.project, &target.repo.full(), &settings);
        shown["applied"] = json!(true);
        Ok(shown)
    }
}

impl Cited for VerifyOps {
    fn claims(&self, op: &str, args: &Value) -> bool {
        (op == ops::BOTS_VERIFY_SETTINGS_APPLY
            || op == ops::BOTS_WORK_STATUS_APPLY
            || op == ops::GITHUB_ENABLE_APPLY)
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
#[path = "verify_settings_ops_tests.rs"]
mod tests;
