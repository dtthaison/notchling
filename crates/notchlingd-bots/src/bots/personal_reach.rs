use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notchling_engine::consent::BotChangeAction;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use notchling_locale as t;
use notchling_work::bots::personal::reach::{
    self, check_pin, load_notes, load_pin, notes_path, pin_path, place, save_notes, FellBack,
    Notes, Pin, Place,
};
use notchling_work::bots::personal::routines::RUN_DEADLINE_MS;
use notchling_work::bots::personal::taint::GUARD_UNSAVED;
use notchling_work::bots::personal::turns::{BrainRun, Spawner, TurnRequest};
use notchling_work::bots::personal::BotHome;
use serde_json::{json, Value};

use super::runner::{BotNotice, Notify};
use super::turns::guard::Guard;
use super::PersonalOps;
use crate::bots_ops::Clock;
use crate::bots_ops::{bad, refuse};
use crate::bots_reach::{Homecoming, Reach, FILE_WITHIN, MARKS_UNKNOWN};
use crate::setup_cards::shown;

const PIN_USAGE: &str =
    "bots.pin takes {\"bot\": text, \"node\": text or null, \"organization\": text?}";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_WHERE => Some(OpSpec::AGENT_READ),
        ops::BOTS_PIN => Some(OpSpec::AGENT_ACTS),
        _ => None,
    }
}

pub(super) const TURN_LIMIT: Duration =
    Duration::from_secs(crate::bots_personal_brain::TURN_TIMEOUT_SECS);
pub(super) const ROUTINE_LIMIT: Duration = Duration::from_millis(RUN_DEADLINE_MS as u64);
const SWEEP_RUN: &str = "homecoming";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) struct Remote {
    spawner: Arc<dyn Spawner>,
    stopped: AtomicBool,
}

#[derive(Clone, Default)]
pub(super) struct Remotes(Arc<Mutex<HashMap<PathBuf, Arc<Remote>>>>);

#[cfg(test)]
impl Remotes {
    pub(super) fn count(&self) -> usize {
        lock(&self.0).len()
    }
}

struct Held {
    remotes: Remotes,
    remote: Arc<Remote>,
    home: PathBuf,
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut live = lock(&self.remotes.0);
        if live
            .get(&self.home)
            .is_some_and(|r| Arc::ptr_eq(r, &self.remote))
        {
            live.remove(&self.home);
        }
    }
}

pub(super) struct Placed {
    spawner: Arc<dyn Spawner>,
    coming: Option<Homecoming>,
    remote: Option<Held>,
}

impl Placed {
    fn here(local: Arc<dyn Spawner>) -> Placed {
        Placed {
            spawner: local,
            coming: None,
            remote: None,
        }
    }

    pub(super) fn spawner(&self) -> Arc<dyn Spawner> {
        self.spawner.clone()
    }

    pub(super) fn done(mut self, home: &BotHome, run: &str, now: i64) {
        if let Some(held) = self.remote.take() {
            let stopped = held.remote.stopped.load(Ordering::SeqCst);
            drop(held);
            if stopped {
                return;
            }
        }
        if let Some(coming) = self.coming {
            let _ = coming.bring(home, run, now);
        }
    }
}

const NO_ANSWER: [&str; 2] = ["unreachable", "no_job"];

const NOTICE_REASONS: [&str; 5] = [
    "bots_off",
    "not_member",
    "symlink",
    "too_big",
    MARKS_UNKNOWN,
];

fn refused_detail(reason: &str) -> &'static str {
    match reason {
        "bots_off" => t::bots::assistant_reach_refused_bots_off(),
        "not_member" => t::bots::assistant_reach_refused_not_member(),
        "symlink" => t::bots::assistant_reach_refused_symlink(),
        MARKS_UNKNOWN => t::bots::assistant_reach_refused_marks(),
        _ => t::bots::assistant_reach_refused_too_big(),
    }
}

struct Placing {
    remote: Arc<dyn Spawner>,
    local: Arc<dyn Spawner>,
    notes: PathBuf,
    node: String,
    now: Clock,
    whose: (String, String),
    tell: Option<Notify>,
    guard: Guard,
    here: Option<Vec<String>>,
}

