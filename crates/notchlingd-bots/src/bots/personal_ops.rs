use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::{BotChangeAction, Consent, BOT_CHANGE};
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec, Tier};
use notchling_work::bots::personal::brain::{Choice, Hold};
use notchling_work::bots::personal::episodes::Episodes;
use notchling_work::bots::personal::memory::{Core, MemError, Memory, Source, Written};
use notchling_work::bots::personal::soul::{ASSISTANT_DEF, ASSISTANT_SOUL};
use notchling_work::bots::personal::turns::{
    conversation_path, Conversation, NoBrain, Spawner, Turn, TurnError,
};
use notchling_work::bots::personal::{self as personal, BotHome, Install, PersonalError};
use notchling_work::bots::BotStore;
use serde_json::{json, Value};

use crate::bots_asks::{apply_card, KEY_REUSED};
use crate::bots_ops::{bad, refuse, text_of, Clock};
use crate::cited::Cited;
use crate::consent_ops::{options, ConsentOps};
use crate::op_group::OpGroup;
use crate::setup_cards::shown;
use crate::switches::SwitchFlag;

const SAY_USAGE: &str =
    "bots.say takes {\"bot\": text, \"text\": text, \"organization\": text?, \"wait\": bool?}";
const BOT_USAGE: &str = "this op takes {\"bot\": text, \"organization\": text?}";
const SOUL_USAGE: &str = "bots.soul.apply takes {\"bot\": text, \"text\": text?, \"to\": number?, \"organization\": text?}";
const MAX_SAY_CHARS: usize = 20_000;
const DAY_MS: i64 = 86_400_000;
pub const CARDS_PER_DAY: u32 = 20;
const AGENT_SAY_CHARS: usize = 4_000;
const NEEDS_OWNER: &str = "This needs the owner's approval in Notchling.";

pub type Who = Arc<dyn Fn(&Caller) -> Option<String> + Send + Sync>;

pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

pub type Pooled = (Vec<Choice>, Vec<Hold>);
pub type Pool = Arc<dyn Fn(&str, i64) -> Result<Pooled, String> + Send + Sync>;

pub type HoldSink = Arc<dyn Fn(&str, Option<i64>) + Send + Sync>;

pub type Killer = Arc<dyn Fn(&std::path::Path) -> bool + Send + Sync>;

type Shared = Arc<Mutex<Conversation>>;

pub struct PersonalOps {
    data: PathBuf,
    store: Arc<BotStore>,
    switch: Arc<SwitchFlag>,
    now: Clock,
    spawn: Spawn,
    spawner: OnceLock<Arc<dyn Spawner>>,
    pool: OnceLock<Pool>,
    holds: OnceLock<HoldSink>,
    killer: OnceLock<Killer>,
    who: OnceLock<Who>,
    consent: OnceLock<Arc<ConsentOps>>,
    conversations: Mutex<HashMap<String, Shared>>,
    locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    quotas: Mutex<HashMap<String, u32>>,
    reserved: Mutex<Vec<String>>,
    unreconciled: Mutex<Option<String>>,
    sweep_errors: Mutex<Vec<String>>,
    skill_home: OnceLock<PathBuf>,
    notify: OnceLock<runner::Notify>,
    closer: OnceLock<runner::Close>,
    fetched: OnceLock<runner::Fetched>,
    sender: OnceLock<Arc<dyn notchling_work::bots::personal::action_ledger::Sender>>,
    judge: OnceLock<actions_ops::Judge>,
    broker: OnceLock<Arc<crate::bots_broker::Broker>>,
    reach: OnceLock<Arc<dyn crate::bots_reach::Reach>>,
    remote: reach_ops::Remotes,
    recall_state: recall_ops::RecallState,
}

fn refused(e: &PersonalError) -> ApiError {
    let code = e.code();
    match e {
        PersonalError::NotInstalled => bad("There is no such bot.").with_reason(code),
        PersonalError::Io(m) => ApiError::internal(m.clone()),
        PersonalError::Changed => ApiError::new(
            ErrorCode::Forbidden,
            "This bot's files changed outside Notchling.",
        )
        .with_reason(code),
        PersonalError::HomeExists => {
            bad("This bot's folder already exists. Install again with adopt to keep it as it is.")
                .with_reason(code)
        }
        PersonalError::HomeInvalid { file, check } => bad(&format!(
            "This bot's folder can't be kept: {file} fails the check {check}."
        ))
        .with_reason(code),
        PersonalError::Paused => {
            ApiError::new(ErrorCode::Forbidden, "This bot is paused.").with_reason(code)
        }
        _ => bad(&format!("That is not possible: {code}.")).with_reason(code),
    }
}

