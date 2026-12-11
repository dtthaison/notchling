use std::sync::Arc;

use notchling_engine::bots::personal::connectors;
use notchling_engine::bots::personal::secrets::{
    default_days, Owner, Refusal, ShareRequest, THIS_MAC,
};
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::BotChangeAction;
use notchling_engine::vault::redact::wipe_string;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec, Tier};
use serde_json::{json, Value};

use super::PersonalOps;
use crate::bots_broker::Broker;
use crate::bots_ops::{bad, text_of};
use crate::bots_secret_notices::own_item;
use crate::setup_cards::shown;
use notchling_locale as t;

const SHARE_USAGE: &str = "bots.secret.share.request takes {\"bot\": text, \"entry\": text, \"connector\": \"notion\" | \"gmail\", \"days\": number?, \"machines\": [text]?, \"ownerTurnsOnly\": bool?, \"organization\": text?}";
const APPLY_USAGE: &str = "bots.secret.share takes {\"request\": id}";
const REVOKE_USAGE: &str =
    "bots.secret.revoke takes {\"bot\": text, \"entry\": text?, \"machine\": text?, \"organization\": text?}";
const REQUEST_USAGE: &str = "bots.secret.request takes {\"bot\": text, \"name\": text, \"connector\": \"notion\" | \"gmail\", \"note\": text?, \"organization\": text?}";
pub const OWN_PREFIX: &str = "own-";
pub const OWN_EXPIRES_MS: i64 = 3 * crate::bots_secret_notices::DAY_MS;
const USES_USAGE: &str = "vault.uses takes {\"entry\": text}";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_SECRET_LIST | ops::VAULT_USES => Some(OpSpec::AGENT_READ),
        ops::BOTS_SECRET_SHARE_REQUEST | ops::BOTS_SECRET_REVOKE | ops::BOTS_SECRET_REQUEST => {
            Some(OpSpec::AGENT_ACTS)
        }
        ops::BOTS_SECRET_SHARE => Some(OpSpec::APP),
        ops::BOTS_CONNECTOR_TOOLS | ops::BOTS_CONNECTOR_CALL => Some(OpSpec::AGENT_READ),
        _ => None,
    }
}

fn secret_refused(r: Refusal) -> ApiError {
    let message = match r {
        Refusal::OtherBot => "This entry belongs to another bot.",
        Refusal::OtherOrganization => "This entry belongs to another organization.",
        Refusal::TooShort => {
            "A secret under 8 characters cannot be masked, so it cannot be shared with a bot."
        }
        Refusal::UnknownConnector => "There is no such connector.",
        Refusal::UnknownRequest => "There is no such share request.",
        Refusal::TooMany => "Too many share cards are waiting. Answer some first.",
        _ => "That is not possible.",
    };
    bad(message).with_reason(r.code())
}

fn owner_json(owner: &Owner) -> Value {
    match owner {
        Owner::Personal => json!({"kind": "personal"}),
        Owner::Bot { organization, bot } => {
            json!({"kind": "bot", "organization": organization, "bot": bot})
        }
        Owner::Organization { organization } => {
            json!({"kind": "organization", "organization": organization})
        }
    }
}

impl PersonalOps {
    pub fn bind_broker(&self, broker: Arc<Broker>) {
        let _ = self.broker.set(broker);
    }

    pub(super) fn forget_secrets(&self, organization: &str, bot: &str) {
        if let Some(broker) = self.broker.get() {
            broker.stop_bot(organization, bot);
            let _ = broker.change_book(|b| b.remove_bot(organization, bot, true));
        }
    }

    fn broker(&self) -> Result<&Arc<Broker>, ApiError> {
        self.broker.get().ok_or_else(|| {
            ApiError::new(
                ErrorCode::Unavailable,
                "The connector broker is not running.",
            )
            .with_reason("broker_unavailable")
        })
    }