impl Placing {
    fn tell_refused(&self, reason: &str, at: i64) {
        let Some(tell) = self.tell.as_ref() else {
            return;
        };
        if !NOTICE_REASONS.contains(&reason) {
            return;
        }
        let (organization, bot) = &self.whose;
        tell(BotNotice {
            id: format!("bot-reach:{organization}/{bot}:{reason}"),
            title: t::bots::assistant_reach_refused_title(bot, &self.node),
            detail: refused_detail(reason).to_string(),
            at,
        });
    }

    fn note(&self, fell_back: Option<FellBack>) {
        let mut notes = load_notes(&self.notes);
        if notes.fell_back == fell_back {
            return;
        }
        notes.fell_back = fell_back;
        let _ = save_notes(&self.notes, &notes);
    }
}

impl Spawner for Placing {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        let turn = req.guard.turn;
        if turn.is_some_and(|turn| self.guard.leaves(turn, req.resume).is_err()) {
            return Err(GUARD_UNSAVED.to_string());
        }
        let reason = match self.remote.start(req) {
            Ok(run) => {
                self.note(None);
                return Ok(run);
            }
            Err(reason) => reason,
        };
        match turn {
            Some(turn) if NO_ANSWER.contains(&reason.as_str()) => {
                self.guard.is_lost(turn, req.resume);
            }
            Some(turn) => self.guard.is_back(turn, req.resume),
            None => {}
        }
        let here = self.here.as_ref().filter(|_| reason == MARKS_UNKNOWN);
        let made_here = |s: &str| here.is_some_and(|here| here.iter().any(|h| h == s));
        if reason == MARKS_UNKNOWN && req.resume.is_some_and(|s| !made_here(s)) {
            return Err(reason);
        }
        if here.is_none() {
            let at = (self.now)();
            self.tell_refused(&reason, at);
            self.note(Some(FellBack {
                node: self.node.clone(),
                reason,
                at_ms: at,
                turn: turn.map(str::to_string),
            }));
        }
        self.local.start(req)
    }

    fn stop(&self, home: &Path) -> bool {
        let remote = self.remote.stop(home);
        self.local.stop(home) || remote
    }
}

fn pin_refused(reason: &'static str) -> ApiError {
    let text = match reason {
        "this_mac" => "That is this Mac. Unpin the bot to run it here.",
        "not_marked" => "That machine is not marked to run models for bots.",
        _ => "There is no such machine in this organization's cluster.",
    };
    refuse(text, reason)
}

impl PersonalOps {
    pub fn bind_reach(&self, reach: Arc<dyn Reach>) {
        let _ = self.reach.set(reach);
    }

    pub(super) fn place_of(&self, home: &BotHome) -> Place {
        let pin = load_pin(&pin_path(&self.data, home.organization(), home.bot()));
        let members = match (pin.as_ref(), self.reach.get()) {
            (Some(_), Some(reach)) => reach.members(home.organization()),
            _ => Vec::new(),
        };
        place(pin.as_ref(), &members)
    }

    fn made_here(&self, home: &BotHome, fell_back: &FellBack) -> Option<Vec<String>> {
        let first = fell_back.turn.as_ref()?;
        if fell_back.reason != MARKS_UNKNOWN {
            return None;
        }
        let conv = self.conversation(home).ok()?;
        let c = conv.lock().ok()?;
        let chat = c.current((self.now)());
        let from = chat.iter().position(|t| &t.id == first)?;
        let sessions = chat[from..].iter().flat_map(|t| t.session.clone());
        Some(sessions.collect())
    }