fn turn_refused(e: &TurnError) -> ApiError {
    match e {
        TurnError::Io(m) => ApiError::internal(m.clone()),
        TurnError::Busy => ApiError::new(ErrorCode::Forbidden, "This bot is still answering.")
            .with_reason(e.code()),
        _ => bad(&format!("That is not possible: {}.", e.code())).with_reason(e.code()),
    }
}

pub use actions_ops::{ActionSweep, Judge, ACTION_NOTICE};
pub use media_ops::{turn_json, MediaSweep};

fn bot_json(home: &BotHome, st: &personal::BotState) -> Value {
    let soul = personal::current_soul(home).ok();
    json!({
        "bot": home.bot(),
        "organization": home.organization(),
        "paused": st.paused,
        "soulVersion": st.soul_version(),
        "name": soul.as_ref().map(|s| s.name.clone()),
        "role": soul.as_ref().map(|s| s.role.clone()),
        "colour": soul.as_ref().map(|s| s.colour.clone()),
        "avatar": soul.as_ref().and_then(|s| s.avatar.clone()),
    })
}

impl PersonalOps {
    pub fn new(
        data: PathBuf,
        store: Arc<BotStore>,
        switch: Arc<SwitchFlag>,
        now: Clock,
        spawn: Spawn,
    ) -> Arc<PersonalOps> {
        Arc::new(PersonalOps {
            data,
            store,
            switch,
            now,
            spawn,
            spawner: OnceLock::new(),
            pool: OnceLock::new(),
            holds: OnceLock::new(),
            killer: OnceLock::new(),
            who: OnceLock::new(),
            consent: OnceLock::new(),
            conversations: Mutex::new(HashMap::new()),
            locks: Mutex::new(HashMap::new()),
            quotas: Mutex::new(HashMap::new()),
            reserved: Mutex::new(Vec::new()),
            unreconciled: Mutex::new(None),
            sweep_errors: Mutex::new(Vec::new()),
            skill_home: OnceLock::new(),
            notify: OnceLock::new(),
            closer: OnceLock::new(),
            fetched: OnceLock::new(),
            broker: OnceLock::new(),
            reach: OnceLock::new(),
            remote: reach_ops::Remotes::default(),
            recall_state: recall_ops::RecallState::default(),
            sender: OnceLock::new(),
            judge: OnceLock::new(),
        })
    }

    pub fn bind_spawner(&self, spawner: Arc<dyn Spawner>) {
        let _ = self.spawner.set(spawner);
    }

    pub fn bind_pool(&self, pool: Pool) {
        let _ = self.pool.set(pool);
    }

    pub fn bind_killer(&self, killer: Killer) {
        let _ = self.killer.set(killer);
    }

    pub fn bind_holds(&self, holds: HoldSink) {
        let _ = self.holds.set(holds);
    }

    pub fn bind_who(&self, who: Who) {
        let _ = self.who.set(who);
    }

    pub fn bind_consent(&self, consent: Arc<ConsentOps>) {
        let _ = self.consent.set(consent);
    }

    fn consent(&self) -> Result<&Arc<ConsentOps>, ApiError> {
        self.consent
            .get()
            .ok_or_else(|| refuse(NEEDS_OWNER, "needs_consent"))
    }

    fn lock_of(&self, home: &BotHome) -> Result<Arc<Mutex<()>>, ApiError> {
        self.lock_named(home.organization(), home.bot())
    }

    fn lock_named(&self, organization: &str, bot: &str) -> Result<Arc<Mutex<()>>, ApiError> {
        let key = format!("{organization}/{bot}");
        let mut map = self.locks.lock().map_err(|_| ApiError::internal("lock"))?;
        Ok(map.entry(key).or_default().clone())
    }

    fn take_quota(&self, session: &str, action: BotChangeAction) -> Result<(), ApiError> {
        let today = format!(":{}", (self.now)().div_euclid(DAY_MS));
        let mut q = self.quotas.lock().map_err(|_| ApiError::internal("lock"))?;
        q.retain(|k, _| k.ends_with(&today));
        let n = q.entry(format!("{session}:{action:?}{today}")).or_insert(0);
        if *n >= CARDS_PER_DAY {
            return Err(
                refuse("That is enough requests to this bot for today.", "cap")
                    .with_field("capPerDay", json!(CARDS_PER_DAY)),
            );
        }
        *n += 1;
        Ok(())
    }

    fn request_of(action: BotChangeAction, stable: &Value) -> Value {
        let digest = sha256_hex(stable.to_string().as_bytes());
        json!({"op": stable["op"], "action": action, "digest": digest})
    }

