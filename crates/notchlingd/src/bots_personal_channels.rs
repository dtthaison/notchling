use notchling_engine::bots::channels::telegram::{self, Decision, Event, Pairing, Request, Update};
use notchling_engine::bots::channels::KINDS;
use notchling_engine::bots::personal::journal;
use notchling_engine::bots::personal::secrets::{
    Refusal, SecretBook, ShareRequest, UseRule, THIS_MAC,
};
use notchling_engine::bridge::net::crypto::{random_token, sha256_hex};
use notchling_engine::consent::BotChangeAction;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use serde_json::{json, Value};

use super::secrets_ops::secret_refused;
use super::PersonalOps;
use crate::bots_broker::Broker;
use crate::bots_ops::{bad, text_of};
use crate::bots_secret_notices::notice;
use crate::op_group::OpGroup;
use crate::setup_cards::shown;
use notchling_engine::bots::personal;
use notchling_locale as t;

const REQUEST_USAGE: &str = "bots.channel.request takes {\"bot\": text, \"kind\": \"telegram\", \"entry\": Vault entry with the bot token, \"organization\": text?}";
const ADD_USAGE: &str = "bots.channel.add takes {\"request\": id}";
const BOT_USAGE: &str = "takes {\"bot\": text, \"organization\": text?}";
pub const CHANNEL_DAYS: i64 = 14;
const PAIR_NOTICE: &str = "bots-channel-pair-";
const PAIRED_NOTICE: &str = "bots-channel-paired-";
pub const STALE_MS: i64 = 10 * 60 * 1000;

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_CHANNELS => Some(OpSpec::AGENT_READ),
        ops::BOTS_CHANNEL_REQUEST | ops::BOTS_CHANNEL_PAIR_REQUEST | ops::BOTS_CHANNEL_REMOVE => {
            Some(OpSpec::AGENT_ACTS)
        }
        ops::BOTS_CHANNEL_ADD | ops::BOTS_CHANNEL_PAIR => Some(OpSpec::APP),
        _ => None,
    }
}

fn is_channel(r: &UseRule, organization: &str, bot: &str) -> bool {
    r.organization == organization && r.bot == bot && r.connector == telegram::ID
}

fn live(r: &UseRule, now: i64) -> bool {
    r.until_ms.is_none_or(|u| u > now)
}

fn taken(book: &SecretBook, organization: &str, bot: &str, entry: &str, now: i64) -> bool {
    book.rules.iter().any(|r| {
        r.connector == telegram::ID
            && live(r, now)
            && if is_channel(r, organization, bot) {
                r.entry != entry
            } else {
                r.entry == entry
            }
    })
}

fn conflict() -> ApiError {
    bad(t::bots::secrets_channel_conflict()).with_reason("channel_taken")
}

pub fn account(pairing: &Pairing) -> String {
    let id = pairing.owner.unwrap_or_default().to_string();
    match &pairing.handle {
        Some(handle) => t::bots::secrets_channel_account_named(handle, &id),
        None => t::bots::secrets_channel_account(&id),
    }
}

pub fn channel_of<'a>(book: &'a SecretBook, organization: &str, bot: &str) -> Option<&'a UseRule> {
    book.rules
        .iter()
        .find(|r| is_channel(r, organization, bot) && r.telegram.is_some())
}

fn missing() -> ApiError {
    bad(t::bots::secrets_channel_missing()).with_reason("channel_missing")
}

fn paired() -> ApiError {
    bad(t::bots::secrets_channel_paired()).with_reason("channel_paired")
}

