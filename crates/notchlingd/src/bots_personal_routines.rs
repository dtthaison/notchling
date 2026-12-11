use notchling_engine::bots::personal::digest;
use notchling_engine::bots::personal::episodes::{Episode, Episodes};
use notchling_engine::bots::personal::journal;
use notchling_engine::bots::personal::reminders::{self, Reminder, ReminderError, Reminders};
use notchling_engine::bots::personal::routines::{self, Clock};
use notchling_engine::bots::personal::{self as personal, BotHome};
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use serde_json::{json, Value};

use super::PersonalOps;
use crate::bots_ops::{bad, text_of};
use crate::setup_cards::shown;
use notchling_engine::consent::BotChangeAction;
use notchling_locale as t;

const ADD_USAGE: &str =
    "bots.reminder.add takes {\"bot\": text, \"text\": text, \"at\": ms since 1970, \"organization\": text?}";
const CANCEL_USAGE: &str =
    "bots.reminder.cancel takes {\"bot\": text, \"id\": text, \"organization\": text?}";
const SET_USAGE: &str =
    "bots.routine.set takes {\"bot\": text, \"id\": routine id, \"on\": bool, \"organization\": text?}";
const DIGEST_USAGE: &str =
    "bots.digest takes {\"bot\": text, \"day\": \"YYYY-MM-DD\"?, \"organization\": text?}";
const EPISODE_USAGE: &str =
    "bots.memory.episode.get takes {\"bot\": text, \"id\": text, \"organization\": text?}";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_ROUTINES
        | ops::BOTS_DIGEST
        | ops::BOTS_REMINDERS
        | ops::BOTS_MEMORY_EPISODES
        | ops::BOTS_MEMORY_EPISODE_GET => Some(OpSpec::AGENT_READ),
        ops::BOTS_REMINDER_ADD
        | ops::BOTS_REMINDER_CANCEL
        | ops::BOTS_ROUTINE_SET
        | ops::BOTS_MEMORY_EPISODE_FORGET => Some(OpSpec::AGENT_ACTS),
        _ => super::recall_ops::spec(op),
    }
}

fn reminder_refused(e: &ReminderError) -> ApiError {
    match e {
        ReminderError::Io(m) => ApiError::internal(m.clone()),
        ReminderError::Empty | ReminderError::TooLong => bad(ADD_USAGE).with_reason(e.code()),
        ReminderError::NotFound => {
            bad(t::bots::assistant_reminder_not_found()).with_reason(e.code())
        }
        ReminderError::Past => bad(t::bots::assistant_reminder_past()).with_reason(e.code()),
        ReminderError::TooFar => bad(t::bots::assistant_reminder_too_far()).with_reason(e.code()),
        ReminderError::Full => bad(&t::bots::assistant_reminder_full(
            reminders::MAX_PENDING as i64,
        ))
        .with_reason(e.code()),
    }
}

fn reminder_value(r: &Reminder) -> Value {
    json!({
        "id": r.id,
        "text": r.text,
        "at": r.at,
        "created": r.created,
        "posted": r.posted,
        "cancelled": r.cancelled,
    })
}

fn episode_value(e: &Episode, whole: bool) -> Value {
    let mut v = json!({
        "id": e.id,
        "source": e.source,
        "when": e.when,
        "ended": e.ended,
        "turns": e.turns,
        "marks": e.marks,
        "pinned": e.pinned,
    });
    if whole {
        v["summary"] = json!(e.summary);
    } else {
        v["title"] = json!(e.summary.lines().next().unwrap_or_default());
    }
    v
}

