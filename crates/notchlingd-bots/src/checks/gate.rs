use crate::acting_ops::Room;
use crate::checks_asks::setup_noted::Busy;
use crate::checks_asks::setup_pending::PendingGate;
use crate::checks_gate_run::{post, GateBoard, Runs, Tree, Waited};
use crate::checks_ops::{folder_path, project_path, ChecksOps};
pub use crate::checks_project::project_of;
use crate::checks_projects::project_root;
use crate::checks_turn_end::set_feedback;
use crate::inbox_ops::{InboxOps, Responder};
use notchling_engine::bridge::model::SessionGate;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_local_api::{topics, ApiError, Caller, ClientKind, ErrorCode};
use notchling_locale as t;
use notchling_work::checks::gate::{
    only_timed_out, GateBook, GateSettings, OnTimeout, Outcome, PassReason, ProjectGate,
    RETRIES_RANGE,
};
use notchling_work::checks::runner::RunResult;
use notchling_work::checks::saved::SavedStore;
use notchling_work::checks::turn_gate_judge::modes;
use notchling_work::checks::warm::WarmStore;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[path = "cargo_lane.rs"]
pub(crate) mod cargo_lane;
#[path = "cargo_queue.rs"]
pub mod cargo_queue;
#[path = "saved.rs"]
pub(crate) mod saved;
use saved::Turn;

pub const GATE_SET: &str = "fast";
pub const GATE_WAIT: Duration = Duration::from_secs(60);
pub const MAX_CARDS: usize = 64;
pub const MAX_UP: usize = 32;
pub const CARD_PREFIX: &str = "checks-gate:";
const CARD_DAYS_MS: i64 = 7 * 86_400_000;

pub type Peer = Arc<dyn Fn(u32, &str) -> bool + Send + Sync>;
pub type Flag = Arc<dyn Fn() -> bool + Send + Sync>;

#[derive(Clone)]
pub struct GateLink {
    pub acting: Flag,
    pub peer: Peer,
}

#[derive(Default)]
pub struct Gate {
    pub(crate) settings: Option<GateSettings>,
    pub(crate) book: Arc<Mutex<GateBook>>,
    pub(crate) link: OnceLock<GateLink>,
    pub(crate) inbox: OnceLock<Arc<InboxOps>>,
    pub(crate) claude_settings: OnceLock<PathBuf>,
    pub(crate) cards: Mutex<Vec<Value>>,
    pub(crate) last: Mutex<Vec<Value>>,
    pub(crate) runs: Runs,
    pub(crate) tree: OnceLock<Tree>,
    pub(crate) board: OnceLock<GateBoard>,
    pub(crate) room: OnceLock<Arc<dyn Room>>,
    pub(crate) feed: OnceLock<crate::checks_turn_end::Feed>,
    pub(crate) turn_tokens: OnceLock<crate::checks_turn_end::TurnTokens>,
    pub(crate) idle: OnceLock<crate::checks_turn_end::Idle>,
    pub(crate) feed_wait: OnceLock<Duration>,
    pub(crate) fed: Arc<Mutex<std::collections::HashSet<String>>>,
    pub(crate) feeding: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) saved: Option<SavedStore>,
    blocked: Mutex<std::collections::HashMap<String, (String, i64)>>,
    pub(crate) warm: Option<WarmStore>,
    pub(crate) warm_trees: Mutex<std::collections::HashMap<String, String>>,
    hook: Mutex<()>,
    pub(crate) install_hook: OnceLock<crate::checks_asks::setup::Installer>,
    pub(crate) setup_runner: OnceLock<crate::checks_asks::setup::SetupRunner>,
    pub(crate) pending: Option<crate::checks_asks::setup_pending::PendingGates>,
    pub(crate) busy: OnceLock<Flag>,
    pub(crate) lane: cargo_queue::Lane,
    pub(crate) limit: OnceLock<cargo_lane::Limit>,
    pub(crate) alive: OnceLock<cargo_lane::Alive>,
}

impl Gate {
    pub fn new(data_dir: Option<&Path>) -> Gate {
        Gate {
            settings: data_dir.map(GateSettings::new),
            saved: data_dir.map(SavedStore::new),
            warm: data_dir.map(WarmStore::new),
            pending: data_dir.map(crate::checks_asks::setup_pending::PendingGates::new),
            ..Gate::default()
        }
    }