    fn prior(
        &self,
        caller: &Caller,
        args: &Value,
        request: &Value,
    ) -> Result<Option<Consent>, ApiError> {
        let (_, _, key) = options(args);
        let Some(key) = key.filter(|k| !k.is_empty()) else {
            return Ok(None);
        };
        match self.consent()?.earlier(caller, BOT_CHANGE, &key)? {
            Some(first) if &first.request == request => Ok(Some(first)),
            Some(_) => Err(bad(KEY_REUSED).with_reason("key_reused")),
            None => Ok(None),
        }
    }

    fn sweep(&self, mem: &mut Memory) -> Result<(), ApiError> {
        let Some(consent) = self.consent.get() else {
            return Ok(());
        };
        let failed: Mutex<Option<ApiError>> = Mutex::new(None);
        let kept = mem.sweep_staged(|card| match consent.find_row(card) {
            Ok(row) => row.is_some_and(|row| !row.state.closed()),
            Err(e) => {
                if let Ok(mut slot) = failed.lock() {
                    slot.get_or_insert(e);
                }
                true
            }
        });
        if let Some(e) = failed.into_inner().ok().flatten() {
            return Err(e);
        }
        kept.map_err(|e| mem_refused(&e))?;
        Ok(())
    }

    pub fn set_reserved(&self, names: Vec<String>) {
        if let Ok(mut r) = self.reserved.lock() {
            *r = names;
        }
    }

    fn reserved(&self) -> Vec<String> {
        self.reserved.lock().map(|r| r.clone()).unwrap_or_default()
    }

    fn spawner(&self) -> Arc<dyn Spawner> {
        self.spawner
            .get()
            .cloned()
            .unwrap_or_else(|| Arc::new(NoBrain))
    }

    fn org(&self, caller: &Caller, args: &Value) -> Result<String, ApiError> {
        let named = text_of(args, "organization").map(personal::canonical_org);
        if caller.tier == Tier::App {
            return Ok(named.unwrap_or_else(|| PERSONAL_ID.to_string()));
        }
        let own = match (self.who.get(), self.consent.get()) {
            (Some(w), _) => w(caller),
            (None, Some(c)) => c.who(caller).organization,
            (None, None) => None,
        };
        let own = own.filter(|o| !o.is_empty()).ok_or_else(|| {
            refuse(
                "Notchling does not know this session's organization.",
                "no_organization",
            )
        })?;
        match named {
            Some(n) if n != own => Err(refused(&PersonalError::NotInstalled)),
            _ => Ok(own),
        }
    }

    fn open(
        &self,
        caller: &Caller,
        args: &Value,
    ) -> Result<(BotHome, personal::BotState), ApiError> {
        let bot = text_of(args, "bot").ok_or_else(|| bad(BOT_USAGE))?;
        let org = self.org(caller, args)?;
        personal::load(&self.store, &self.data, &org, bot).map_err(|e| refused(&e))
    }

    fn conversation(&self, home: &BotHome) -> Result<Shared, ApiError> {
        let key = format!("{}/{}", home.organization(), home.bot());
        let mut map = self
            .conversations
            .lock()
            .map_err(|_| ApiError::internal("lock"))?;
        if let Some(c) = map.get(&key) {
            return Ok(c.clone());
        }
        let c = Conversation::open(conversation_path(&self.data, home), (self.now)())
            .map_err(|e| turn_refused(&e))?;
        let shared = Arc::new(Mutex::new(c));
        map.insert(key, shared.clone());
        Ok(shared)
    }

    fn sweep_staging(&self) {
        let errors = personal::sweep_staging(&self.data, std::time::SystemTime::now()).errors;
        if let Ok(mut slot) = self.sweep_errors.lock() {
            *slot = errors;
        }
    }

    pub fn reconcile(&self) -> Result<usize, ApiError> {
        let done = self.reconcile_all();
        if let Ok(mut slot) = self.unreconciled.lock() {
            *slot = done.as_ref().err().map(|e| e.message.clone());
        }
        done
    }

    fn reconcile_all(&self) -> Result<usize, ApiError> {
        self.sweep_staging();
        let all = personal::list(&self.store, &self.data).map_err(|e| refused(&e))?;
        let mut n = 0;
        for (home, _) in all.bots {
            let c = self.conversation(&home)?;
            let c = c.lock().map_err(|_| ApiError::internal("lock"))?;
            n += c
                .turns()
                .iter()
                .filter(|t| t.reason.as_deref() == Some("restart"))
                .count();
        }
        Ok(n)
    }

    fn working(&self, home: &BotHome) -> bool {
        self.conversation(home)
            .is_ok_and(|c| c.lock().is_ok_and(|c| c.running().is_some()))
    }