    pub(super) fn spawner_for(&self, home: &BotHome, limit: Duration) -> Placed {
        let local = self.spawner();
        let placed = self.place_of(home);
        let notes = notes_path(&self.data, home.organization(), home.bot());
        let Some(reach) = self.reach.get() else {
            return Placed::here(local);
        };
        let Notes {
            owed, fell_back, ..
        } = load_notes(&notes);
        let coming = |node: &str| Homecoming {
            fleet: reach.fleet(),
            data: self.data.clone(),
            node: node.to_string(),
            within: FILE_WITHIN,
            max_gb: None,
        };
        let Some(node) = placed.node else {
            return Placed {
                coming: owed.as_deref().map(coming),
                ..Placed::here(local)
            };
        };
        let here = fell_back.and_then(|fell_back| self.made_here(home, &fell_back));
        let remote = Arc::new(Remote {
            spawner: Arc::new(Placing {
                remote: reach.spawner(home.organization(), &node, limit),
                local,
                notes,
                node: node.clone(),
                now: self.now.clone(),
                whose: (home.organization().to_string(), home.bot().to_string()),
                tell: self.notify.get().cloned(),
                guard: self.guard_of(home),
                here,
            }),
            stopped: AtomicBool::new(false),
        });
        lock(&self.remote.0).insert(home.root().to_path_buf(), remote.clone());
        Placed {
            spawner: remote.spawner.clone(),
            coming: Some(coming(&node)),
            remote: Some(Held {
                remotes: self.remote.clone(),
                remote,
                home: home.root().to_path_buf(),
            }),
        }
    }

    pub(super) fn stop_remote(&self, home: &BotHome) {
        let remote = lock(&self.remote.0).get(home.root()).cloned();
        if let Some(remote) = remote {
            remote.stopped.store(true, Ordering::SeqCst);
            remote.spawner.stop(home.root());
        }
    }

    pub(super) fn reach_notes(&self, home: &BotHome) -> Option<Value> {
        let notes = load_notes(&notes_path(&self.data, home.organization(), home.bot()));
        (!notes.is_empty()).then(|| json!(notes))
    }

    pub fn reach_sweep(&self, now: i64) -> usize {
        if !self.switch.is_on() {
            return 0;
        }
        let Some(reach) = self.reach.get() else {
            return 0;
        };
        let Ok(all) = notchling_work::bots::personal::list(&self.store, &self.data) else {
            return 0;
        };
        let mut brought = 0;
        for (home, _) in &all.bots {
            let notes = load_notes(&notes_path(&self.data, home.organization(), home.bot()));
            let Some(node) = notes.due(now).map(str::to_string) else {
                continue;
            };
            let coming = Homecoming {
                fleet: reach.fleet(),
                data: self.data.clone(),
                node,
                within: FILE_WITHIN,
                max_gb: None,
            };
            if let Ok(got) = coming.bring(home, SWEEP_RUN, now) {
                brought += got.ids.len();
            }
        }
        brought
    }

    pub(super) fn call_reach(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_WHERE => {
                let (home, _) = self.open(caller, args)?;
                Ok(
                    json!({"bot": home.bot(), "organization": home.organization(),
                    "place": self.place_of(&home)}),
                )
            }
            ops::BOTS_PIN => self.pin(caller, args),
            _ => Err(bad("unknown op")),
        }
    }

    fn pin(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let node = match args.get("node") {
            None => return Err(bad(PIN_USAGE)),
            Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|n| !n.is_empty() && n.len() <= 128)
                    .ok_or_else(|| bad(PIN_USAGE))?,
            ),
        };
        let path = pin_path(&self.data, home.organization(), home.bot());
        let Some(node) = node else {
            reach::save_pin(&path, None).map_err(|e| ApiError::internal(e.to_string()))?;
            return Ok(json!({"bot": home.bot(), "pinned": null, "place": self.place_of(&home)}));
        };
        let members = self
            .reach
            .get()
            .map(|r| r.members(home.organization()))
            .unwrap_or_default();
        check_pin(node, &members).map_err(pin_refused)?;
        if caller.tier != Tier::App {
            self.switch.check()?;
            let apply = json!({"op": ops::BOTS_PIN, "args": {
                "bot": home.bot(), "organization": home.organization(), "node": node}});
            let row = self.card(
                caller,
                args,
                BotChangeAction::MachinePin,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                node,
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}));
        }
        let pin = Pin {
            node: node.to_string(),
            set_ms: (self.now)(),
        };
        reach::save_pin(&path, Some(&pin)).map_err(|e| ApiError::internal(e.to_string()))?;
        Ok(json!({"bot": home.bot(), "pinned": node, "place": self.place_of(&home)}))
    }
}