    pub(crate) fn settings(&self) -> Result<&GateSettings, ApiError> {
        self.settings
            .as_ref()
            .ok_or_else(|| ApiError::internal("checks has no data folder"))
    }

    fn push(list: &Mutex<Vec<Value>>, row: Value, cap: usize) {
        let mut rows = list.lock().unwrap_or_else(|e| e.into_inner());
        rows.push(row);
        if rows.len() > cap {
            let cut = rows.len() - cap;
            rows.drain(..cut);
        }
    }
}

fn lock_rows(rows: &Mutex<Vec<Value>>) -> std::sync::MutexGuard<'_, Vec<Value>> {
    rows.lock().unwrap_or_else(|e| e.into_inner())
}

struct PauseSession {
    book: Arc<Mutex<GateBook>>,
    session: String,
}

impl Responder for PauseSession {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        match action {
            ActionId::Stop => {
                self.book
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pause(&self.session, true);
                true
            }
            ActionId::Done => true,
            _ => false,
        }
    }
}

pub fn card_item(id: &str, session: &str, project: &str, detail: &str, created_ms: i64) -> Item {
    let name = Path::new(project)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(project);
    Item {
        id: id.to_string(),
        kind: Kind::ActionFailed,
        title: t::inbox::checks_gate_title(name),
        detail: detail.to_string(),
        source: Source {
            node: None,
            session: Some(session.to_string()),
            job: None,
        },
        created_ms,
        expires_ms: Some(created_ms + CARD_DAYS_MS),
        actions: vec![
            Action {
                id: ActionId::Stop,
                label: t::inbox::checks_gate_pause().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Done,
                label: t::inbox::checks_gate_dismiss().to_string(),
                primary: false,
            },
        ],
        state: State::Open,
        ..Default::default()
    }
}

fn pass_fields(why: PassReason) -> Value {
    match why {
        PassReason::MachineBusy => {
            json!({"why": why.as_str(), "note": t::inbox::checks_gate_machine_busy()})
        }
        _ => json!({"why": why.as_str()}),
    }
}

fn pass_of(fields: &Value) -> Value {
    let mut gate = json!({"verdict": "pass"});
    if let (Some(gate), Some(fields)) = (gate.as_object_mut(), fields.as_object()) {
        gate.extend(fields.clone());
    }
    json!({ "gate": gate })
}

fn pass(why: PassReason) -> Value {
    pass_of(&pass_fields(why))
}

