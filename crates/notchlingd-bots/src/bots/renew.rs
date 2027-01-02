use super::{Card, BUILDER};
use crate::bots_acts::project_of;
use crate::bots_ops::{bad, store_error, text_of, BotsOps};
use crate::setup_cards::{fact, session_of};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::BotChangeAction;
use notchling_local_api::{ops, ApiError, Caller, Tier};
use notchling_work::bots::grants::card_key;
use notchling_work::bots::templates::{self, GRANT_TTL_MS};
use notchling_work::bots::Grant;
use serde_json::{json, Value};

const RENEW_USAGE: &str = "bots.renew.request takes {\"bot\": text, \"project\": text, \"ask\": bool?, \"consent\": {...}?, \"dryRun\": bool?}";
const BUILDER_RENEWS: &str = "The Builder renews with notchling bot grant, which keeps its powers.";

impl BotsOps {
    pub(crate) fn renew_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let project = project_of(args, RENEW_USAGE)?;
        let bot = text_of(args, "bot")
            .ok_or_else(|| bad(RENEW_USAGE))?
            .to_string();
        let asks = args.get("ask").and_then(Value::as_bool) == Some(true);
        if caller.tier == Tier::App && !asks {
            return self.renew_apply(&bot, &project, args);
        }
        self.gate()?;
        if caller.tier != Tier::App {
            let who = self.consent.who(caller);
            session_of(&who)?;
            self.visible(caller, &project)?;
        }
        self.renew_grant_of(&bot, &project)?;
        let now = self.now();
        let current = self
            .store
            .live_grants(&bot, &project, now)
            .map_err(store_error)?
            .iter()
            .map(|g| g.expires_at)
            .max()
            .unwrap_or(0);
        let apply_args = json!({"bot": bot, "project": project});
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        let card = Card {
            op: ops::BOTS_RENEW_REQUEST,
            action: BotChangeAction::Renew,
            target: format!("renew:{bot}:{project}"),
            key: format!("renew:{}", card_key(&bot, &project, current)),
            request: json!({"op": ops::BOTS_RENEW_REQUEST, "action": BotChangeAction::Renew,
                "digest": digest}),
            change: json!({"action": BotChangeAction::Renew, "bot": bot, "project": project,
                "expiresAt": now + GRANT_TTL_MS,
                "apply": {"op": ops::BOTS_RENEW_REQUEST, "args": apply_args}}),
            facts: json!([fact(
                BotChangeAction::Renew.line(),
                json!({"bot": bot, "project": project})
            )]),
            expires_in_ms: None,
            args,
        };
        self.open_card(caller, card)
    }

    fn renew_grant_of(&self, bot: &str, project: &str) -> Result<Grant, ApiError> {
        crate::bots_locked::must_run(bot)?;
        if bot == BUILDER {
            return Err(bad(BUILDER_RENEWS).with_reason("use_grant"));
        }
        let instance = self
            .store
            .list_instances(Some(project), None)
            .map_err(store_error)?
            .into_iter()
            .find(|i| i.bot == bot)
            .ok_or_else(|| bad("There is no such bot.").with_reason("no_bot"))?;
        let template = templates::find(&instance.template.id)
            .ok_or_else(|| bad("There is no such template.").with_reason("no_template"))?;
        template
            .instances(project, &instance.organization, &[bot.to_string()])
            .into_iter()
            .next()
            .map(|(_, grant)| grant)
            .ok_or_else(|| bad("There is no such bot.").with_reason("no_bot"))
    }

    fn renew_apply(&self, bot: &str, project: &str, args: &Value) -> Result<Value, ApiError> {
        self.gate()?;
        let _hold = self.hold();
        let mut grant = self.renew_grant_of(bot, project)?;
        let expires_at = self.now() + GRANT_TTL_MS;
        grant.card_id = text_of(args, "cardId").unwrap_or("app").to_string();
        grant.expires_at = expires_at;
        self.store.upsert_grant(&grant).map_err(store_error)?;
        Ok(json!({"bot": bot, "project": project, "expiresAt": expires_at}))
    }
}

#[cfg(test)]
#[path = "renew_tests.rs"]
mod tests;
