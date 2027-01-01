use std::sync::Arc;

use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec, Tier};
use notchling_work::bots::personal::action_ledger::{
    self as ledger, grants_path, ledger_path, Answer, Grants, Ledger, NoConnector, Proposal, Sender,
};
use notchling_work::bots::personal::actions::State;
use notchling_work::bots::personal::actions::{
    family_of, wants_judge, Action, ActionError, Class, Grant, Initiator, Payload, Verdict, DAY_MS,
};
use notchling_work::bots::personal::journal::{self, Step};
use notchling_work::bots::personal::taint::RunMarks;
use notchling_work::bots::personal::{self as personal, BotHome, PersonalError};
use serde_json::{json, Value};

use super::given_ops::{noted, with_marks};
use super::{refused, PersonalOps};
use crate::bots_ops::{bad, text_of};

pub type Judge = Arc<dyn Fn(&Action) -> Option<Verdict> + Send + Sync>;

const PROPOSE_USAGE: &str = "bots.action.propose takes {\"bot\": text, \"run\": text, \"tool\": text, \"class\": text, \"target\": text, \"payload\": {\"kind\": \"mail\"|\"table\"|\"text\", ...}, \"plan\": text (for send, destroy, spend), \"chat\": text?, \"tainted\": bool?, \"private\": bool?, \"writer\": model?, \"organization\": text?}";
const DECIDE_USAGE: &str = "bots.action.decide takes {\"bot\": text, \"id\": action id, \"answer\": \"allow_once\"|\"allow_chat\"|\"always\"|\"edit\"|\"deny\"|\"retry\", \"expectedSha256\": the payloadSha256 you read (every allow and retry), \"payload\": {..} for edit (body or text only), \"target\": pattern and \"days\": 1-14 for always, \"organization\": text?}";
const REVOKE_USAGE: &str =
    "bots.action.grant.revoke takes {\"bot\": text, \"id\": grant id, \"organization\": text?}";
const MAX_RUN_CHARS: usize = 128;
pub const ACTION_NOTICE: &str = "bot-action:";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_ACTIONS => Some(OpSpec::AGENT_READ),
        ops::BOTS_ACTION_PROPOSE | ops::BOTS_ACTION_GRANT_REVOKE => Some(OpSpec::AGENT_ACTS),
        ops::BOTS_ACTION_DECIDE => Some(OpSpec::APP),
        _ => None,
    }
}

fn action_refused(e: &ActionError) -> ApiError {
    use notchling_locale::bots as words;
    let text = match e {
        ActionError::Io(m) => return ApiError::internal(m.clone()),
        ActionError::Unknown => words::assistant_action_error_unknown().to_string(),
        ActionError::NotOpen => words::assistant_action_error_not_open().to_string(),
        ActionError::PlanNeeded => words::assistant_action_error_plan().to_string(),
        ActionError::Unreadable => words::assistant_action_error_unreadable().to_string(),
        ActionError::Stale => words::assistant_action_error_stale().to_string(),
        ActionError::Expired => words::assistant_action_error_expired().to_string(),
        _ => words::assistant_action_error_other(e.code()),
    };
    bad(&text).with_reason(e.code())
}

fn id_of(prefix: &str, seed: &str, now: i64) -> String {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let h = sha256_hex(format!("{seed}:{now}:{n}").as_bytes());
    format!("{prefix}-{}", &h[..16])
}

fn summary(p: &Payload) -> Value {
    match p {
        Payload::Mail { to, cc, .. } => {
            json!({"kind": "mail", "recipients": to.len() + cc.len()})
        }
        Payload::Table { columns, rows } => {
            json!({"kind": "table", "columns": columns.len(), "rows": rows.len()})
        }
        Payload::Text { text } => json!({"kind": "text", "chars": text.chars().count()}),
    }
}