fn reason_of(error: &ApiError) -> Option<String> {
    error
        .data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn pass_for_error(error: &ApiError) -> PassReason {
    match (error.code, reason_of(error).as_deref()) {
        (_, Some("hash_changed")) => PassReason::HashChanged,
        (ErrorCode::NeedsApproval, _) => PassReason::NotApproved,
        (_, Some("no_sandbox")) => PassReason::NoSandbox,
        (_, Some("busy")) => PassReason::Busy,
        _ => PassReason::NoConfig,
    }
}

impl ChecksOps {
    pub fn link_gate(&self, link: GateLink) {
        let _ = self.gate.link.set(link);
    }

    pub fn link_busy(&self, busy: Flag) {
        let _ = self.gate.busy.set(busy);
    }

    pub fn link_inbox(&self, inbox: Arc<InboxOps>) {
        let _ = self.gate.inbox.set(inbox);
    }

    pub fn link_claude_settings(&self, path: PathBuf) {
        let _ = self.gate.claude_settings.set(path);
    }

    pub fn link_install_hook(&self, install: crate::checks_asks::setup::Installer) {
        let _ = self.gate.install_hook.set(install);
    }

    pub fn link_setup_runner(&self, runner: crate::checks_asks::setup::SetupRunner) {
        let _ = self.gate.setup_runner.set(runner);
    }

    pub(crate) fn hook_held(&self) -> std::sync::MutexGuard<'_, ()> {
        self.gate.hook.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn gate_slot(&self) -> Option<bool> {
        self.slot()
    }

    pub(crate) fn gate_hook_used(&self) -> bool {
        self.gate
            .claude_settings
            .get()
            .is_some_and(|path| path.parent().is_some_and(Path::is_dir))
    }

    pub(crate) fn hook_missing(&self) -> bool {
        self.gate_hook_used() && self.gate_slot() == Some(false)
    }

    pub(crate) fn with_hook_shown<T>(
        &self,
        root: &Path,
        hook_named: bool,
        act: impl FnOnce() -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let held = self.hook_held();
        if hook_named || !self.hook_missing() {
            return act();
        }
        drop(held);
        self.offer_again(root);
        let why = notchling_locale::settings::checks_gate_hook_unshown();
        Err(ApiError::bad_request(why).with_reason("stale"))
    }

    fn gates_without_hook(&self) -> BTreeSet<String> {
        let waiting = self.gate.pending.as_ref().filter(|_| self.hook_missing());
        let all = waiting.map(|all| all.all()).unwrap_or_default();
        let kept_off = all.into_iter().filter(|(_, pending)| pending.no_hook);
        kept_off.map(|(project, _)| project).collect()
    }

    pub(crate) fn gate_settings_of(&self, project: &str) -> Result<ProjectGate, ApiError> {
        Ok(self.gate.settings()?.get(project))
    }

    pub(crate) fn gate_mark(&self) -> Option<String> {
        let path = self.gate.claude_settings.get()?;
        let text = std::fs::read_to_string(path).ok()?;
        notchling_engine::install::gate_slot_mark(&text)
    }

    fn slot(&self) -> Option<bool> {
        let path = self.gate.claude_settings.get()?;
        let text = std::fs::read_to_string(path).unwrap_or_default();
        Some(notchling_engine::install::gate_slot_present(&text))
    }

    pub(crate) fn gate_request(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.client != ClientKind::Hook {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "checks.gate.request is only for `notchling hook --gate`",
            ));
        }
        let event = args
            .get("event")
            .filter(|e| e.is_object())
            .ok_or_else(|| ApiError::bad_request("checks.gate.request takes {\"event\": {...}}"))?;
        let Some(link) = self.gate.link.get() else {
            return Ok(pass(PassReason::Off));
        };
        if !(link.acting)() {
            return Ok(pass(PassReason::Off));
        }
        if event.get("hook_event_name").and_then(Value::as_str) != Some("Stop") {
            return Ok(pass(PassReason::Off));
        }
        let session = event
            .get("session_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !caller.pid.is_some_and(|pid| (link.peer)(pid, session)) {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "checks.gate.request comes only from a hook the event's Claude Code session started",
            ));
        }
        let Some(root) = event
            .get("cwd")
            .and_then(Value::as_str)
            .map(Path::new)
            .filter(|p| p.is_absolute())
            .and_then(project_of)
        else {
            return Ok(self.quiet(session, "", event, PassReason::NoConfig));
        };
        let project = project_root(&root).display().to_string();
        let mut settings = self.gate.settings()?.get(&project);
        if !settings.on && !self.inherit(&root).is_empty() {
            settings = self.gate.settings()?.get(&project);
        }
        if !settings.on {
            return Ok(self.quiet(session, &project, event, PassReason::Off));
        }
        let wait = args
            .get("waitMs")
            .and_then(Value::as_u64)
            .map(Duration::from_millis)
            .map_or(GATE_WAIT, |w| w.min(GATE_WAIT));
        let active = event
            .get("stop_hook_active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let max = settings.retries();
        if let Some(why) = self.book().begin(session, active, max) {
            if why == PassReason::Paused {
                return Ok(self.quiet(session, &project, event, why));
            }
            return Ok(pass(why));
        }
        let turn = if active { Turn::Retry } else { Turn::Fresh };
        let outcome = match self.gate_outcome(session, &project, &root, &settings, wait, turn) {
            Ok(outcome) => outcome,
            Err(why) => return Ok(pass(why)),
        };
        Ok(self.answer(session, &project, event, outcome))
    }

    pub(crate) fn gate_outcome(
        &self,
        session: &str,
        project: &str,
        root: &Path,
        settings: &ProjectGate,
        wait: Duration,
        turn: Turn,
    ) -> Result<Outcome, PassReason> {
        let max = settings.retries();
        let snapshot = self.gate.tree.get().and_then(|tree| tree(root));
        let tree = snapshot.as_ref().map(|t| t.key.clone());
        let at = root.display().to_string();
        if settings.warm {
            self.warm_stop(session, &at, tree.as_deref());
        }
        let waited = match self.finished_run(&at, tree.as_deref()) {
            Some(Waited::Done(result, busy)) => Waited::Done(result, busy),
            Some(_) => self.gate_run(&at, tree.clone(), wait, Some(session)),
            None => {
                if let Some(tree) = tree.as_deref() {
                    if self.book().unchanged(session, tree) {
                        return Ok(Outcome::Pass(PassReason::Unchanged));
                    }
                }
                self.gate_run(&at, tree.clone(), wait, Some(session))
            }
        };
        Ok(match waited {
            Waited::Busy => Outcome::Pass(PassReason::Busy),
            Waited::Queued => {
                match self
                    .book()
                    .timed_out(session, settings.on_timeout, wait.as_secs(), max)
                {
                    Outcome::Pass(PassReason::Timeout) => Outcome::Pass(PassReason::Queued),
                    blocked => blocked,
                }
            }
            Waited::Running => {
                if self.gate.runs.timed_out(project) {
                    self.raise_slow(project, wait.as_secs());
                }
                self.book()
                    .timed_out(session, settings.on_timeout, wait.as_secs(), max)
            }
            Waited::Done(Err(error), _) => return Err(pass_for_error(&error)),
            Waited::Done(Ok(reply), busy) => match parse_result(&reply) {
                Some(result) => {
                    let busy = busy && only_timed_out(&result);
                    if !busy {
                        self.gate.runs.finished(project);
                    } else if self.gate.runs.timed_out(project) {
                        self.raise_slow(project, wait.as_secs());
                    }
                    self.warm_seen(&at, tree.as_deref());
                    let mut book = self.book();
                    let outcome = if busy {
                        book.busy(session)
                    } else {
                        book.record(session, &result, max)
                    };
                    drop(book);
                    self.feed_gate(project, session, &result);
                    self.measure(
                        project,
                        session,
                        turn,
                        &outcome,
                        result.verdict,
                        snapshot.as_ref(),
                    );
                    let mut book = self.book();
                    if let (Outcome::Pass(PassReason::Green), Some(tree)) =
                        (&outcome, tree.as_deref())
                    {
                        book.passed_at(session, tree);
                    }
                    outcome
                }
                None => Outcome::Pass(PassReason::NoConfig),
            },
        })
    }

    pub fn link_tree(&self, tree: Tree) {
        let _ = self.gate.tree.set(tree);
    }

    pub fn link_board(&self, board: GateBoard) {
        let _ = self.gate.board.set(board);
    }

    pub fn link_room(&self, room: Arc<dyn Room>) {
        let _ = self.gate.room.set(room);
    }

    fn quiet(&self, session: &str, project: &str, event: &Value, why: PassReason) -> Value {
        let lit = lock_rows(&self.gate.last)
            .iter()
            .rev()
            .find(|row| row["session"] == session)
            .is_some_and(|row| row["verdict"] != "pass");
        if lit {
            return self.answer(session, project, event, Outcome::Pass(why));
        }
        pass(why)
    }

    fn note(&self, row: Value) {
        if let Some(room) = self.gate.room.get() {
            room.publish(topics::SESSIONS, topics::CHECKS_GATE, &row);
        }
        Gate::push(&self.gate.last, row, MAX_UP);
    }

    fn book(&self) -> std::sync::MutexGuard<'_, GateBook> {
        self.gate.book.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn answer(
        &self,
        session: &str,
        project: &str,
        event: &Value,
        outcome: Outcome,
    ) -> Value {
        let at = self.now_iso();
        let row = |verdict: &str, extra: Value| {
            let mut row =
                json!({"at": at, "session": session, "project": project, "verdict": verdict});
            if let (Some(row), Some(extra)) = (row.as_object_mut(), extra.as_object()) {
                row.extend(extra.clone());
            }
            row
        };
        if let Some(board) = self.gate.board.get() {
            let (verdict, reason, attempts) = match &outcome {
                Outcome::Pass(_) | Outcome::NotRun { .. } => ("pass", None, 0),
                Outcome::Block {
                    reason, attempt, ..
                } => ("block", Some(reason.clone()), *attempt),
                Outcome::GaveUp {
                    summary, attempts, ..
                } => ("gave_up", Some(summary.clone()), *attempts),
            };
            post(
                board,
                session,
                SessionGate {
                    verdict: verdict.to_string(),
                    reason,
                    attempts: i64::from(attempts),
                    at: Some(at.clone()),
                },
            );
        }
        match outcome {
            Outcome::Pass(why) => {
                let fields = self.pass_fields_for(why, event);
                self.note(row("pass", fields.clone()));
                pass_of(&fields)
            }
            Outcome::NotRun { note } => {
                let fields = json!({"why": PassReason::CouldNotRun.as_str(), "note": note});
                self.note(row("pass", fields.clone()));
                pass_of(&fields)
            }
            Outcome::Block {
                reason,
                attempt,
                fingerprint,
            } => {
                self.note(row(
                    "block",
                    json!({"reason": reason, "attempt": attempt, "fingerprint": fingerprint}),
                ));
                json!({"gate": {"verdict": "block", "reason": reason, "attempt": attempt}})
            }
            Outcome::GaveUp {
                summary,
                attempts,
                card,
            } => {
                self.note(row(
                    "gave_up",
                    json!({"reason": summary, "attempt": attempts}),
                ));
                if card {
                    let now = (self.clock)();
                    let id = format!("{CARD_PREFIX}{session}:{now}");
                    if let Some(inbox) = self.gate.inbox.get() {
                        inbox.raise(
                            card_item(&id, session, project, &summary, now),
                            Some(Arc::new(PauseSession {
                                book: self.gate.book.clone(),
                                session: session.to_string(),
                            })),
                        );
                    }
                    Gate::push(
                        &self.gate.cards,
                        json!({
                            "id": id,
                            "kind": "checks_gate",
                            "session": session,
                            "project": project,
                            "cwd": event.get("cwd"),
                            "attempts": attempts,
                            "detail": summary,
                            "at": at,
                        }),
                        MAX_CARDS,
                    );
                }
                json!({"gate": {"verdict": "pass", "why": PassReason::GaveUp.as_str(), "attempts": attempts, "card": card}})
            }
        }
    }

    pub(crate) fn gate_status(&self, args: &Value) -> Result<Value, ApiError> {
        let settings = self.gate.settings()?;
        let no_hook = self.gates_without_hook();
        let row_of = |project: &str, gate: &ProjectGate| {
            let mut row = gate_row(project, gate);
            if !gate.on && no_hook.contains(project) {
                row["why"] = json!("hook_missing");
                row["note"] = json!(notchling_locale::settings::checks_gate_waits_hook());
            }
            row
        };
        let projects: Vec<Value> = match folder_path(args)? {
            Some(folder) => {
                let root = project_root(&folder);
                let project = root.display().to_string();
                let asked = project_of(&folder).unwrap_or(root).display().to_string();
                let row = row_of(&project, &settings.get(&project));
                vec![self.with_stats_in(row, &asked)]
            }
            None => {
                let mut all = settings.all();
                for project in &no_hook {
                    let gate = || settings.get(project);
                    all.entry(project.clone()).or_insert_with(gate);
                }
                all.iter()
                    .map(|(project, gate)| self.with_stats(row_of(project, gate)))
                    .collect()
            }
        };
        let session = args.get("session").and_then(Value::as_str);
        let last: Vec<Value> = self
            .gate
            .last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|r| session.is_none_or(|s| r["session"] == s))
            .cloned()
            .collect();
        let cards = self
            .gate
            .cards
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut reply =
            json!({"projects": projects, "last": last, "cards": cards, "tools": modes(None)});
        if let Some(slot) = self.slot() {
            reply["slot"] = json!(slot);
        }
        if let Some(session) = session {
            if let Some(chain) = self.book().chain(session) {
                reply["chain"] = json!(chain);
            }
        }
        Ok(reply)
    }

    fn apply_gate_edit(&self, project: &str, args: &Value) -> Result<ProjectGate, ApiError> {
        let settings = self.gate.settings()?;
        let gate = edited(settings.get(project), args)?;
        settings
            .put(project, gate.clone())
            .map_err(ApiError::internal)?;
        Ok(gate)
    }

    pub fn pending_setup(&self, root: &Path) -> Option<PendingGate> {
        let store = self.gate.pending.as_ref()?;
        let root = &project_root(root);
        let project = root.display().to_string();
        let pending = store.get(&project)?;
        if self.gate_settings_of(&project).is_ok_and(|g| g.on) {
            let _ = store.remove(&project);
            return None;
        }
        let exists = matches!(
            notchling_work::checks::files::probe_under(
                root,
                notchling_work::checks::config::CONFIG_PATH,
                crate::checks_asks::offers::MAX_CONFIG_BYTES as usize,
            ),
            notchling_work::checks::files::Probe::File(_)
        );
        if !exists {
            let _ = store.remove(&project);
            return None;
        }
        let (loaded, _) = self.nightly.configuration(root);
        for (name, want_hash) in &pending.sets {
            match crate::checks_sets::find(&loaded, name) {
                Ok((_, cur_hash)) if cur_hash == want_hash.as_str() => {}
                _ => {
                    let _ = store.remove(&project);
                    return None;
                }
            }
        }
        Some(pending)
    }

    pub fn clear_pending_setup(&self, root: &Path) -> bool {
        let Some(store) = &self.gate.pending else {
            return false;
        };
        store
            .remove(&project_root(root).display().to_string())
            .unwrap_or(false)
    }

    pub(crate) fn gate_set(&self, args: &Value) -> Result<Value, ApiError> {
        let _held = self.hook_held();
        self.gate_set_held(args)
    }

    pub(crate) fn gate_set_held(&self, args: &Value) -> Result<Value, ApiError> {
        let root = project_path(args)?.ok_or_else(|| {
            ApiError::bad_request("checks.gate.set takes {\"path\": an absolute project folder, \"on\": true or false}")
        })?;
        let project = root.display().to_string();
        let gate = self.apply_gate_edit(&project, args)?;
        if args.get("on").is_some_and(Value::is_boolean) {
            if let Some(pending) = &self.gate.pending {
                let _ = pending.remove(&project);
            }
        }
        let mut reply = json!({"project": self.with_stats(gate_row(&project, &gate))});
        if let Some(slot) = self.slot() {
            reply["slot"] = json!(slot);
        }
        Ok(reply)
    }

    pub fn maybe_activate_pending_gate(&self, project: &str, set: &str, hash: &str) -> bool {
        let root = PathBuf::from(project);
        let Some(pending) = self.pending_setup(&root) else {
            return false;
        };
        if pending.sets.get(set).map(String::as_str) != Some(hash) {
            return false;
        }
        for (name, want_hash) in &pending.sets {
            let Some(last) = self.sets.last_run(project, name) else {
                return false;
            };
            if last.hash != *want_hash || last.verdict != "pass" {
                return false;
            }
        }
        let held = self.hook_held();
        let undoes = self.upgrades.undo.busy(project) == Some(Busy::Undo);
        if undoes || self.pending_sets(project).as_ref() != Some(&pending.sets) {
            return false;
        }
        let on = self.activate_held(project, &pending);
        let tell = !on && !pending.no_hook && self.hook_missing();
        if let Some(store) = self.gate.pending.as_ref().filter(|_| tell) {
            let no_hook = true;
            let _ = store.put(project, PendingGate { no_hook, ..pending });
        }
        drop(held);
        if tell {
            self.offer_again(&root);
        }
        on
    }

    fn activate_held(&self, project: &str, pending: &PendingGate) -> bool {
        if !pending.hook && self.hook_missing() {
            return false;
        }
        let before = self.gate_settings_of(project).ok();
        let mut body = pending.gate.clone();
        body["path"] = json!(project);
        body["on"] = json!(true);
        if self.apply_gate_edit(project, &body).is_err() {
            return false;
        }
        let after = self.gate_settings_of(project).ok();
        let noted = self.noted_pending(project, &pending.sets);
        if let Some((before, after)) = before.clone().zip(after.clone()) {
            noted.gate(before, after);
        }
        if pending.hook && self.gate_slot() == Some(false) {
            let hooked = match self.gate.install_hook.get() {
                Some(install) => self.hook_noted_held(install, &noted).is_ok(),
                None => false,
            };
            if !hooked {
                if let (Some(was), Some(now), Some(settings)) =
                    (before, after, self.gate.settings.as_ref())
                {
                    let _ = settings.restore_if(project, &now, was);
                }
                return false;
            }
        }
        if let Some(store) = &self.gate.pending {
            let _ = store.remove(project);
        }
        noted.note(|r| r.pending = None);
        true
    }

    pub(crate) fn gate_set_if(
        &self,
        project: &str,
        expected: &ProjectGate,
        args: &Value,
    ) -> Result<Value, ApiError> {
        let settings = self.gate.settings()?;
        let gate = edited(expected.clone(), args)?;
        let _held = self.hook_held();
        if !settings
            .restore_if(project, expected, gate.clone())
            .map_err(ApiError::internal)?
        {
            return Err(ApiError::bad_request(
                "Gate on Stop changed while this was asked. Read it again and retry.",
            )
            .with_reason("stale"));
        }
        let mut reply = json!({"project": self.with_stats(gate_row(project, &gate))});
        if let Some(slot) = self.slot() {
            reply["slot"] = json!(slot);
        }
        Ok(reply)
    }

    pub(crate) fn gate_paused(&self, session: &str) -> bool {
        self.book().chain(session).is_some_and(|c| c.paused)
    }

    pub(crate) fn gate_pause(&self, args: &Value) -> Result<Value, ApiError> {
        let Some(session) = args
            .get("session")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && s.len() <= 128)
        else {
            return Err(ApiError::bad_request(
                "checks.gate.pause takes {\"session\": a session id, \"paused\": true or false}",
            ));
        };
        let paused = args.get("paused").and_then(Value::as_bool).unwrap_or(true);
        self.book().pause(session, paused);
        Ok(json!({"session": session, "paused": paused}))
    }
}