impl PersonalOps {
    pub(super) fn call_channels(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_CHANNELS => self.channels(caller, args),
            ops::BOTS_CHANNEL_REQUEST => self.channel_request(caller, args),
            ops::BOTS_CHANNEL_ADD => self.channel_add(args),
            ops::BOTS_CHANNEL_PAIR_REQUEST => self.channel_pair_request(caller, args),
            ops::BOTS_CHANNEL_PAIR => self.channel_pair(caller, args),
            ops::BOTS_CHANNEL_REMOVE => self.channel_remove(caller, args),
            _ => Err(bad("unknown op")),
        }
    }

    fn channels(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let org = self.org(caller, args)?;
        let bot = text_of(args, "bot");
        let book = self.broker()?.read_book();
        let now = (self.now)();
        let rows: Vec<Value> = book
            .rules
            .iter()
            .filter(|r| r.organization == org && r.connector == telegram::ID)
            .filter(|r| bot.is_none_or(|b| b == r.bot))
            .filter_map(|r| {
                let p = r.telegram.as_ref()?;
                Some(json!({"bot": r.bot, "kind": telegram::ID, "entry": r.entry,
                    "paired": p.owner.is_some(), "pairing": p.owner.is_none() && p.active(now),
                    "expired": !live(r, now), "account": p.owner.map(|_| account(p)),
                    "untilMs": r.until_ms, "lastUseMs": r.last_use_ms, "dropped": p.dropped}))
            })
            .collect();
        let pending: Vec<Value> = book
            .pending
            .iter()
            .filter(|p| p.organization == org && p.connector == telegram::ID)
            .filter(|p| bot.is_none_or(|b| b == p.bot))
            .map(|p| json!({"request": p.id, "bot": p.bot, "kind": telegram::ID, "entry": p.entry}))
            .collect();
        Ok(json!({"organization": org, "kinds": KINDS, "channels": rows, "pending": pending}))
    }

    fn channel_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        if text_of(args, "kind").unwrap_or(telegram::ID) != telegram::ID {
            return Err(bad(REQUEST_USAGE).with_reason("channel_kind"));
        }
        let entry = text_of(args, "entry").ok_or_else(|| bad(REQUEST_USAGE))?;
        let (org, bot) = (home.organization(), home.bot());
        let broker = self.broker()?;
        if !broker.has_entry(entry) {
            return Err(bad("There is no such entry in the Vault.").with_reason("secret_not_found"));
        }
        let now = (self.now)();
        if taken(&broker.read_book(), org, bot, entry, now) {
            return Err(conflict());
        }
        let id = format!(
            "channel-{}",
            &sha256_hex(format!("{org}/{bot}/{entry}/{}/{now}", telegram::ID).as_bytes())[..16]
        );
        let request = ShareRequest {
            id: id.clone(),
            entry: entry.to_string(),
            organization: org.to_string(),
            bot: bot.to_string(),
            connector: telegram::ID.to_string(),
            days: CHANNEL_DAYS,
            machines: vec![THIS_MAC.to_string()],
            owner_turns_only: false,
            at_ms: now,
        };
        broker
            .change_book(|b| b.request_share(request))
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(secret_refused)?;
        if caller.tier == Tier::App {
            return self.channel_add(&json!({"request": id}));
        }
        let text = format!(
            "{} {}",
            t::bots::secrets_channel_use(entry),
            t::bots::secrets_channel_privacy()
        );
        let apply = json!({"op": ops::BOTS_CHANNEL_ADD, "args": {"request": id}});
        let stable = json!({"op": ops::BOTS_CHANNEL_REQUEST, "bot": bot,
            "organization": org, "entry": entry, "kind": telegram::ID});
        let row = self.card(
            caller,
            args,
            BotChangeAction::SecretShare,
            (org, bot),
            stable,
            apply,
            &text,
        )?;
        Ok(json!({"applied": false, "request": id, "card": shown(self.consent()?, &row)}))
    }

    fn channel_add(&self, args: &Value) -> Result<Value, ApiError> {
        let id = text_of(args, "request").ok_or_else(|| bad(ADD_USAGE))?;
        let broker = self.broker()?;
        let book = broker.read_book();
        let ask = book
            .pending
            .iter()
            .find(|p| p.id == id && p.connector == telegram::ID)
            .ok_or_else(|| secret_refused(Refusal::UnknownRequest))?;
        let (org, bot, entry) = (ask.organization.clone(), ask.bot.clone(), ask.entry.clone());
        let len = broker.value_len(&ask.entry).ok_or_else(|| {
            bad("There is no such entry in the Vault.").with_reason("secret_not_found")
        })?;
        let now = (self.now)();
        let rule = broker
            .change_book(|b| {
                if taken(b, &org, &bot, &entry, now) {
                    return Err(conflict());
                }
                let before = b.rules.clone();
                let kept = b
                    .rules
                    .iter()
                    .find(|r| is_channel(r, &org, &bot) && r.entry == entry)
                    .and_then(|r| r.telegram.clone())
                    .unwrap_or_default();
                b.rules.retain(|r| !is_channel(r, &org, &bot));
                let rule = match b.allow(id, &format!("card:{id}"), len, CHANNEL_DAYS, now) {
                    Ok(rule) => rule,
                    Err(refusal) => {
                        b.rules = before;
                        return Err(secret_refused(refusal));
                    }
                };
                if let Some(r) = b.rules.iter_mut().find(|r| r.id == rule.id) {
                    r.telegram = Some(kept);
                }
                Ok(rule)
            })
            .map_err(|e| ApiError::internal(e.to_string()))??;
        Ok(
            json!({"applied": true, "rule": rule.id, "bot": rule.bot, "entry": rule.entry,
            "kind": telegram::ID, "untilMs": rule.until_ms}),
        )
    }

    fn channel_pair_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let (org, bot) = (home.organization(), home.bot());
        let book = self.broker()?.read_book();
        let rule = channel_of(&book, org, bot).ok_or_else(missing)?;
        if rule.telegram.as_ref().is_some_and(|p| p.owner.is_some()) {
            return Err(paired());
        }
        if caller.tier == Tier::App {
            return self.channel_pair(caller, args);
        }
        let apply =
            json!({"op": ops::BOTS_CHANNEL_PAIR, "args": {"bot": bot, "organization": org}});
        let stable = json!({"op": ops::BOTS_CHANNEL_PAIR_REQUEST, "bot": bot, "organization": org});
        let text = format!(
            "{} {}",
            t::bots::secrets_channel_pair_card(),
            t::bots::secrets_channel_privacy()
        );
        let row = self.card(
            caller,
            args,
            BotChangeAction::Personal,
            (org, bot),
            stable,
            apply,
            &text,
        )?;
        Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}))
    }

    fn channel_pair(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let bot = text_of(args, "bot").ok_or_else(|| bad(BOT_USAGE))?;
        let org = self.org(caller, args)?;
        let broker = self.broker()?;
        let code = random_token(6).map_err(|_| ApiError::internal("random"))?;
        let now = (self.now)();
        let until = now + telegram::PAIR_MS;
        let hash = sha256_hex(code.as_bytes());
        let hash_tag = hash[..8].to_string();
        broker
            .change_book(|b| {
                let rule = b
                    .rules
                    .iter_mut()
                    .find(|r| is_channel(r, &org, bot) && r.telegram.is_some())
                    .ok_or_else(missing)?;
                let p = rule.telegram.get_or_insert_with(Pairing::default);
                if p.owner.is_some() {
                    return Err(paired());
                }
                p.challenge = Some(hash);
                p.expires_ms = until;
                Ok(())
            })
            .map_err(|e| ApiError::internal(e.to_string()))??;
        broker.tell_own(notice(
            format!("{PAIR_NOTICE}{org}-{bot}-{}", hash_tag),
            t::bots::secrets_channel_pair_title(bot),
            t::bots::secrets_channel_challenge(&code),
            now,
        ));
        Ok(
            json!({"applied": true, "bot": bot, "kind": telegram::ID, "pairing": true, "untilMs": until}),
        )
    }

    fn channel_remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let bot = text_of(args, "bot").ok_or_else(|| bad(BOT_USAGE))?;
        let org = self.org(caller, args)?;
        let broker = self.broker()?;
        let gone = broker
            .change_book(|b| {
                let (gone, kept): (Vec<UseRule>, Vec<UseRule>) = std::mem::take(&mut b.rules)
                    .into_iter()
                    .partition(|r| is_channel(r, &org, bot));
                b.rules = kept;
                b.pending.retain(|p| {
                    !(p.organization == org && p.bot == bot && p.connector == telegram::ID)
                });
                gone
            })
            .map_err(|e| ApiError::internal(e.to_string()))?;
        for rule in &gone {
            broker.stop_entry(Some(&org), Some(bot), &rule.entry);
        }
        Ok(json!({"bot": bot, "organization": org, "kind": telegram::ID, "removed": gone.len()}))
    }

    pub fn poll_channels(&self) -> usize {
        if self.switch.check().is_err() {
            return 0;
        }
        let Ok(broker) = self.broker() else {
            return 0;
        };
        let now = (self.now)();
        let live: Vec<UseRule> = broker
            .read_book()
            .rules
            .into_iter()
            .filter(|r| r.connector == telegram::ID)
            .filter(|r| r.telegram.as_ref().is_some_and(|p| p.active(now)))
            .collect();
        live.iter()
            .filter(|rule| self.poll_one(broker, rule))
            .count()
    }

    fn poll_one(&self, broker: &Broker, rule: &UseRule) -> bool {
        let offset = rule.telegram.as_ref().map_or(0, |p| p.offset);
        let Ok(got) = broker.telegram(rule, Request::Poll { offset }) else {
            return false;
        };
        let Ok(updates) = serde_json::from_value::<Vec<Update>>(got) else {
            return false;
        };
        let mut logged = false;
        for update in updates {
            if self.switch.check().is_err() {
                break;
            }
            let now = (self.now)();
            let stale = update.sent_ms > 0 && now - update.sent_ms > STALE_MS;
            let decided = broker.change_book(|b| {
                let r = b.rules.iter_mut().find(|r| r.id == rule.id)?;
                let decision = r.telegram.as_mut()?.accept(update, now);
                Some((decision, r.clone()))
            });
            let Ok(Some((decision, fresh))) = decided else {
                break;
            };
            match decision {
                Decision::Replay => {}
                Decision::Drop if !logged => {
                    logged = true;
                    self.log_channel(&fresh, "dropped", now);
                }
                Decision::Drop => {}
                Decision::Paired => {
                    self.log_channel(&fresh, "paired", now);
                    if let Some(p) = &fresh.telegram {
                        broker.tell_own(notice(
                            format!("{PAIRED_NOTICE}{}-{}-{now}", fresh.organization, fresh.bot),
                            t::bots::secrets_channel_paired_title(&fresh.bot),
                            t::bots::secrets_channel_paired_detail(&account(p), &fresh.bot),
                            now,
                        ));
                    }
                    let text = t::bots::secrets_channel_connected().to_string();
                    let _ = broker.telegram(&fresh, Request::Text(text));
                }
                Decision::Owner(Event::Text(_) | Event::Document { .. }) if stale => {
                    let text = t::bots::secrets_channel_stale().to_string();
                    let _ = broker.telegram(&fresh, Request::Text(text));
                }
                Decision::Owner(event) => {
                    self.answer(broker, &fresh, event);
                }
            }
        }
        true
    }

    fn log_channel(&self, rule: &UseRule, step: &str, at: i64) {
        if let Ok((home, _)) =
            personal::load(&self.store, &self.data, &rule.organization, &rule.bot)
        {
            let _ = journal::append(
                &home,
                &journal::Step {
                    at,
                    run: telegram::ID.into(),
                    trigger: telegram::ID.into(),
                    step: step.into(),
                    label: String::new(),
                },
            );
        }
    }

    fn answer(&self, broker: &Broker, rule: &UseRule, event: Event) {
        let text = match event {
            Event::Text(text) => text,
            Event::Document { caption, .. } if !caption.trim().is_empty() => {
                let later = t::bots::secrets_channel_file_later().to_string();
                let _ = broker.telegram(rule, Request::Text(later));
                caption
            }
            Event::Forwarded => {
                let text = t::bots::secrets_channel_forwarded().to_string();
                let _ = broker.telegram(rule, Request::Text(text));
                return;
            }
            Event::Review(callback) => {
                let instruction = t::bots::secrets_channel_instruction().to_string();
                let _ = broker.telegram(
                    rule,
                    Request::Review {
                        callback,
                        instruction,
                    },
                );
                return;
            }
            Event::Document { .. } | Event::Unsupported => {
                let text = t::bots::secrets_channel_file_later().to_string();
                let _ = broker.telegram(rule, Request::Text(text));
                return;
            }
        };
        let args = json!({"bot": rule.bot, "organization": rule.organization,
            "text": text, "wait": true});
        let caller = crate::bridge_backend::bridge_caller();
        let since = (self.now)();
        let reply = self
            .call(&caller, ops::BOTS_SAY, &args)
            .ok()
            .and_then(|v| v["turn"]["reply"].as_str().map(str::to_string))
            .filter(|r| !r.trim().is_empty());
        let out = match reply {
            Some(reply) => broker.channel_text(rule, &reply),
            None => t::bots::secrets_channel_turn_failed().to_string(),
        };
        let _ = broker.telegram(rule, Request::Text(out));
        self.send_cards(broker, rule, since);
    }

    fn send_cards(&self, broker: &Broker, rule: &UseRule, since: i64) -> usize {
        let args = json!({"bot": rule.bot, "organization": rule.organization, "pending": true});
        let caller = crate::bridge_backend::bridge_caller();
        let Ok(listed) = self.call(&caller, ops::BOTS_ACTIONS, &args) else {
            return 0;
        };
        let tools = cards_since(&listed, since);
        for tool in &tools {
            let card = Request::Card {
                title: broker.channel_text(rule, &t::bots::secrets_channel_action(&rule.bot, tool)),
                button: t::bots::secrets_channel_review().to_string(),
            };
            let _ = broker.telegram(rule, card);
        }
        tools.len()
    }
}

pub fn cards_since(listed: &Value, since: i64) -> Vec<String> {
    listed["actions"]
        .as_array()
        .map(|all| {
            all.iter()
                .filter(|a| {
                    a["state"] == "pending" && a["at"].as_i64().is_some_and(|at| at >= since)
                })
                .filter_map(|a| a["tool"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "bots_personal_channels_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bots_personal_channels_poll_tests.rs"]
mod poll_tests;