pub(super) fn action_json(a: &Action, owner: bool) -> Value {
    let mut v = json!({
        "id": a.id,
        "run": a.run,
        "tool": a.tool,
        "class": a.class.as_str(),
        "state": a.state.as_str(),
        "initiator": a.initiator.as_str(),
        "tainted": a.tainted,
        "private": a.private,
        "level": if a.level == notchling_work::bots::personal::actions::Level::Watch { "watch" } else { "act" },
        "payloadSha256": a.payload_sha256,
        "summary": summary(&a.payload),
        "judged": a.judged,
        "at": a.at,
    });
    let put = |v: &mut Value, k: &str, x: Value| {
        if let Some(o) = v.as_object_mut() {
            o.insert(k.to_string(), x);
        }
    };
    if !a.why.is_empty() {
        put(&mut v, "why", json!(a.why));
    }
    if let Some(e) = a.expires {
        put(&mut v, "expires", json!(e));
    }
    if let Some(g) = &a.grant {
        put(&mut v, "grant", json!(g));
    }
    if let Some(d) = a.decided_at {
        put(&mut v, "decidedAt", json!(d));
        put(&mut v, "answer", json!(a.answer));
    }
    if let Some(verdict) = &a.verdict {
        put(
            &mut v,
            "verdict",
            json!({"judge": verdict.judge, "family": verdict.family, "issues": verdict.issues}),
        );
    }
    if owner {
        put(&mut v, "target", json!(a.target));
        put(&mut v, "payload", json!(a.payload));
        put(&mut v, "plan", json!(a.plan));
        if let Some(c) = &a.chat {
            put(&mut v, "chat", json!(c));
        }
        if let Some(verdict) = &a.verdict {
            put(&mut v, "verdictNotes", json!(verdict.notes));
        }
    }
    v
}

fn grant_json(g: &Grant) -> Value {
    json!({"id": g.id, "tool": g.tool, "class": g.class.as_str(), "target": g.target,
        "until": g.until, "at": g.at, "chat": g.chat})
}

impl PersonalOps {
    pub fn bind_sender(&self, sender: Arc<dyn Sender>) {
        let _ = self.sender.set(sender);
    }

    pub fn bind_judge(&self, judge: Judge) {
        let _ = self.judge.set(judge);
    }

    fn floor(&self, tool: &str) -> Class {
        let found = crate::bots_action_sender::split_tool(tool).and_then(|(c, t)| {
            let broker = self.broker.get()?;
            Some(Class::of_tool(broker.connector(c)?.class(t)))
        });
        found.unwrap_or(Class::Send)
    }

    fn marks(&self, home: &BotHome) -> RunMarks {
        let running = self
            .broker
            .get()
            .map(|b| b.turn_of(home.organization(), home.bot()));
        match running {
            Some(Some(turn)) => turn.marks,
            Some(None) => self.chat_marks(home),
            None => RunMarks::default(),
        }
    }

    fn chat_marks(&self, home: &BotHome) -> RunMarks {
        let Ok(conv) = self.conversation(home) else {
            return RunMarks::GUARDED;
        };
        let keys = conv.lock().map(|c| c.current_keys((self.now)()));
        keys.map_or(RunMarks::GUARDED, |keys| self.guard_of(home).of(&keys))
    }

    fn send_outside(
        &self,
        home: &BotHome,
        sender: &Arc<dyn Sender>,
        a: Action,
    ) -> Result<Action, ApiError> {
        let result = sender.send(&a);
        let lock = self.lock_of(home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let (mut l, _) = self.stores(home)?;
        ledger::finish(&mut l, a, result, (self.now)()).map_err(|e| action_refused(&e))
    }

    fn sender(&self, home: &BotHome) -> Arc<dyn Sender> {
        if let Some(s) = self.sender.get() {
            return s.clone();
        }
        match self.broker.get() {
            Some(broker) => Arc::new(crate::bots_action_sender::BrokerSender {
                broker: broker.clone(),
                organization: home.organization().to_string(),
                bot: home.bot().to_string(),
            }),
            None => Arc::new(NoConnector),
        }
    }

    pub(super) fn call_actions(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_ACTIONS => self.actions_list(caller, args),
            ops::BOTS_ACTION_PROPOSE => self.action_propose(caller, args),
            ops::BOTS_ACTION_DECIDE => self.action_decide(caller, args),
            ops::BOTS_ACTION_GRANT_REVOKE => self.grant_revoke(caller, args),
            _ => Err(bad("unknown op")),
        }
    }

    fn stores(&self, home: &BotHome) -> Result<(Ledger, Grants), ApiError> {
        let l = Ledger::open(ledger_path(&self.data, home.organization(), home.bot()))
            .map_err(|e| action_refused(&e))?;
        let g = Grants::open(grants_path(&self.data, home.organization(), home.bot()))
            .map_err(|e| action_refused(&e))?;
        Ok((l, g))
    }

    fn journal_step(&self, home: &BotHome, a: &Action, step: &str) {
        let _ = journal::append(
            home,
            &Step {
                at: (self.now)(),
                run: a.run.clone(),
                trigger: a.initiator.as_str().to_string(),
                step: format!("action {step}"),
                label: format!("{} {}", a.class.as_str(), a.tool),
            },
        );
    }