    pub(super) fn call_secrets(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_SECRET_LIST => self.secret_list(caller, args),
            ops::BOTS_SECRET_SHARE_REQUEST => self.secret_share_request(caller, args),
            ops::BOTS_SECRET_SHARE => self.secret_share(args),
            ops::BOTS_SECRET_REVOKE => self.secret_revoke(caller, args),
            ops::VAULT_USES => self.vault_uses(args),
            ops::BOTS_SECRET_REQUEST => self.secret_request(caller, args),
            ops::BOTS_CONNECTOR_TOOLS => crate::bots_gateway::tools_op(self.broker()?, caller),
            ops::BOTS_CONNECTOR_CALL => crate::bots_gateway::call_op(self.broker()?, caller, args),
            _ => Err(bad("unknown op")),
        }
    }

    fn secret_list(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let org = self.org(caller, args)?;
        let bot = text_of(args, "bot");
        let entry = text_of(args, "entry");
        let broker = self.broker()?;
        if let Some(bot) = bot {
            broker.settle_own(&org, bot);
        }
        broker.tell_ending();
        let book = broker.read_book();
        let now = (self.now)();
        let rules: Vec<Value> = book
            .rules_of(&org, bot, now)
            .into_iter()
            .filter(|(e, _)| entry.is_none_or(|x| x == e))
            .map(|(e, row)| {
                let mut v = json!(row);
                v["entry"] = json!(e);
                v["owner"] = owner_json(&book.owner(&e));
                v
            })
            .collect();
        let pending: Vec<Value> = book
            .pending
            .iter()
            .filter(|p| p.organization == org && bot.is_none_or(|b| b == p.bot))
            .map(|p| {
                json!({"request": p.id, "entry": p.entry, "bot": p.bot,
                    "connector": p.connector, "days": p.days, "machines": p.machines})
            })
            .collect();
        let owned: Vec<Value> = match bot {
            Some(b) => book
                .owned_by(&org, b)
                .into_iter()
                .map(Value::String)
                .collect(),
            None => Vec::new(),
        };
        Ok(json!({"organization": org, "rules": rules, "pending": pending, "owned": owned}))
    }

    fn secret_share_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let entry = text_of(args, "entry").ok_or_else(|| bad(SHARE_USAGE))?;
        let connector = text_of(args, "connector").ok_or_else(|| bad(SHARE_USAGE))?;
        let c =
            connectors::find(connector).ok_or_else(|| secret_refused(Refusal::UnknownConnector))?;
        let max = default_days(c.read_only);
        let days = match args.get("days") {
            None | Some(Value::Null) => max,
            Some(v) => v
                .as_i64()
                .filter(|d| *d >= 1)
                .ok_or_else(|| bad(SHARE_USAGE))?,
        };
        let machines: Vec<String> = match args.get("machines") {
            None | Some(Value::Null) => vec![THIS_MAC.to_string()],
            Some(Value::Array(items)) => items
                .iter()
                .map(|m| {
                    m.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| bad(SHARE_USAGE))
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err(bad(SHARE_USAGE)),
        };
        let owner_only = args
            .get("ownerTurnsOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let broker = self.broker()?;
        if !broker.has_entry(entry) {
            return Err(bad("There is no such entry in the Vault.").with_reason("secret_not_found"));
        }
        let now = (self.now)();
        let id = format!(
            "share-{}",
            &sha256_hex(
                format!(
                    "{}/{}/{entry}/{connector}/{now}",
                    home.organization(),
                    home.bot()
                )
                .as_bytes()
            )[..16]
        );
        let scope = if owner_only {
            t::bots::secrets_share_owner_only()
        } else {
            t::bots::secrets_share_routines()
        };
        let title = format!(
            "{} · {scope}",
            t::bots::secrets_share_card(days.min(max), entry, connector, &machines.join(", "))
        );
        let request = ShareRequest {
            id: id.clone(),
            entry: entry.to_string(),
            organization: home.organization().to_string(),
            bot: home.bot().to_string(),
            connector: connector.to_string(),
            days: days.min(max),
            machines,
            owner_turns_only: owner_only,
            at_ms: now,
        };
        broker
            .change_book(|b| b.request_share(request))
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(secret_refused)?;
        if caller.tier == Tier::App {
            return self.secret_share(&json!({"request": id}));
        }
        let apply = json!({"op": ops::BOTS_SECRET_SHARE,
            "args": {"request": id, "ownerTurnsOnly": owner_only}});
        let stable = json!({"op": ops::BOTS_SECRET_SHARE_REQUEST, "bot": home.bot(),
            "organization": home.organization(), "entry": entry, "connector": connector});
        let row = self.card(
            caller,
            args,
            BotChangeAction::SecretShare,
            (home.organization(), home.bot()),
            stable,
            apply,
            &title,
        )?;
        Ok(json!({"applied": false, "request": id, "card": shown(self.consent()?, &row)}))
    }

    fn secret_share(&self, args: &Value) -> Result<Value, ApiError> {
        let id = text_of(args, "request").ok_or_else(|| bad(APPLY_USAGE))?;
        let broker = self.broker()?;
        let book = broker.read_book();
        let ask = book
            .pending
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| secret_refused(Refusal::UnknownRequest))?;
        let c = connectors::find(&ask.connector)
            .ok_or_else(|| secret_refused(Refusal::UnknownConnector))?;
        let len = broker.value_len(&ask.entry).ok_or_else(|| {
            bad("There is no such entry in the Vault.").with_reason("secret_not_found")
        })?;
        let now = (self.now)();
        let narrow = args.get("ownerTurnsOnly").and_then(Value::as_bool) == Some(true);
        let rule = broker
            .change_book(|b| {
                if narrow {
                    if let Some(p) = b.pending.iter_mut().find(|p| p.id == id) {
                        p.owner_turns_only = true;
                    }
                }
                b.allow(
                    id,
                    &format!("card:{id}"),
                    len,
                    default_days(c.read_only),
                    now,
                )
            })
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(secret_refused)?;
        Ok(
            json!({"applied": true, "rule": rule.id, "entry": rule.entry, "bot": rule.bot,
            "connector": rule.connector, "untilMs": rule.until_ms,
            "ownerTurnsOnly": rule.owner_turns_only}),
        )
    }

    fn secret_revoke(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let bot = text_of(args, "bot").ok_or_else(|| bad(REVOKE_USAGE))?;
        let org = self.org(caller, args)?;
        let entry = text_of(args, "entry");
        let machine = text_of(args, "machine");
        let gone = self
            .broker()?
            .revoke(&org, bot, entry, machine)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let entries: Vec<&str> = gone.iter().map(|r| r.entry.as_str()).collect();
        Ok(json!({"bot": bot, "organization": org, "revoked": gone.len(), "entries": entries}))
    }

    fn vault_uses(&self, args: &Value) -> Result<Value, ApiError> {
        let entry = text_of(args, "entry").ok_or_else(|| bad(USES_USAGE))?;
        let broker = self.broker()?;
        let book = broker.read_book();
        let now = (self.now)();
        Ok(json!({
            "entry": entry,
            "owner": owner_json(&book.owner(entry)),
            "bots": book.uses_of(entry, now),
        }))
    }
}

