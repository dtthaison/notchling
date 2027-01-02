use crate::bots_acts::project_of;
use crate::bots_ops::{bad, refuse, store_error, text_of, BotsOps};
use crate::consent_ops::{options, retry_of, Opening};
use crate::setup_cards::{dry_run, fact, session_of, shown};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{
    BotChangeAction, BotGrantChange, BotModelPick, BotPowers, BOT_CHANGE,
};
use notchling_local_api::{ops, ApiError, Caller, ClientKind, Tier};
use notchling_work::bots::grants::{
    card_key, covers, default_powers, runnable, step_up_pick, valid_actions, writer_pick,
    PUBLISH_ACTIONS,
};
use notchling_work::bots::templates::{self, GRANT_TTL_MS};
use notchling_work::bots::Grant;
use serde_json::{json, Value};

pub const BUILDER: &str = "builder";
pub const GRANTS_PER_DAY: u32 = 5;
const GRANT_USAGE: &str = "bots.grant.request takes {\"bot\": \"builder\", \"project\": text, \"powers\": {\"publish\": [action]?, \"checks\": bool?, \"writer\": {\"tool\": text, \"model\": text, \"effort\": text}?, \"stepUp\": {...}?}?, \"consent\": {...}?, \"dryRun\": bool?}";
const SHORTCUT_USAGE: &str =
    "projects.set takes {\"project\": text, \"planShortcut\": bool, \"consent\": {...}?, \"dryRun\": bool?}";
const KEY_REUSED: &str = "That key was used for a different request. Use a new key.";
const CAP: &str = "That is enough grant requests for today.";

fn pick_of(powers: Option<&Value>, name: &str, fallback: BotModelPick) -> Option<BotModelPick> {
    let Some(given) = powers.and_then(|p| p.get(name)).filter(|p| !p.is_null()) else {
        return Some(fallback);
    };
    let text = |key: &str| {
        given
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty() && t.chars().count() <= 64)
            .map(str::to_string)
    };
    Some(BotModelPick {
        tool: text("tool")?,
        model: text("model")?,
        effort: text("effort")?,
    })
}

fn powers_of(args: &Value) -> Result<BotPowers, ApiError> {
    let given = args.get("powers").filter(|p| !p.is_null());
    let mut publish: Vec<String> = Vec::new();
    if let Some(list) = given.and_then(|p| p.get("publish")) {
        let Some(list) = list.as_array() else {
            return Err(bad(GRANT_USAGE));
        };
        for entry in list {
            let name = entry.as_str().ok_or_else(|| bad(GRANT_USAGE))?;
            if !publish.iter().any(|p| p == name) {
                publish.push(name.to_string());
            }
        }
    }
    if publish.is_empty() {
        publish = PUBLISH_ACTIONS.iter().map(|a| a.to_string()).collect();
    }
    if !valid_actions(&publish) {
        return Err(bad("Those publish actions are not known.").with_reason("bad_value"));
    }
    let checks = given
        .and_then(|p| p.get("checks"))
        .map_or(Some(true), Value::as_bool)
        .ok_or_else(|| bad(GRANT_USAGE))?;
    let writer = pick_of(given, "writer", writer_pick()).ok_or_else(|| bad(GRANT_USAGE))?;
    let step_up = pick_of(given, "stepUp", step_up_pick()).ok_or_else(|| bad(GRANT_USAGE))?;
    let mut powers = default_powers(writer, step_up);
    if !runnable(&powers) {
        return Err(
            bad(notchling_locale::bots::build_grant_writer_claude_only())
                .with_reason("writer_tool"),
        );
    }
    powers.publish = publish;
    powers.checks = checks;
    Ok(powers)
}

fn daemon_caller() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::App,
        peer: None,
        pid: Some(std::process::id()),
    }
}

pub(crate) struct Card<'a> {
    pub(crate) op: &'static str,
    pub(crate) action: BotChangeAction,
    pub(crate) target: String,
    pub(crate) key: String,
    pub(crate) request: Value,
    pub(crate) change: Value,
    pub(crate) facts: Value,
    pub(crate) expires_in_ms: Option<i64>,
    pub(crate) args: &'a Value,
}

