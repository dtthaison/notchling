use super::config::{AgyCommand, ConfigOption, Permission};
use super::live::{cancelled, Inner, Job, Live, Told, CLAIM_CANCELLED, MAX_OPEN};
use crate::tools::acp::Spawner;
use crate::transcript::model::Conversation;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const NAME: &str = "Antigravity";

const WRITE_GRACE: Duration = Duration::from_millis(500);
const LOOK_EVERY: Duration = Duration::from_millis(250);

pub const NO_BINARY: &str = "Couldn't find the agy command. Install Antigravity CLI first.";

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub idle: f64,
    pub load: f64,
    pub retry: f64,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            idle: 600.0,
            load: 180.0,
            retry: 15.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    Loaded,
    LoadFailed(String),
    Chunk,
    TurnStarted,
    TurnEnded(Option<String>),
    PermissionPending(Box<Permission>),
    PermissionResolved { rpc_id: String, outcome: String },
    Options,
    OptionFailed(String),
    Closed,
}

pub trait Sink: Send + Sync {
    fn changed(&self, session: &str, change: Change);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    NoBinary,
    Busy,
    Refused(String),
    Start(String),
    NotAllowed,
    Pending,
    TakenBack,
    Withdrawn,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::NoBinary => f.write_str(NO_BINARY),
            RunError::Busy => f.write_str("a turn is running; send again when it ends"),
            RunError::Refused(why) | RunError::Start(why) => f.write_str(why),
            RunError::NotAllowed => f.write_str("starting Antigravity sessions is switched off"),
            RunError::Pending => {
                f.write_str("the message is still waiting for Antigravity to load")
            }
            RunError::TakenBack | RunError::Withdrawn => {
                f.write_str("the message was taken back before it went out")
            }
        }
    }
}

impl std::error::Error for RunError {}

#[derive(Clone)]
pub struct Runner {
    inner: Arc<Inner>,
}

impl Runner {
    pub fn new(
        spawner: Arc<dyn Spawner>,
        binary: Option<String>,
        sink: Arc<dyn Sink>,
        now: Clock,
        timing: Timing,
    ) -> Runner {
        Runner {
            inner: Arc::new(Inner {
                spawner,
                binary,
                sink,
                now,
                timing,
                live: Mutex::new(HashMap::new()),
                max_open: AtomicUsize::new(MAX_OPEN),
                may_start: OnceLock::new(),
                closing: AtomicBool::new(false),
            }),
        }
    }

    pub fn set_may_start(&self, may_start: Arc<dyn Fn() -> bool + Send + Sync>) {
        let _ = self.inner.may_start.set(may_start);
    }

    pub fn set_max_open(&self, max: usize) {
        self.inner.max_open.store(max, Ordering::SeqCst);
    }

    pub fn open(&self, id: &str, folder: &str, retry_now: bool) -> Result<(), RunError> {
        self.inner.open(id, folder, retry_now).map(|_| ())
    }

    pub fn start(&self, folder: &str, wait: Duration) -> Result<String, RunError> {
        let inner = &self.inner;
        let live = inner.launch(folder, None)?;
        let (tx, rx) = channel();
        let abandoned = Arc::new(AtomicBool::new(false));
        let (runner, l, gone) = (inner.clone(), live.clone(), abandoned.clone());
        let tx_init = tx.clone();
        let l_init = live.clone();
        inner.initialize(
            &live,
            Box::new(move |ok| {
                if !ok {
                    let why = l_init.lock().load_error.clone().unwrap_or_default();
                    l_init.conn.close();
                    let _ = tx_init.send(Err(RunError::Start(why)));
                    return;
                }
                let params = json!({"cwd": l.folder, "mcpServers": []});
                let (runner2, l2) = (runner.clone(), l.clone());
                l.conn.request(
                    "session/new",
                    params,
                    Box::new(move |result| {
                        let made = result.and_then(|r| {
                            let id = r.get("sessionId").and_then(Value::as_str).map(String::from);
                            id.map(|id| (id, r))
                                .ok_or_else(|| format!("{NAME} didn't start a session."))
                        });
                        match made {
                            Ok((id, r)) if !gone.load(Ordering::SeqCst) => {
                                l2.lock().session_id = Some(id.clone());
                                runner2.lock_live().insert(id.clone(), l2.clone());
                                runner2.loaded(&l2, &r);
                                let _ = tx.send(Ok(id));
                            }
                            Ok(_) => l2.conn.close(),
                            Err(e) => {
                                l2.conn.close();
                                let _ = tx.send(Err(RunError::Start(e)));
                            }
                        }
                    }),
                );
            }),
        );
        match rx.recv_timeout(wait) {
            Ok(result) => result,
            Err(_) => {
                abandoned.store(true, Ordering::SeqCst);
                live.conn.close();
                let mut map = inner.lock_live();
                map.retain(|_, l| !Arc::ptr_eq(l, &live));
                Err(RunError::Start(format!("{NAME} didn't start in time.")))
            }
        }
    }