    fn list(&self, caller: &Caller) -> Result<Value, ApiError> {
        let all = personal::list(&self.store, &self.data).map_err(|e| refused(&e))?;
        let own = match caller.tier {
            Tier::App => None,
            _ => Some(self.org(caller, &Value::Null)?),
        };
        let bots: Vec<Value> = all
            .bots
            .iter()
            .filter(|(h, _)| own.as_deref().is_none_or(|o| o == h.organization()))
            .map(|(h, s)| {
                let mut row = bot_json(h, s);
                row["working"] = json!(self.working(h));
                row["place"] = json!(self.place_of(h));
                if let Some(notes) = self.reach_notes(h) {
                    row["reach"] = notes;
                }
                row
            })
            .collect();
        let broken: Vec<Value> = all
            .broken
            .iter()
            .filter(|b| own.as_deref().is_none_or(|o| o == b.organization))
            .map(
                |b| json!({"organization": b.organization, "bot": b.bot, "reason": b.error.code()}),
            )
            .collect();
        let mut out = json!({"bots": bots, "broken": broken, "on": self.switch.is_on()});
        if caller.tier == Tier::App {
            if let Some(why) = self.unreconciled.lock().ok().and_then(|s| s.clone()) {
                out["reconcileError"] = json!(why);
            }
            let swept = self
                .sweep_errors
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default();
            if !swept.is_empty() {
                out["sweepErrors"] = json!(swept);
            }
        }
        Ok(out)
    }

    fn install(&self, args: &Value) -> Result<Value, ApiError> {
        let template = text_of(args, "template").unwrap_or("assistant");
        if template != "assistant" {
            return Err(
                bad("bots.personal.install takes {\"template\": \"assistant\"}")
                    .with_reason("no_template"),
            );
        }
        let reserved = self.reserved();
        let def =
            personal::def::parse(ASSISTANT_DEF).map_err(|e| refused(&PersonalError::Def(e)))?;
        let target = personal::home_for(&self.data, &def.organization, &def.name)
            .map_err(|e| refused(&e))?;
        let lock = self.lock_of(&target)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        self.sweep_staging();
        let (home, st, adopted) = personal::install(
            &self.store,
            &self.data,
            &Install {
                definition: ASSISTANT_DEF,
                soul: ASSISTANT_SOUL,
                by: "owner",
                now: (self.now)(),
                reserved: &reserved,
                adopt: args.get("adopt").and_then(Value::as_bool).unwrap_or(false),
            },
        )
        .map_err(|e| refused(&e))?;
        Ok(json!({"bot": bot_json(&home, &st), "grants": [], "triggersOn": 0, "adopted": adopted}))
    }