impl BotsOps {
    pub(crate) fn grant_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier == Tier::App {
            return self.grant_apply(args);
        }
        self.gate()?;
        let who = self.consent.who(caller);
        let session = session_of(&who)?;
        let (project, powers) = self.grant_input(args)?;
        self.visible(caller, &project)?;
        let now = self.now();
        let current = self
            .store
            .live_grants(BUILDER, &project, now)
            .map_err(store_error)?
            .iter()
            .map(|g| g.expires_at)
            .max()
            .unwrap_or(0);
        let card = self.grant_card(&project, &powers, current, now, args);
        if !dry_run(args) {
            let quota = format!("session:{session}");
            if !self
                .store
                .take_quota(&quota, "grant", GRANTS_PER_DAY, now)
                .map_err(store_error)?
            {
                return Err(refuse(CAP, "cap").with_field("capPerDay", json!(GRANTS_PER_DAY)));
            }
        }
        self.open_card(caller, card)
    }

    fn grant_input(&self, args: &Value) -> Result<(String, BotPowers), ApiError> {
        let project = project_of(args, GRANT_USAGE)?;
        let bot = text_of(args, "bot");
        bot.map_or(Ok(()), crate::bots_locked::must_run)?;
        if bot != Some(BUILDER) {
            return Err(bad("Only the Builder takes a grant.").with_reason("no_bot"));
        }
        let known = self
            .store
            .list_instances(Some(&project), None)
            .map_err(store_error)?
            .iter()
            .any(|i| i.bot == BUILDER);
        if !known {
            return Err(bad("There is no such bot.").with_reason("no_bot"));
        }
        Ok((project, powers_of(args)?))
    }

    fn grant_card<'a>(
        &self,
        project: &str,
        powers: &BotPowers,
        current: i64,
        now: i64,
        args: &'a Value,
    ) -> Card<'a> {
        let spec = templates::builder();
        let mut change = serde_json::to_value(BotGrantChange {
            action: BotChangeAction::Grant,
            bot: BUILDER.to_string(),
            project: project.to_string(),
            tools: spec.tools.iter().map(|t| t.to_string()).collect(),
            paths: vec![project.to_string()],
            commands: spec.commands.iter().map(|c| c.to_string()).collect(),
            network: false,
            powers: powers.clone(),
            expires_at: now + GRANT_TTL_MS,
        })
        .unwrap_or(Value::Null);
        let apply_args = json!({"bot": BUILDER, "project": project, "powers": powers});
        change["apply"] = json!({"op": ops::BOTS_GRANT_REQUEST, "args": apply_args});
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        Card {
            op: ops::BOTS_GRANT_REQUEST,
            action: BotChangeAction::Grant,
            target: format!("grant:{BUILDER}:{project}"),
            key: card_key(BUILDER, project, current),
            request: json!({"op": ops::BOTS_GRANT_REQUEST, "action": BotChangeAction::Grant,
                "digest": digest}),
            change,
            facts: json!([fact(
                BotChangeAction::Grant.line(),
                json!({"project": project, "days": GRANT_TTL_MS / 86_400_000})
            )]),
            expires_in_ms: None,
            args,
        }
    }

    pub(crate) fn open_card(&self, caller: &Caller, card: Card<'_>) -> Result<Value, ApiError> {
        let (reason, expires_in_ms, _) = options(card.args);
        let key = Some(card.key.clone());
        if !dry_run(card.args) {
            if let Some(first) = self.consent.earlier(caller, BOT_CHANGE, &card.key)? {
                return if first.request == card.request {
                    Ok(shown(&self.consent, &first))
                } else {
                    Err(bad(KEY_REUSED).with_reason("key_reused"))
                };
            }
        }
        let opening = Opening {
            parts: None,
            kind: BOT_CHANGE,
            target: card.target,
            request: card.request,
            change: card.change,
            facts: card.facts,
            reason,
            expires_in_ms: card.expires_in_ms.or(expires_in_ms),
            key,
            retry_of: retry_of(card.args),
        };
        if dry_run(card.args) {
            let would = self.consent.would(&opening)?;
            return Ok(json!({"dryRun": true, "op": card.op, "would": "ask",
                "action": card.action, "change": opening.change, "request": would,
                "error": null}));
        }
        let opened = self.consent.open(caller, opening)?;
        Ok(shown(&self.consent, opened.row()))
    }

    fn grant_apply(&self, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let (project, powers) = self.grant_input(args)?;
        let spec = templates::builder();
        let now = self.now();
        let card_id = text_of(args, "cardId").unwrap_or("app").to_string();
        let expires_at = now + GRANT_TTL_MS;
        self.store
            .upsert_grant(&Grant {
                bot: BUILDER.to_string(),
                project: project.clone(),
                tools: spec.tools.iter().map(|t| t.to_string()).collect(),
                paths: vec![project.clone()],
                network: Vec::new(),
                commands: spec.commands.iter().map(|c| c.to_string()).collect(),
                card_id: card_id.clone(),
                expires_at,
            })
            .map_err(store_error)?;
        self.store
            .set_grant_powers(BUILDER, &project, &card_id, &powers, now)
            .map_err(store_error)?;
        Ok(
            json!({"bot": BUILDER, "project": project, "expiresAt": expires_at,
            "powers": powers, "ready": covers(&powers)}),
        )
    }

    pub fn renew_grant(&self, bot: &str, project: &str, expires_at: i64) {
        if self.gate().is_err() {
            return;
        }
        if bot != BUILDER {
            let ask = json!({"bot": bot, "project": project, "ask": true});
            let _ = self.renew_request(&daemon_caller(), &ask);
            return;
        }
        let now = self.now();
        let Ok(Some(found)) = self.store.grant_powers(bot, project, now) else {
            return;
        };
        if !notchling_work::bots::grants::renewal_due(found.expires_at, now) {
            return;
        }
        let none = Value::Null;
        let card = self.grant_card(project, &found.powers, expires_at, now, &none);
        let _ = self.open_card(&daemon_caller(), card);
    }

    pub(crate) fn shortcut_set(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = project_of(args, SHORTCUT_USAGE)?;
        let on = args
            .get("planShortcut")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(SHORTCUT_USAGE))?;
        if caller.tier == Tier::App {
            return self.shortcut_apply(&project, on);
        }
        self.gate()?;
        let who = self.consent.who(caller);
        let session = session_of(&who)?;
        self.visible(caller, &project)?;
        let apply_args = json!({"project": project, "planShortcut": on});
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        let card = Card {
            op: ops::PROJECTS_SET,
            action: BotChangeAction::Shortcut,
            target: format!("shortcut:{project}"),
            key: format!("shortcut:{project}:{on}"),
            request: json!({"op": ops::PROJECTS_SET, "action": BotChangeAction::Shortcut,
                "digest": digest}),
            change: json!({"action": BotChangeAction::Shortcut, "project": project,
                "planShortcut": on,
                "apply": {"op": ops::PROJECTS_SET, "args": apply_args}}),
            facts: json!([fact(
                if on {
                    "consent-bots-shortcut-on"
                } else {
                    "consent-bots-shortcut-off"
                },
                json!({"project": project})
            )]),
            expires_in_ms: None,
            args,
        };
        if !dry_run(args)
            && !self
                .store
                .take_quota(
                    &format!("session:{session}"),
                    "shortcut",
                    GRANTS_PER_DAY,
                    self.now(),
                )
                .map_err(store_error)?
        {
            return Err(refuse(CAP, "cap").with_field("capPerDay", json!(GRANTS_PER_DAY)));
        }
        self.open_card(caller, card)
    }

    fn shortcut_apply(&self, project: &str, on: bool) -> Result<Value, ApiError> {
        if on {
            self.gate()?;
        }
        if !self
            .store
            .set_plan_shortcut(project, on)
            .map_err(store_error)?
        {
            return Err(bad("There is no such project.").with_reason("no_project"));
        }
        Ok(json!({"project": project, "planShortcut": on}))
    }
}

#[path = "renew.rs"]
mod renew;

#[cfg(test)]
#[path = "build_grant_tests.rs"]
mod tests;