    pub fn prompt(&self, id: &str, text: &str, folder: &str) -> Result<(), RunError> {
        let (tx, _) = channel();
        self.queue_prompt(id, text, folder, Told::new(tx), &|| true)
            .map(|_| ())
    }

    pub fn stop_waiting(&self) {
        self.inner.closing.store(true, Ordering::SeqCst);
    }

    pub fn dispatch(
        &self,
        id: &str,
        text: &str,
        folder: &str,
        wait: Duration,
    ) -> Result<(), RunError> {
        self.dispatch_tagged("", id, text, folder, wait, &|| true)
    }

    pub fn dispatch_tagged(
        &self,
        tag: &str,
        id: &str,
        text: &str,
        folder: &str,
        wait: Duration,
        hand_over: &dyn Fn() -> bool,
    ) -> Result<(), RunError> {
        let (tx, rx) = channel();
        let mut told = Told::new(tx);
        told.tag = tag.to_string();
        let claim = told.claim.clone();
        let queued = self.queue_prompt(id, text, folder, told, hand_over)?;
        let began = Instant::now();
        let told = loop {
            let left = wait.saturating_sub(began.elapsed());
            let over = left.is_zero() || self.inner.closing.load(Ordering::SeqCst);
            match rx.recv_timeout(left.min(LOOK_EVERY)) {
                Err(RecvTimeoutError::Timeout) if !over => {}
                told => break told,
            }
        };
        match told {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                if !claim.take(CLAIM_CANCELLED) {
                    return match rx.recv_timeout(WRITE_GRACE) {
                        Ok(result) => result,
                        Err(_) => Err(RunError::Pending),
                    };
                }
                queued.lock().working = false;
                Err(RunError::Start(format!("{NAME} took too long to load.")))
            }
            Err(RecvTimeoutError::Disconnected) => Err(RunError::Start(format!(
                "{NAME} closed before the message went out."
            ))),
        }
    }

    fn queue_prompt(
        &self,
        id: &str,
        text: &str,
        folder: &str,
        told: Told,
        hand_over: &dyn Fn() -> bool,
    ) -> Result<Arc<Live>, RunError> {
        let inner = &self.inner;
        let retry = inner.get(id).is_some_and(|l| l.lock().failed_at.is_some());
        let live = inner.open(id, folder, retry)?;
        {
            let mut st = live.lock();
            if st.working {
                return Err(RunError::Busy);
            }
            if !hand_over() {
                return Err(RunError::Withdrawn);
            }
            st.working = true;
            st.cancelled = false;
            st.unsent = Some(told.clone());
            st.last_used = (inner.now)();
        }
        let (runner, l, id, text) = (
            inner.clone(),
            live.clone(),
            id.to_string(),
            text.to_string(),
        );
        let queued = live.clone();
        let job: Job = Box::new(move || runner.begin_prompt(&l, &id, &text, told));
        let now = {
            let mut st = live.lock();
            if st.loaded || st.load_error.is_some() {
                Some(job)
            } else {
                st.when_loaded.push(job);
                None
            }
        };
        if let Some(job) = now {
            job();
        }
        Ok(queued)
    }

    pub fn withdraw(&self, id: &str, tag: &str) -> bool {
        let Some(live) = self.inner.get(id) else {
            return false;
        };
        let unsent = {
            let mut st = live.lock();
            let mine = st
                .unsent
                .as_ref()
                .is_some_and(|m| m.tag == tag && m.claim.take(CLAIM_CANCELLED));
            if !mine {
                return false;
            }
            st.working = false;
            st.unsent.take()
        };
        self.inner.emit(&live, Change::TurnEnded(None));
        if let Some(message) = unsent {
            let _ = message.tx.send(Err(RunError::Withdrawn));
        }
        true
    }

    pub fn has_prompt(&self, id: &str, tag: &str) -> bool {
        let Some(live) = self.inner.get(id) else {
            return false;
        };
        let st = live.lock();
        st.working && st.prompted.as_deref() == Some(tag)
    }

    pub fn cancel(&self, id: &str) {
        let Some(live) = self.inner.get(id) else {
            return;
        };
        let (pending, unsent) = {
            let mut st = live.lock();
            if !st.working {
                return;
            }
            let unsent = st.unsent.take().filter(|m| m.claim.take(CLAIM_CANCELLED));
            st.working = unsent.is_none();
            st.cancelled = true;
            (st.permission.take(), unsent)
        };
        if let Some(message) = unsent {
            self.inner.emit(&live, Change::TurnEnded(None));
            let _ = message.tx.send(Err(RunError::TakenBack));
            return;
        }
        if let Some(p) = pending {
            self.inner.emit(
                &live,
                Change::PermissionResolved {
                    rpc_id: p.rpc_text(),
                    outcome: "cancelled".into(),
                },
            );
            live.conn.respond(&p.rpc_id, cancelled());
        }
        live.conn.notify("session/cancel", json!({"sessionId": id}));
    }

    pub fn answer(&self, id: &str, rpc_id: &str, option: Option<&str>) -> Result<String, RunError> {
        let live = self
            .inner
            .get(id)
            .ok_or_else(|| RunError::Refused(format!("{NAME} session isn't open")))?;
        let (permission, outcome) = {
            let mut st = live.lock();
            let waiting = st
                .permission
                .as_ref()
                .filter(|p| p.rpc_text() == rpc_id)
                .ok_or_else(|| RunError::Refused("no permission with that id is waiting".into()))?;
            let outcome = match option {
                None => "cancelled".to_string(),
                Some(o) => waiting
                    .option(o)
                    .map(|o| o.kind.clone())
                    .ok_or_else(|| RunError::Refused("that isn't one of its options".into()))?,
            };
            (st.permission.take(), outcome)
        };
        let Some(permission) = permission else {
            return Err(RunError::Refused("no permission is waiting".into()));
        };
        let result = match option {
            Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o}}),
            None => cancelled(),
        };
        self.inner.emit(
            &live,
            Change::PermissionResolved {
                rpc_id: permission.rpc_text(),
                outcome: outcome.clone(),
            },
        );
        live.conn.respond(&permission.rpc_id, result);
        Ok(outcome)
    }

    pub fn set_option(&self, id: &str, option: &str, value: &str) -> Result<(), RunError> {
        let live = self
            .inner
            .get(id)
            .ok_or_else(|| RunError::Refused(format!("{NAME} session isn't open")))?;
        {
            let st = live.lock();
            let known =
                st.config.iter().find(|o| o.id == option).ok_or_else(|| {
                    RunError::Refused(format!("the session has no option {option}"))
                })?;
            if !known.values.iter().any(|v| v.value == value) {
                return Err(RunError::Refused(format!(
                    "{value} isn't a value of {option}"
                )));
            }
        }
        let (runner, l, option, value) = (
            self.inner.clone(),
            live.clone(),
            option.to_string(),
            value.to_string(),
        );
        let params = json!({"sessionId": id, "configId": option, "value": value});
        live.conn.request(
            "session/set_config_option",
            params,
            Box::new(move |result| match result {
                Ok(r) => {
                    {
                        let mut st = l.lock();
                        let fresh = ConfigOption::parse(r.get("configOptions"));
                        if !fresh.is_empty() {
                            st.config = fresh;
                        } else if let Some(o) = st.config.iter_mut().find(|o| o.id == option) {
                            o.current = value.clone();
                        }
                        if option == "model" {
                            let name = st
                                .config
                                .iter()
                                .find(|o| o.id == "model")
                                .map(|o| o.current_name().to_string());
                            st.transcript.model = name;
                        }
                    }
                    runner.emit(&l, Change::Options);
                }
                Err(e) => runner.emit(&l, Change::OptionFailed(e)),
            }),
        );
        Ok(())
    }

    pub fn close(&self, id: &str) {
        self.inner.close(id);
    }

    pub fn close_idle(&self, id: &str) -> bool {
        self.inner.close_idle(id)
    }

    pub fn close_all(&self) {
        let ids: Vec<String> = self.inner.lock_live().keys().cloned().collect();
        for id in ids {
            self.inner.close(&id);
        }
    }

    pub fn reap(&self) {
        let inner = &self.inner;
        let now = (inner.now)();
        let mut hung = Vec::new();
        let mut idle = Vec::new();
        for (id, l) in inner.lock_live().iter() {
            let st = l.lock();
            if !st.loaded && st.load_error.is_none() && now - st.opened_at > inner.timing.load {
                hung.push(l.clone());
            } else if !st.working
                && st.permission.is_none()
                && now - st.last_used > inner.timing.idle
            {
                idle.push(id.clone());
            }
        }
        for l in hung {
            inner.fail_load(&l, &format!("{NAME} didn't answer in time."));
        }
        for id in idle {
            inner.close_idle(&id);
        }
    }

    pub fn is_open(&self, id: &str) -> bool {
        self.inner.lock_live().contains_key(id)
    }

    pub fn is_working(&self, id: &str) -> bool {
        self.inner.get(id).is_some_and(|l| l.lock().working)
    }

    pub fn working(&self) -> Vec<String> {
        self.inner
            .lock_live()
            .iter()
            .filter(|(_, l)| l.lock().working)
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn processes(&self) -> Vec<(String, u32)> {
        self.inner
            .lock_live()
            .iter()
            .filter(|(_, l)| l.lock().working)
            .filter_map(|(id, l)| Some((id.clone(), l.conn.pid()?)))
            .collect()
    }

    pub fn is_loading(&self, id: &str) -> bool {
        self.inner.get(id).is_some_and(|l| {
            let st = l.lock();
            !st.loaded && st.load_error.is_none()
        })
    }

    pub fn load_error(&self, id: &str) -> Option<String> {
        self.inner.get(id).and_then(|l| l.lock().load_error.clone())
    }

    pub fn permission(&self, id: &str) -> Option<Permission> {
        self.inner.get(id).and_then(|l| l.lock().permission.clone())
    }

    pub fn config(&self, id: &str) -> Vec<ConfigOption> {
        self.inner
            .get(id)
            .map(|l| l.lock().config.clone())
            .unwrap_or_default()
    }

    pub fn commands(&self, id: &str) -> Vec<AgyCommand> {
        self.inner
            .get(id)
            .map(|l| l.lock().commands.clone())
            .unwrap_or_default()
    }

    pub fn title(&self, id: &str) -> Option<String> {
        self.inner
            .get(id)
            .and_then(|l| l.lock().transcript.title().map(String::from))
    }

    pub fn folder(&self, id: &str) -> Option<String> {
        self.inner.get(id).map(|l| l.folder.clone())
    }

    pub fn conversation(&self, id: &str) -> Option<Conversation> {
        let live = self.inner.get(id)?;
        let mut st = live.lock();
        st.last_used = (self.inner.now)();
        Some(st.transcript.conversation())
    }

    pub fn peek_conversation(&self, id: &str) -> Option<Conversation> {
        let live = self.inner.get(id)?;
        let conversation = live.lock().transcript.conversation();
        Some(conversation)
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