impl PersonalOps {
    fn secret_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let name = text_of(args, "name").ok_or_else(|| bad(REQUEST_USAGE))?;
        let connector = text_of(args, "connector").ok_or_else(|| bad(REQUEST_USAGE))?;
        let c =
            connectors::find(connector).ok_or_else(|| secret_refused(Refusal::UnknownConnector))?;
        if !notchling_engine::vault::entry::valid_name(name) {
            return Err(bad(REQUEST_USAGE));
        }
        let broker = self.broker()?;
        let (organization, bot) = (home.organization(), home.bot());
        let book = broker.read_book();
        let taken = broker.has_entry(name)
            || book.owners.contains_key(name)
            || book.rules.iter().any(|r| r.entry == name);
        if taken {
            return Err(
                bad("That name is in use. Share the entry instead, or pick a new name.")
                    .with_reason("secret_name_taken"),
            );
        }
        let now = (self.now)();
        let id = format!(
            "{OWN_PREFIX}{}",
            &sha256_hex(format!("{organization}/{bot}/{name}/{connector}/{now}").as_bytes())[..16]
        );
        let request = ShareRequest {
            id: id.clone(),
            entry: name.to_string(),
            organization: organization.to_string(),
            bot: bot.to_string(),
            connector: connector.to_string(),
            days: default_days(c.read_only),
            machines: vec![THIS_MAC.to_string()],
            owner_turns_only: false,
            at_ms: now,
        };
        broker
            .change_book(|b| {
                b.request_share(request)?;
                b.own_for_bot(name, organization, bot);
                Ok(())
            })
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(secret_refused)?;
        let note = text_of(args, "note")
            .map(str::to_string)
            .unwrap_or_else(|| format!("For the bot {bot}, through {connector}."));
        let form =
            json!({"name": name, "kind": "token", "note": note, "reason": args.get("reason")});
        let asked = broker
            .source()
            .ask_form(caller, &form)
            .unwrap_or_else(|| Err(ApiError::internal("the Vault is not here")));
        match asked {
            Ok(reply) => Ok(json!({"request": id, "entry": name, "form": reply})),
            Err(e) => {
                let _ = broker.change_book(|b| {
                    b.pending.retain(|p| p.id != id);
                    b.owners.remove(name);
                });
                Err(e)
            }
        }
    }
}