    fn actions_list(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let owner = caller.tier == Tier::App;
        let pending = args.get("pending").and_then(Value::as_bool) == Some(true);
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let (l, g) = self.stores(&home)?;
        let now = (self.now)();
        let actions: Vec<Value> = l
            .current()
            .into_iter()
            .rev()
            .map(|a| as_seen(a, now))
            .filter(|a| !pending || a.state.open() || lost(a))
            .take(200)
            .map(|a| with_marks(caller, action_json(&a, owner), a.marks()))
            .collect();
        let grants: Vec<Value> = g
            .live(now)
            .iter()
            .map(|g| with_marks(caller, grant_json(g), noted(g.marks.as_deref())))
            .collect();
        Ok(json!({"bot": home.bot(), "actions": actions, "grants": grants}))
    }

    fn action_propose(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, st) = self.open(caller, args)?;
        if st.paused {
            return Err(refused(&PersonalError::Paused));
        }
        self.switch.check()?;
        let run = text_of(args, "run")
            .filter(|r| !r.is_empty() && r.chars().count() <= MAX_RUN_CHARS)
            .ok_or_else(|| bad(PROPOSE_USAGE))?;
        let tool = text_of(args, "tool").ok_or_else(|| bad(PROPOSE_USAGE))?;
        let target = text_of(args, "target").ok_or_else(|| bad(PROPOSE_USAGE))?;
        let class = Class::parse(text_of(args, "class").unwrap_or("send"));
        let payload: Payload = args
            .get("payload")
            .cloned()
            .and_then(|p| serde_json::from_value(p).ok())
            .ok_or_else(|| action_refused(&ActionError::Unreadable))?;
        let initiator = if caller.tier == Tier::App {
            match text_of(args, "initiator") {
                Some(i) => Initiator::parse(i).ok_or_else(|| bad(PROPOSE_USAGE))?,
                None => Initiator::Owner,
            }
        } else {
            Initiator::Agent
        };
        let flag = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(false);
        let writer = RunMarks::from_marks(&self.written_with(caller, &home));
        let marks = self.marks(&home).and(writer);
        let now = (self.now)();
        let p = Proposal {
            id: id_of(
                "act",
                &format!("{}/{}/{run}", home.organization(), home.bot()),
                now,
            ),
            run: run.to_string(),
            tool: tool.to_string(),
            class,
            target: target.to_string(),
            payload,
            initiator,
            tainted: marks.tainted || flag("tainted"),
            private: marks.private || flag("private"),
            chat: text_of(args, "chat").map(str::to_string),
            plan: text_of(args, "plan").unwrap_or("").to_string(),
            writer: text_of(args, "writer").unwrap_or("").to_string(),
            installed_at: st.installed_at,
            floor: self.floor(tool),
        };
        let sender = self.sender(&home);
        let begun = {
            let lock = self.lock_of(&home)?;
            let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
            let (mut l, g) = self.stores(&home)?;
            ledger::propose_begin(&mut l, &g, p, now).map_err(|e| action_refused(&e))?
        };
        let replayed = begun.replayed;
        let mut action = if begun.send {
            self.send_outside(&home, &sender, begun.action)?
        } else {
            begun.action
        };
        if !replayed && wants_judge(&action) && !action.private && !action.tainted {
            let verdict = self
                .judge
                .get()
                .and_then(|j| j(&action))
                .filter(|v| different_family(&action.writer, &v.family));
            let lock = self.lock_of(&home)?;
            let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
            let (mut l, _) = self.stores(&home)?;
            action = l
                .judged(&action.id, verdict, now)
                .map_err(|e| action_refused(&e))?;
        }
        if !replayed {
            self.journal_step(&home, &action, action.state.as_str());
            if action.state.as_str() == "pending" {
                self.tell(super::runner::BotNotice {
                    id: format!(
                        "{ACTION_NOTICE}{}/{}:{}",
                        home.organization(),
                        home.bot(),
                        action.id
                    ),
                    title: notchling_locale::bots::assistant_action_notice_title(
                        home.bot(),
                        &action.tool,
                    ),
                    detail: notchling_locale::bots::assistant_action_notice_detail().to_string(),
                    at: now,
                });
            }
        }
        Ok(json!({"action": action_json(&action, caller.tier == Tier::App), "replayed": replayed}))
    }

    fn action_decide(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier != Tier::App {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                notchling_locale::bots::assistant_action_error_owner(),
            )
            .with_reason("user_only"));
        }
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(DECIDE_USAGE))?;
        let seen = text_of(args, "expectedSha256").map(str::to_string);
        let now = (self.now)();
        let answer = match text_of(args, "answer").unwrap_or("") {
            "allow_once" => Answer::AllowOnce,
            "retry" => Answer::Retry,
            "allow_chat" => Answer::AllowChat,
            "deny" => Answer::Deny,
            "edit" => Answer::Edit {
                payload: args
                    .get("payload")
                    .cloned()
                    .and_then(|p| serde_json::from_value(p).ok())
                    .ok_or_else(|| action_refused(&ActionError::Unreadable))?,
            },
            "always" => {
                let target = text_of(args, "target").ok_or_else(|| bad(DECIDE_USAGE))?;
                let days = args
                    .get("days")
                    .and_then(Value::as_i64)
                    .filter(|d| (1..=14).contains(d))
                    .ok_or_else(|| bad(DECIDE_USAGE))?;
                Answer::Always {
                    target: target.to_string(),
                    until: now.saturating_add(days * DAY_MS),
                }
            }
            _ => return Err(bad(DECIDE_USAGE)),
        };
        let sender = self.sender(&home);
        let mut decided = {
            let lock = self.lock_of(&home)?;
            let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
            let (mut l, mut g) = self.stores(&home)?;
            for a in l.expire(now).map_err(|e| action_refused(&e))? {
                self.journal_step(&home, &a, "timed_out");
            }
            let grant_id = id_of("grant", id, now);
            ledger::decide_begin(&mut l, &mut g, id, answer, seen.as_deref(), &grant_id, now)
                .map_err(|e| action_refused(&e))?
        };
        if decided.send {
            decided.action = self.send_outside(&home, &sender, decided.action)?;
        }
        self.journal_step(&home, &decided.action, decided.action.state.as_str());
        let mut paused = false;
        if decided.pause {
            let lock = self.lock_of(&home)?;
            let held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
            let mut st = personal::load(&self.store, &self.data, home.organization(), home.bot())
                .map_err(|e| refused(&e))?
                .1;
            personal::set_paused(&self.store, &home, &mut st, true).map_err(|e| refused(&e))?;
            drop(held);
            let _ = self.stop_active(&home);
            paused = true;
        }
        Ok(json!({
            "action": action_json(&decided.action, true),
            "grant": decided.grant.as_ref().map(grant_json),
            "paused": paused,
        }))
    }

    fn grant_revoke(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(REVOKE_USAGE))?;
        let lock = self.lock_of(&home)?;
        let _held = lock.lock().map_err(|_| ApiError::internal("lock"))?;
        let (_, mut g) = self.stores(&home)?;
        let gone = g.revoke(id).map_err(|e| action_refused(&e))?;
        Ok(json!({"revoked": gone.as_ref().map(grant_json)}))
    }

    pub fn recover_actions(&self, now: i64) -> usize {
        let Ok(all) = personal::list(&self.store, &self.data) else {
            return 0;
        };
        let mut n = 0;
        for (home, _) in &all.bots {
            let stuck = {
                let Ok(lock) = self.lock_of(home) else {
                    continue;
                };
                let Ok(_held) = lock.lock() else {
                    continue;
                };
                let Ok((mut l, _)) = self.stores(home) else {
                    continue;
                };
                l.recover(now).unwrap_or_default()
            };
            for a in stuck {
                self.journal_step(home, &a, "unknown");
                self.tell(super::runner::BotNotice {
                    id: format!(
                        "{ACTION_NOTICE}{}/{}:{}",
                        home.organization(),
                        home.bot(),
                        a.id
                    ),
                    title: notchling_locale::bots::assistant_action_unknown_title(
                        home.bot(),
                        &a.tool,
                    ),
                    detail: notchling_locale::bots::assistant_action_unknown_detail().to_string(),
                    at: now,
                });
                n += 1;
            }
        }
        n
    }

    pub fn actions_sweep(&self, now: i64) -> usize {
        let Ok(all) = personal::list(&self.store, &self.data) else {
            return 0;
        };
        let mut n = 0;
        for (home, _) in &all.bots {
            let Ok(lock) = self.lock_of(home) else {
                continue;
            };
            let Ok(_held) = lock.lock() else {
                continue;
            };
            let Ok((mut l, _)) = self.stores(home) else {
                continue;
            };
            for a in l.expire(now).unwrap_or_default() {
                self.journal_step(home, &a, "timed_out");
                n += 1;
            }
        }
        n
    }
}

pub struct ActionSweep(pub Arc<PersonalOps>);

impl crate::bots_loop::Sweep for ActionSweep {
    fn sweep(&self, now_ms: i64) {
        let _ = self.0.actions_sweep(now_ms);
    }
}

fn lost(a: &Action) -> bool {
    a.state == State::Failed
}

fn as_seen(mut a: Action, now: i64) -> Action {
    if a.state == State::Pending && a.expires.is_some_and(|e| e <= now) {
        a.state = State::Draft;
        a.why = "timed_out".into();
        a.expires = None;
    }
    a
}

fn different_family(writer: &str, judge_family: &str) -> bool {
    !judge_family.is_empty() && family_of(writer) != Some(judge_family)
}