impl PersonalOps {
    pub(super) fn call_routines(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_ROUTINES => self.routines(caller, args),
            ops::BOTS_DIGEST => self.digest(caller, args),
            ops::BOTS_ROUTINE_SET => self.routine_set(caller, args),
            ops::BOTS_REMINDERS => self.reminders(caller, args),
            ops::BOTS_REMINDER_ADD => self.reminder_add(caller, args),
            ops::BOTS_REMINDER_CANCEL => self.reminder_cancel(caller, args),
            ops::BOTS_MEMORY_EPISODES => self.episodes(caller, args),
            ops::BOTS_MEMORY_EPISODE_GET => self.episode_get(caller, args),
            ops::BOTS_MEMORY_EPISODE_FORGET => self.episode_forget(caller, args),
            _ => self.call_recall(caller, op, args),
        }
    }

    fn reminders_of(&self, home: &BotHome) -> Reminders {
        Reminders::open(reminders::path(&self.data, home.organization(), home.bot()))
    }

    fn routines(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, st) = self.open(caller, args)?;
        let def = personal::definition(&home).map_err(|e| super::refused(&e))?;
        let now = (self.now)();
        let on = routines::read_on(&routines::on_path(
            &self.data,
            home.organization(),
            home.bot(),
        ));
        let log = routines::read_log(&routines::log_path(
            &self.data,
            home.organization(),
            home.bot(),
        ));
        let mut rows = Vec::new();
        let mut pairs = Vec::new();
        for r in &def.routines {
            let clock = Clock {
                on: !st.paused && on.contains(&r.id),
                since: st.installed_at,
                last_fired: routines::last_fired(&log, &r.id),
                running: routines::running(&log, &r.id),
            };
            let next = routines::window(r, clock, now).map(|(s, _)| s + routines::AWAKE_LEAD_MS);
            rows.push(json!({
                "id": r.id,
                "cron": r.cron,
                "tz": r.tz,
                "on": clock.on,
                "staleAfterMs": r.stale_after_ms,
                "lastFired": clock.last_fired,
                "running": clock.running,
                "next": next,
            }));
            pairs.push((r.clone(), clock));
        }
        Ok(json!({
            "bot": home.bot(),
            "routines": rows,
            "wantsAwake": routines::wants_awake(&pairs, now),
            "nextReminder": self.reminders_of(&home).next_at(),
        }))
    }

    fn routine_set(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(SET_USAGE))?;
        let on = args
            .get("on")
            .and_then(Value::as_bool)
            .ok_or_else(|| bad(SET_USAGE))?;
        let def = personal::definition(&home).map_err(|e| super::refused(&e))?;
        if !def.routines.iter().any(|r| r.id == id) {
            return Err(
                bad("This bot has no routine with that id.").with_reason("routine_not_found")
            );
        }
        if on && caller.tier != Tier::App {
            let apply = json!({"op": ops::BOTS_ROUTINE_SET, "args": {
                "bot": home.bot(), "organization": home.organization(), "id": id, "on": true}});
            let row = self.card(
                caller,
                args,
                BotChangeAction::RoutineOn,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                id,
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}));
        }
        let path = routines::on_path(&self.data, home.organization(), home.bot());
        let ids = routines::set_on(&path, id, on).map_err(|e| ApiError::internal(e.to_string()))?;
        Ok(json!({"bot": home.bot(), "id": id, "on": on, "routinesOn": ids}))
    }

    fn digest(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let day = match text_of(args, "day") {
            Some(d) if journal::valid_day(d) => d.to_string(),
            Some(_) => return Err(bad(DIGEST_USAGE).with_reason("bad_day")),
            None => journal::day_of((self.now)()),
        };
        let d = digest::of_day(&home, &day);
        let worth = d.worth_a_notice();
        let mut v = serde_json::to_value(d).map_err(|e| ApiError::internal(e.to_string()))?;
        v["worthANotice"] = json!(worth);
        Ok(v)
    }

    fn reminders(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let store = self.reminders_of(&home);
        let rows: Vec<Value> = store.rows().iter().map(reminder_value).collect();
        Ok(json!({"bot": home.bot(), "reminders": rows}))
    }

    fn reminder_add(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let text = text_of(args, "text").ok_or_else(|| bad(ADD_USAGE))?;
        let at = args
            .get("at")
            .and_then(Value::as_i64)
            .ok_or_else(|| bad(ADD_USAGE))?;
        let mut store = self.reminders_of(&home);
        let row = store
            .add(text, at, (self.now)())
            .map_err(|e| reminder_refused(&e))?;
        Ok(json!({"bot": home.bot(), "reminder": reminder_value(&row)}))
    }

    fn reminder_cancel(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(CANCEL_USAGE))?;
        let mut store = self.reminders_of(&home);
        let row = store
            .cancel(id, (self.now)())
            .map_err(|e| reminder_refused(&e))?;
        Ok(json!({"bot": home.bot(), "reminder": reminder_value(&row)}))
    }

    fn episodes(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let since = args.get("since").and_then(Value::as_i64);
        let rows: Vec<Value> = Episodes::new(&home)
            .since(since)
            .iter()
            .map(|e| episode_value(e, false))
            .collect();
        Ok(json!({"bot": home.bot(), "episodes": rows}))
    }

    fn episode_forget(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(EPISODE_USAGE))?;
        let store = Episodes::new(&home);
        let ep = store.get(id).ok_or_else(|| {
            bad("This bot has no episode with that id.").with_reason("episode_not_found")
        })?;
        if caller.tier != Tier::App {
            let apply = json!({"op": ops::BOTS_MEMORY_EPISODE_FORGET, "args": {
                "bot": home.bot(), "organization": home.organization(), "id": id}});
            let title: String = ep
                .summary
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or(id)
                .chars()
                .take(120)
                .collect();
            let row = self.card(
                caller,
                args,
                BotChangeAction::ForgetEpisode,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                &title,
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}));
        }
        let mut forgotten = 0;
        if let Some(first) = ep.source.strip_prefix("chat:") {
            let conv = self.conversation(&home)?;
            let mut c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
            forgotten = c
                .forget_turns(first, ep.turns)
                .map_err(|e| super::turn_refused(&e))?;
        }
        store
            .forget(id)
            .map_err(|e| ApiError::internal(format!("{e:?}")))?;
        self.forget_recall(&home, id, &ep.source);
        Ok(json!({"bot": home.bot(), "id": id, "turnsForgotten": forgotten}))
    }

    fn episode_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(EPISODE_USAGE))?;
        let ep = Episodes::new(&home).get(id).ok_or_else(|| {
            bad("This bot has no episode with that id.").with_reason("episode_not_found")
        })?;
        Ok(json!({"bot": home.bot(), "episode": episode_value(&ep, true)}))
    }
}