pub(crate) fn edited(mut gate: ProjectGate, args: &Value) -> Result<ProjectGate, ApiError> {
    match args.get("on") {
        Some(Value::Bool(on)) => {
            gate.on = *on;
            gate.turned_off = !*on;
        }
        None | Some(Value::Null) => {}
        Some(_) => return Err(ApiError::bad_request("on is true or false")),
    }
    gate.from = None;
    match args.get("maxRetries") {
        None | Some(Value::Null) => {}
        Some(v) => match v.as_u64() {
            Some(n) if (RETRIES_RANGE.0 as u64..=RETRIES_RANGE.1 as u64).contains(&n) => {
                gate.max_retries = n as u32
            }
            _ => {
                return Err(ApiError::bad_request(format!(
                    "maxRetries is {} to {}",
                    RETRIES_RANGE.0, RETRIES_RANGE.1
                )))
            }
        },
    }
    match args.get("onTimeout").map(Value::as_str) {
        None => {}
        Some(Some("pass")) => gate.on_timeout = OnTimeout::Pass,
        Some(Some("block")) => gate.on_timeout = OnTimeout::Block,
        Some(_) => return Err(ApiError::bad_request("onTimeout is \"pass\" or \"block\"")),
    }
    set_feedback(&mut gate, args.get("feedback"))?;
    match args.get("warmStart") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(on)) => gate.warm = *on,
        Some(_) => return Err(ApiError::bad_request("warmStart is true or false")),
    }
    Ok(gate)
}

fn gate_row(project: &str, gate: &ProjectGate) -> Value {
    json!({
        "project": project,
        "on": gate.on,
        "maxRetries": gate.retries(),
        "onTimeout": gate.on_timeout,
        "feedback": gate.feedback,
        "warmStart": gate.warm,
        "tools": modes(Some(gate)),
    })
}

fn parse_result(reply: &Value) -> Option<RunResult> {
    let result = reply.get("run")?.get("result")?;
    serde_json::from_value(result.clone()).ok()
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod checks_gate_tests;