impl Broker {
    pub fn settle_own(&self, organization: &str, bot: &str) -> usize {
        let now = self.now_ms();
        let book = self.read_book();
        let mine: Vec<(String, String, i64)> = book
            .pending
            .iter()
            .filter(|p| {
                p.id.starts_with(OWN_PREFIX) && p.organization == organization && p.bot == bot
            })
            .map(|p| (p.id.clone(), p.entry.clone(), p.at_ms))
            .collect();
        let mut settled = 0;
        for (id, entry, at) in mine {
            let len = self.value_len(&entry);
            if len.is_none() && now - at >= OWN_EXPIRES_MS {
                self.drop_own(&id, &entry, organization, bot);
                continue;
            }
            let Some(len) = len else {
                continue;
            };
            let card = format!("request:{id}");
            match self.change_book(|b| b.allow(&id, &card, len, 1, now)) {
                Ok(Ok(_)) => {
                    settled += 1;
                    self.tell_own(own_item(&id, bot, &entry, false, now));
                }
                Ok(Err(Refusal::TooShort)) => {
                    self.drop_own(&id, &entry, organization, bot);
                    self.tell_own(own_item(&id, bot, &entry, true, now));
                }
                _ => {}
            }
        }
        settled
    }

    fn drop_own(&self, id: &str, entry: &str, organization: &str, bot: &str) {
        let _ = self.change_book(|b| {
            b.pending.retain(|p| p.id != id);
            let ours = matches!(
                b.owners.get(entry),
                Some(Owner::Bot { organization: o, bot: x }) if o == organization && x == bot
            );
            if ours && !b.rules.iter().any(|r| r.entry == entry) {
                b.owners.remove(entry);
            }
        });
    }

    pub fn value_len(&self, entry: &str) -> Option<usize> {
        let v = self.source().value(entry)?;
        let n = v.len();
        wipe_string(v);
        Some(n)
    }

    pub fn has_entry(&self, entry: &str) -> bool {
        self.source().exists(entry)
    }
}

#[cfg(test)]
#[path = "bots_personal_secrets_tests.rs"]
mod tests;