    fn remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let bot = text_of(args, "bot").ok_or_else(|| bad(BOT_USAGE))?;
        if caller.tier != Tier::App {
            let org = self.org(caller, args)?;
            personal::check_broken(&self.store, &self.data, &org, bot).map_err(|e| refused(&e))?;
            let apply = json!({"op": ops::BOTS_PERSONAL_REMOVE, "args": {
                "bot": bot, "organization": org}});
            let row = self.card(
                caller,
                args,
                BotChangeAction::Remove,
                (&org, bot),
                apply.clone(),
                apply,
                bot,
            )?;
            return Ok(shown(self.consent()?, &row));
        }
        let org = self.org(caller, args)?;
        let lock = self.lock_named(&org, bot)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        personal::remove_broken(&self.store, &self.data, &org, bot).map_err(|e| refused(&e))?;
        self.forget_secrets(&org, bot);
        Ok(json!({"removed": true, "bot": bot, "organization": org}))
    }

    fn say(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.switch.check()?;
        let text = text_of(args, "text").ok_or_else(|| bad(SAY_USAGE))?;
        if text.chars().count() > MAX_SAY_CHARS {
            return Err(bad("That message is too long.").with_reason("too_long"));
        }
        let (home, _) = self.open(caller, args)?;
        if caller.tier != Tier::App {
            if text.chars().count() > AGENT_SAY_CHARS {
                return Err(bad("That message is too long.").with_reason("too_long"));
            }
            let apply = json!({"op": ops::BOTS_SAY, "args": {
                "bot": home.bot(), "organization": home.organization(), "text": text}});
            let row = self.card(
                caller,
                args,
                BotChangeAction::Say,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                text,
            )?;
            return Ok(shown(self.consent()?, &row));
        }
        let media = self.said_media(&home, args)?;
        let initiator = text_of(args, "cardId").map(|_| "agent");
        let pooled = {
            let (home, st) =
                personal::load(&self.store, &self.data, home.organization(), home.bot())
                    .map_err(|e| refused(&e))?;
            let def = personal::definition(&home).map_err(|e| refused(&e))?;
            let (model, effort) = pick_of(&def);
            personal::check_run(&home, &st, &model, &effort).map_err(|e| refused(&e))?;
            self.pool_for(&def, (self.now)())?
        };
        let lock = self.lock_of(&home)?;
        let held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let (home, st) = personal::load(&self.store, &self.data, home.organization(), home.bot())
            .map_err(|e| refused(&e))?;
        let def = personal::definition(&home).map_err(|e| refused(&e))?;
        let (model, effort) = pick_of(&def);
        let pins = personal::check_run(&home, &st, &model, &effort).map_err(|e| refused(&e))?;
        self.memory_of(&home)?
            .reconcile()
            .map_err(|e| mem_refused(&e))?;
        let conv = self.conversation(&home)?;
        let now = (self.now)();
        let id = format!("t{now}-{}", st.soul_version());
        let (turn, spare) = {
            let mut c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
            let day = now - now.rem_euclid(DAY_MS);
            if c.counted_since(day) >= def.caps.chat_turns_per_day as usize {
                return Err(ApiError::new(
                    ErrorCode::Forbidden,
                    "This bot reached its turns for today.",
                )
                .with_reason("cap_chat_turns"));
            }
            let id = if c.get(&id).is_some() {
                format!("{id}-{}", c.turns().len())
            } else {
                id
            };
            let last = c.moved_brain(now).map(str::to_string);
            let picked = self.brain_for(&def, pooled.as_ref(), last.as_deref(), now)?;
            let t = c
                .begin_as(&id, text, &pins, now, initiator)
                .map_err(|e| turn_refused(&e))?;
            let t = match picked.first {
                Some((choice, moved)) => c
                    .set_brain(&t.id, &choice, turns::moved_of(&moved))
                    .map_err(|e| turn_refused(&e))?,
                None => t,
            };
            (t, picked.spare)
        };
        let turn = self.with_media(&home, &conv, turn, &media)?;
        drop(held);
        let turn = self.auto_recall(&home, &conv, turn);
        let placed = self.spawner_for(&home, reach_ops::TURN_LIMIT);
        let spawner = placed.spawner();
        let clock = self.now.clone();
        let guard = self.guard_of(&home);
        let job_turn = turn.clone();
        let job_conv = conv.clone();
        let sink = self.holds.get().cloned();
        let fetched = self.fetched.get().cloned();
        let job = move || {
            let marks = |t: &[Turn]| runner::marks_of(fetched.as_ref(), &home, t);
            turns::drive(
                &job_conv,
                spawner.as_ref(),
                (&home, &guard),
                (&job_turn, &spare),
                &clock,
                &marks,
            );
            turns::report_hold(&job_conv, &job_turn.id, sink.as_ref());
            placed.done(&home, &job_turn.id, clock());
        };
        if args.get("wait").and_then(Value::as_bool) == Some(true) {
            job();
            let c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
            let done = c.get(&turn.id).cloned().unwrap_or(turn);
            return Ok(json!({"turn": turn_json(&done)}));
        }
        (self.spawn)(Box::new(job));
        Ok(json!({"turn": turn_json(&turn)}))
    }

    fn turns(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let conv = self.conversation(&home)?;
        let c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .min(500) as usize;
        let all = c.turns();
        let from = all.len().saturating_sub(limit);
        let turns: Vec<Value> = all[from..].iter().map(turn_json).collect();
        let current = c.current((self.now)()).first().map(|t| t.id.clone());
        Ok(json!({"turns": turns, "currentFrom": current}))
    }

    fn new_chat(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let conv = self.conversation(&home)?;
        let mut c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
        let now = (self.now)();
        c.new_chat(now).map_err(|e| turn_refused(&e))?;
        let made = Episodes::new(&home)
            .record_ended(
                &c,
                &|t: &[Turn]| runner::marks_of(self.fetched.get(), &home, t),
                now,
            )
            .map(|v| v.len())
            .unwrap_or(0);
        Ok(json!({"ok": true, "episodes": made}))
    }

    fn stop_active(&self, home: &BotHome) -> Result<Option<Turn>, ApiError> {
        let conv = self.conversation(home)?;
        let mut c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
        let Some(id) = c.running().map(|t| t.id.clone()) else {
            return Ok(None);
        };
        let stopped = c.stop(&id, (self.now)()).map_err(|e| turn_refused(&e))?;
        drop(c);
        let _ = self.killer.get().map(|kill| kill(home.root()));
        self.stop_remote(home);
        self.runs_killed(home);
        Ok(Some(stopped))
    }

    fn stop(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let stopped = self.stop_active(&home)?;
        Ok(json!({"stopped": stopped.as_ref().map(turn_json)}))
    }

    fn pause(&self, caller: &Caller, args: &Value, paused: bool) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let st = {
            let lock = self.lock_of(&home)?;
            let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
            let mut st = personal::load(&self.store, &self.data, home.organization(), home.bot())
                .map_err(|e| refused(&e))?
                .1;
            personal::set_paused(&self.store, &home, &mut st, paused).map_err(|e| refused(&e))?;
            st
        };
        let stopped = if paused {
            self.stop_active(&home)?
        } else {
            None
        };
        Ok(json!({"bot": bot_json(&home, &st), "stopped": stopped.as_ref().map(turn_json)}))
    }

    fn soul_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, st) = self.open(caller, args)?;
        let want = args
            .get("version")
            .and_then(Value::as_u64)
            .map(|n| n as u32);
        let v = match want {
            Some(n) => st.version(n),
            None => st.soul.last(),
        }
        .ok_or_else(|| refused(&PersonalError::NoVersion))?;
        Ok(
            json!({"bot": home.bot(), "version": v.n, "sha256": v.sha256, "text": v.text, "at": v.at}),
        )
    }

    fn soul_history(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, st) = self.open(caller, args)?;
        let versions: Vec<Value> = st
            .soul
            .iter()
            .rev()
            .map(|v| json!({"version": v.n, "sha256": v.sha256, "by": v.by, "at": v.at}))
            .collect();
        Ok(json!({"bot": home.bot(), "current": st.soul_version(), "versions": versions}))
    }

    fn soul_apply(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let (home, mut st) =
            personal::load(&self.store, &self.data, home.organization(), home.bot())
                .map_err(|e| refused(&e))?;
        more::check_base(args, &st)?;
        let now = (self.now)();
        let n = match (
            text_of(args, "text"),
            args.get("to").and_then(Value::as_u64),
        ) {
            (Some(text), None) => {
                let reserved = self.reserved();
                personal::apply_soul(&self.store, &home, &mut st, text, "owner", now, &reserved)
            }
            (None, Some(to)) => {
                personal::revert_soul(&self.store, &home, &mut st, to as u32, "owner", now)
            }
            _ => return Err(bad(SOUL_USAGE)),
        }
        .map_err(|e| refused(&e))?;
        Ok(json!({"bot": home.bot(), "version": n}))
    }

    fn memory_of(&self, home: &BotHome) -> Result<Memory, ApiError> {
        let def = personal::definition(home).map_err(|e| refused(&e))?;
        Memory::open(&self.data, home, def.memory).map_err(|e| mem_refused(&e))
    }

    fn memory_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let mut mem = self.memory_of(&home)?;
        self.sweep(&mut mem)?;
        let foreign = mem.reconcile().map_err(|e| mem_refused(&e))?;
        let entries: Vec<Value> = mem
            .store
            .entries
            .iter()
            .map(
                |e| json!({"id": e.id, "core": e.core, "text": e.text, "from": e.from, "at": e.at}),
            )
            .collect();
        let staged: Vec<Value> = mem
            .store
            .staged
            .iter()
            .map(
                |e| json!({"id": e.id, "core": e.core, "text": e.text, "from": e.from, "at": e.at}),
            )
            .collect();
        Ok(json!({"bot": home.bot(), "entries": entries, "staged": staged, "foreign": foreign}))
    }

    fn memory_write(&self, caller: &Caller, args: &Value, owner: bool) -> Result<Value, ApiError> {
        if !owner {
            self.switch.check()?;
        }
        let (home, _) = self.open(caller, args)?;
        let agent = caller.tier != Tier::App;
        let lock = self.lock_of(&home)?;
        if agent {
            self.consent()?;
            let text = text_of(args, "text").ok_or_else(|| bad(MEMORY_USAGE))?;
            let core = text_of(args, "core").unwrap_or("memory");
            let stable = json!({"op": ops::BOTS_MEMORY_PROPOSE, "bot": home.bot(),
                "organization": home.organization(), "text": text, "core": core});
            let request = Self::request_of(BotChangeAction::Remember, &stable);
            if let Some(first) = self.prior(caller, args, &request)? {
                let staged = first.change["apply"]["args"]["approve"].clone();
                let card = shown(self.consent()?, &first);
                return Ok(json!({"applied": false, "staged": staged, "card": card}));
            }
            let entry = {
                let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
                let mut mem = self.memory_of(&home)?;
                self.sweep(&mut mem)?;
                match self.write_of(&mut mem, args, false)? {
                    Written::Staged { entry } => entry,
                    Written::Applied { .. } => return Err(ApiError::internal("not staged")),
                }
            };
            let apply = json!({"op": ops::BOTS_MEMORY_APPLY, "args": {
                "bot": home.bot(), "organization": home.organization(), "approve": entry}});
            let opened = self.card(
                caller,
                args,
                BotChangeAction::Remember,
                (home.organization(), home.bot()),
                stable,
                apply,
                text,
            );
            let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
            let mut mem = self.memory_of(&home)?;
            return match opened {
                Ok(row) => {
                    mem.set_card(&entry, &row.id).map_err(|e| mem_refused(&e))?;
                    let card = shown(self.consent()?, &row);
                    Ok(json!({"applied": false, "staged": entry, "card": card}))
                }
                Err(e) => {
                    mem.drop_staged(&entry).map_err(|e| mem_refused(&e))?;
                    Err(e)
                }
            };
        }
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let mut mem = self.memory_of(&home)?;
        self.sweep(&mut mem)?;
        let written = match (owner, text_of(args, "approve")) {
            (true, Some(entry)) => mem
                .approve(entry, (self.now)())
                .map_err(|e| mem_refused(&e))?,
            _ => self.write_of(&mut mem, args, owner)?,
        };
        Ok(match written {
            Written::Applied {
                entry,
                change,
                redacted,
            } => {
                json!({"applied": true, "entry": entry, "change": change, "redacted": redacted})
            }
            Written::Staged { entry } => json!({"applied": false, "staged": entry}),
        })
    }

    fn write_of(&self, mem: &mut Memory, args: &Value, owner: bool) -> Result<Written, ApiError> {
        let text = text_of(args, "text").ok_or_else(|| bad(MEMORY_USAGE))?;
        let core = match text_of(args, "core").unwrap_or("memory") {
            "user" => Core::User,
            "memory" => Core::Memory,
            _ => return Err(bad(MEMORY_USAGE)),
        };
        let tainted = args
            .get("tainted")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let from = if owner { Source::Owner } else { Source::Bot };
        mem.write(core, text, from, tainted || !owner, (self.now)())
            .map_err(|e| mem_refused(&e))
    }

    fn memory_undo(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let mut mem = self.memory_of(&home)?;
        let now = (self.now)();
        if args.get("clearForeign").and_then(Value::as_bool) == Some(true) {
            let n = mem.clear_foreign().map_err(|e| mem_refused(&e))?;
            return Ok(json!({"cleared": n}));
        }
        if let Some(entry) = text_of(args, "drop") {
            let dropped = mem.drop_staged(entry).map_err(|e| mem_refused(&e))?;
            return Ok(json!({"dropped": dropped}));
        }
        let change = match (text_of(args, "change"), text_of(args, "forget")) {
            (Some(c), None) => mem.undo(c, now),
            (None, Some(e)) => mem.forget(e, now),
            _ => return Err(bad(UNDO_USAGE)),
        }
        .map_err(|e| mem_refused(&e))?;
        Ok(json!({"change": change}))
    }
}

const MEMORY_USAGE: &str = "takes {\"bot\": text, \"text\": text, \"core\": \"user\"|\"memory\"?, \"tainted\": bool?} or, from the app, {\"bot\": text, \"approve\": entry}";
const UNDO_USAGE: &str = "bots.memory.undo takes {\"bot\": text, \"change\": id}, {\"bot\": text, \"forget\": entry}, {\"bot\": text, \"drop\": staged entry} or {\"bot\": text, \"clearForeign\": true}";

fn mem_refused(e: &MemError) -> ApiError {
    match e {
        MemError::Io(m) => ApiError::internal(m.clone()),
        _ => bad(&format!("That is not possible: {}.", e.code())).with_reason(e.code()),
    }
}

fn pick_of(def: &personal::def::Definition) -> (String, String) {
    let tools: Vec<String> = def
        .brain
        .tools
        .iter()
        .map(|t| format!("{}:{}", t.name, t.accounts.join("+")))
        .collect();
    (
        tools.join(","),
        format!("{}/{}", def.brain.role, def.brain.routine_role),
    )
}

impl OpGroup for PersonalOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::BOTS_PERSONAL_LIST
            | ops::BOTS_TURNS
            | ops::BOTS_SOUL_GET
            | ops::BOTS_SOUL_HISTORY
            | ops::BOTS_MEMORY_GET => Some(OpSpec::AGENT_READ),
            ops::BOTS_SAY
            | ops::BOTS_CHAT_NEW
            | ops::BOTS_PERSONAL_STOP
            | ops::BOTS_PERSONAL_PAUSE
            | ops::BOTS_PERSONAL_REMOVE
            | ops::BOTS_MEMORY_PROPOSE => Some(OpSpec::AGENT_ACTS),
            ops::BOTS_PERSONAL_INSTALL
            | ops::BOTS_PERSONAL_RESUME
            | ops::BOTS_SOUL_APPLY
            | ops::BOTS_MEMORY_APPLY
            | ops::BOTS_MEMORY_UNDO => Some(OpSpec::APP),
            _ => actions_ops::spec(op)
                .or_else(|| channels_ops::spec(op))
                .or_else(|| more::spec(op)),
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        let out = match op {
            ops::BOTS_PERSONAL_LIST => self.list(caller),
            ops::BOTS_PERSONAL_INSTALL => self.install(args),
            ops::BOTS_SAY => self.say(caller, args),
            ops::BOTS_TURNS => self.turns(caller, args),
            ops::BOTS_CHAT_NEW => self.new_chat(caller, args),
            ops::BOTS_PERSONAL_STOP => self.stop(caller, args),
            ops::BOTS_PERSONAL_REMOVE => self.remove(caller, args),
            ops::BOTS_PERSONAL_PAUSE => self.pause(caller, args, true),
            ops::BOTS_PERSONAL_RESUME => self.pause(caller, args, false),
            ops::BOTS_SOUL_GET => self.soul_get(caller, args),
            ops::BOTS_SOUL_HISTORY => self.soul_history(caller, args),
            ops::BOTS_SOUL_APPLY => self.soul_apply(caller, args),
            ops::BOTS_MEMORY_GET => self.memory_get(caller, args),
            ops::BOTS_MEMORY_PROPOSE => self.memory_write(caller, args, false),
            ops::BOTS_MEMORY_APPLY => self.memory_write(caller, args, true),
            ops::BOTS_MEMORY_UNDO => self.memory_undo(caller, args),
            op if actions_ops::spec(op).is_some() => self.call_actions(caller, op, args),
            op if channels_ops::spec(op).is_some() => self.call_channels(caller, op, args),
            _ => self.call_more(caller, op, args),
        }?;
        Ok(if caller.tier == Tier::App {
            out
        } else {
            more::masked(out)
        })
    }
}

impl Cited for PersonalOps {
    fn claims(&self, op: &str, args: &Value) -> bool {
        (op == ops::BOTS_SAY
            || op == ops::BOTS_MEMORY_APPLY
            || op == ops::BOTS_PERSONAL_REMOVE
            || op == ops::BOTS_SKILL_INSTALL
            || op == ops::BOTS_SKILL_REMOVE
            || op == ops::BOTS_SOUL_APPLY
            || op == ops::BOTS_PERSONAL_INSTALL
            || op == ops::BOTS_ROUTINE_SET
            || op == ops::BOTS_MEMORY_EPISODE_FORGET
            || op == ops::BOTS_SECRET_SHARE
            || op == ops::BOTS_CHANNEL_ADD
            || op == ops::BOTS_CHANNEL_PAIR
            || op == ops::BOTS_MEMORY_FORGET
            || op == ops::BOTS_MEMORY_NOTES_SET
            || op == ops::BOTS_MEDIA_REMOVE
            || op == ops::BOTS_PAGE_REMOVE
            || op == ops::BOTS_PAGE_PUBLISH
            || op == ops::BOTS_MEDIA_PIN
            || op == ops::BOTS_PIN)
            && args.get("consentId").is_some_and(|id| !id.is_null())
    }

    fn apply(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
        run: &dyn Fn(&Value) -> Result<Value, ApiError>,
    ) -> Result<Value, ApiError> {
        apply_card(self.consent()?, caller, op, args, run)
    }
}

#[path = "personal_actions.rs"]
mod actions_ops;
#[path = "personal_channels.rs"]
pub mod channels_ops;
#[path = "personal_media.rs"]
mod media_ops;
pub(crate) use media_ops::with_media_lock;
#[path = "personal_more.rs"]
mod more;
#[path = "personal_publish.rs"]
mod publish_ops;
#[path = "personal_reach.rs"]
mod reach_ops;
#[path = "personal_recall.rs"]
mod recall_ops;
#[path = "personal_routines.rs"]
mod routines_ops;

#[path = "personal_runner.rs"]
pub mod runner;

#[path = "personal_turns.rs"]
mod turns;

#[path = "personal_secrets.rs"]
mod secrets_ops;

#[cfg(test)]
#[path = "personal_ops_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "personal_chat_tests.rs"]
mod chat_tests;
