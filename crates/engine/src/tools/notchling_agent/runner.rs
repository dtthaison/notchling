use super::host::Live;
use super::live::{closed, Dial, Inner, ACCEPT_WAIT, LOAD_WAIT, REPLY_WAIT, WIRE_WAIT};
use super::sink::{deliver, Clock, Delivery, Pick, Route, RunError, Sink, Timing};
use super::state::{Phase, St, NAME};
use crate::tools::acp::{ConfigOption, Permission, Spawner};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retract {
    Taken,
    Kept,
    Unseen,
    Unknown,
}

pub enum Stage {
    Loading,
    Ready(Vec<ConfigOption>),
    Closing,
}

pub(super) struct Asked(Receiver<Result<(), String>>);

fn late() -> RunError {
    RunError::Refused(format!("{NAME} didn't answer in time."))
}

impl Asked {
    pub(super) fn wait(self, within: Duration) -> Result<(), RunError> {
        let answer = self.0.recv_timeout(REPLY_WAIT.min(within));
        answer.map_err(|_| late())?.map_err(RunError::Refused)
    }
}

pub struct Compacting {
    live: Arc<Live>,
    answer: Receiver<Result<(), String>>,
    wait: Duration,
}

impl Compacting {
    pub fn wait(self) -> Result<(), RunError> {
        let outcome = match self.answer.recv_timeout(self.wait) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Disconnected) => Err(closed()),
            Err(RecvTimeoutError::Timeout) => {
                let mut st = self.live.lock();
                match self.answer.try_recv() {
                    Ok(outcome) => outcome,
                    Err(TryRecvError::Disconnected) => Err(closed()),
                    Err(TryRecvError::Empty) => {
                        st.compaction_left();
                        Ok(())
                    }
                }
            }
        };
        outcome.map_err(RunError::Refused)
    }
}

fn compaction_outcome(result: Result<Value, String>) -> Result<(), String> {
    let reply = result?;
    if reply["compacted"].as_bool() != Some(false) {
        return Ok(());
    }
    let why = reply["reason"].as_str().map(String::from);
    Err(why.unwrap_or_else(|| crate::words::chat::slash_compact_nothing().to_string()))
}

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
        Runner::build(spawner, binary, sink, now, timing, WIRE_WAIT)
    }

    fn build(
        spawner: Arc<dyn Spawner>,
        binary: Option<String>,
        sink: Arc<dyn Sink>,
        now: Clock,
        timing: Timing,
        wire_wait: Duration,
    ) -> Runner {
        let (out, events) = channel();
        std::thread::spawn(move || deliver(&events, sink.as_ref()));
        Runner {
            inner: Arc::new(Inner {
                spawner,
                dial: None,
                binary,
                now,
                timing,
                wire_wait,
                accept_wait: ACCEPT_WAIT,
                load_wait: LOAD_WAIT,
                reply_wait: REPLY_WAIT,
                live: Mutex::new(HashMap::new()),
                seq: AtomicUsize::new(0),
                reserved: AtomicUsize::new(0),
                epoch: AtomicU64::new(0),
                out,
                gate: std::sync::OnceLock::new(),
            }),
        }
    }

    pub fn link_turn_gate(&self, gate: Arc<dyn crate::checks::turn_gate::TurnGate>) {
        let _ = self.inner.gate.set(gate);
    }

    pub fn with_dial(mut self, dial: Arc<dyn Dial>) -> Runner {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.dial = Some(dial);
        }
        self
    }

    #[cfg(test)]
    pub(super) fn waits(mut self, accept: Duration, load: Duration) -> Runner {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.accept_wait = accept;
            inner.reply_wait = accept;
            inner.load_wait = load;
        }
        self
    }

    pub fn epoch(&self) -> u64 {
        self.inner.epoch.load(Ordering::SeqCst)
    }

    pub fn start(&self, folder: &str, pick: &Pick) -> Result<String, RunError> {
        self.inner.start(folder, pick, None)
    }

    pub fn start_at(&self, epoch: u64, folder: &str, pick: &Pick) -> Result<String, RunError> {
        self.inner.start(folder, pick, Some(epoch))
    }

    pub fn open(&self, id: &str, folder: &str) -> Result<(), RunError> {
        self.inner.open(id, folder, &mut None, None).map(|_| ())
    }

    pub fn open_at(&self, epoch: u64, id: &str, folder: &str) -> Result<(), RunError> {
        let opened = self.inner.open(id, folder, &mut None, Some(epoch));
        opened.map(|_| ())
    }

    pub fn prompt(
        &self,
        id: &str,
        folder: &str,
        text: &str,
        outbox: &str,
        delivery: Delivery,
    ) -> Result<Route, RunError> {
        self.prompt_in(None, id, folder, text, outbox, delivery)
    }

    pub fn prompt_at(
        &self,
        epoch: u64,
        id: &str,
        folder: &str,
        text: &str,
        outbox: &str,
        delivery: Delivery,
    ) -> Result<Route, RunError> {
        self.prompt_in(Some(epoch), id, folder, text, outbox, delivery)
    }

    fn prompt_in(
        &self,
        epoch: Option<u64>,
        id: &str,
        folder: &str,
        text: &str,
        outbox: &str,
        delivery: Delivery,
    ) -> Result<Route, RunError> {
        let live = self.inner.open(id, folder, &mut None, epoch)?;
        self.inner.until_loaded(&live)?;
        self.inner.prompt(&live, text, outbox, delivery)
    }

    pub fn cancel(&self, id: &str) {
        let Some(live) = self.inner.host(id) else {
            return;
        };
        let Ok(wire) = self.inner.wired(&live) else {
            return;
        };
        let (replies, working) = live.lock().cancel();
        wire.reply(replies);
        if working {
            wire.notify("session/cancel", json!({"sessionId": id}));
        }
    }

    pub fn take_back(&self, id: &str, outbox: &str) -> Result<bool, RunError> {
        Ok(self.retract(id, outbox)? == Retract::Taken)
    }

    pub fn retract(&self, id: &str, outbox: &str) -> Result<Retract, RunError> {
        let live = self.host(id)?;
        let params = json!({"sessionId": id, "outbox": outbox});
        let Some(result) = self.inner.take_back(&live, params, outbox)? else {
            return Ok(Retract::Taken);
        };
        let flag = |name: &str| result.get(name).and_then(Value::as_bool);
        Ok(match (flag("taken"), flag("seen")) {
            (Some(true), _) => Retract::Taken,
            (_, Some(false)) => Retract::Unseen,
            (_, Some(true)) => Retract::Kept,
            (_, None) => Retract::Unknown,
        })
    }

    pub fn set_option(&self, id: &str, option: &str, value: &str) -> Result<(), RunError> {
        self.set_option_within(id, option, value, Duration::MAX)
    }

    pub fn set_option_within(
        &self,
        id: &str,
        option: &str,
        value: &str,
        within: Duration,
    ) -> Result<(), RunError> {
        let started = Instant::now();
        let asked = self.ask_option(id, option, value, within)?;
        asked.wait(within.saturating_sub(started.elapsed()))
    }

    pub fn compacts(&self, id: &str) -> bool {
        self.inner.host(id).is_some_and(|l| l.lock().compacts())
    }

    pub fn compact(&self, id: &str, focus: &str) -> Result<(), RunError> {
        self.ask_compact(id, focus)?.wait()
    }

    pub fn ask_compact(&self, id: &str, focus: &str) -> Result<Compacting, RunError> {
        let live = self.inner.host(id).ok_or(RunError::Closing)?;
        self.settled(&live, self.inner.reply_wait)?;
        let wire = self.inner.wired(&live)?;
        let mut params = json!({"sessionId": id});
        if !focus.is_empty() {
            params["focus"] = json!(focus);
        }
        {
            let mut st = live.lock();
            st.usable()?;
            st.compaction_asked((self.inner.now)());
        }
        let (inner, host) = (self.inner.clone(), live.clone());
        let (tx, answer) = channel();
        wire.request(
            "session/compact",
            params,
            Box::new(move |result| {
                let outcome = compaction_outcome(result);
                let mut st = host.lock();
                let _ = tx.send(outcome.clone());
                st.compaction_answered((inner.now)(), outcome.err());
            }),
        );
        Ok(Compacting {
            live,
            answer,
            wait: self.inner.reply_wait,
        })
    }

    pub fn turn_runs(&self, id: &str) -> bool {
        self.inner.host(id).is_some_and(|l| l.lock().turn_runs())
    }

    pub(super) fn ask_option(
        &self,
        id: &str,
        option: &str,
        value: &str,
        within: Duration,
    ) -> Result<Asked, RunError> {
        let started = Instant::now();
        let live = self.inner.host(id).ok_or(RunError::Closing)?;
        self.settled(&live, within)?;
        let params = json!({"sessionId": id, "configId": option, "value": value});
        let (tx, answer) = channel();
        let left = within.saturating_sub(started.elapsed());
        let wire = if left < self.inner.wire_wait {
            live.wired(left).ok_or_else(late)?
        } else {
            self.inner.wired(&live)?
        };
        live.lock().check_option(option, value)?;
        let (host, option, value) = (live.clone(), option.to_string(), value.to_string());
        wire.request(
            "session/set_config_option",
            params,
            Box::new(move |result| {
                if let Ok(result) = &result {
                    let fresh = ConfigOption::parse(result.get("configOptions"));
                    host.lock().option_set(&option, &value, fresh);
                }
                let _ = tx.send(result.map(|_| ()));
            }),
        );
        Ok(Asked(answer))
    }

    fn settled(&self, live: &Arc<Live>, within: Duration) -> Result<(), RunError> {
        let wait = self.inner.timing.load_wait().min(within);
        let started = Instant::now();
        while live.lock().loading() {
            if started.elapsed() >= wait {
                return Err(late());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    pub fn answer_permission(
        &self,
        id: &str,
        rpc_id: &str,
        option: Option<&str>,
    ) -> Result<String, RunError> {
        let live = self.host(id)?;
        let wire = self.inner.wired(&live)?;
        let (outcome, reply) = live.lock().answer_permission(rpc_id, option)?;
        wire.reply(vec![reply]);
        Ok(outcome)
    }

    pub fn answer_ask(&self, id: &str, rpc_id: &str, answer: Option<&str>) -> Result<(), RunError> {
        let live = self.host(id)?;
        let wire = self.inner.wired(&live)?;
        let reply = live.lock().answer_ask(rpc_id, answer)?;
        wire.reply(vec![reply]);
        Ok(())
    }

    pub fn close(&self, id: &str) {
        if let Some(live) = self.inner.host(id) {
            self.inner.begin_close(&live);
        }
    }

    pub fn close_unless_working(&self, id: &str) -> Option<bool> {
        let live = self.inner.host(id)?;
        Some(self.inner.begin_close_unless_working(&live))
    }

    pub fn close_all(&self) {
        for live in self.inner.close_round() {
            self.inner.begin_close(&live);
        }
    }

    pub fn reap(&self) {
        let inner = &self.inner;
        let now = (inner.now)();
        let timing = inner.timing;
        for live in self.all() {
            let late = format!("{NAME} didn't answer in time.");
            let overdue = |st: &St| {
                st.overdue(now, timing.load) || st.compaction_overdue(now, timing.compact)
            };
            if inner.finish_if(&live, Some(late), overdue) {
                continue;
            }
            if live.unborn() {
                continue;
            }
            if live.is_closed() {
                inner.finish(&live, None);
                continue;
            }
            let Ok(wire) = inner.wired(&live) else {
                continue;
            };
            let reaped = live.lock().expire(now, &timing);
            if reaped.close {
                inner.shutdown(&live, wire, reaped.replies);
            } else {
                wire.reply(reaped.replies);
            }
        }
    }

    fn all(&self) -> Vec<Arc<Live>> {
        self.inner.lock_live().values().cloned().collect()
    }

    fn host(&self, id: &str) -> Result<Arc<Live>, RunError> {
        self.inner
            .host(id)
            .ok_or_else(|| RunError::Refused(format!("{NAME} session isn't open")))
    }

    pub fn is_open(&self, id: &str) -> bool {
        self.inner.host(id).is_some()
    }

    pub fn closing(&self, id: &str) -> bool {
        self.inner
            .host(id)
            .is_some_and(|l| !l.lock().phase().open())
    }

    pub fn stage(&self, id: &str) -> Option<Stage> {
        let live = self.inner.host(id)?;
        let st = live.lock();
        Some(if !st.phase().open() {
            Stage::Closing
        } else if st.loading() {
            Stage::Loading
        } else {
            Stage::Ready(st.config().to_vec())
        })
    }

    pub fn is_working(&self, id: &str) -> bool {
        self.inner.host(id).is_some_and(|l| l.lock().phase().turn())
    }

    pub fn hosts(&self) -> Vec<String> {
        let session = |l: &Arc<Live>| {
            let st = l.lock();
            let here = st.phase() != Phase::Gone;
            st.session().filter(|_| here).map(String::from)
        };
        self.all().iter().filter_map(session).collect()
    }

    pub fn permission(&self, id: &str) -> Option<Permission> {
        self.inner
            .host(id)
            .and_then(|l| l.lock().permission().cloned())
    }

    pub fn config(&self, id: &str) -> Vec<ConfigOption> {
        self.inner
            .host(id)
            .map(|l| l.lock().config().to_vec())
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "runner_compact_tests.rs"]
mod compact_tests;
#[cfg(test)]
#[path = "runner_dial_tests.rs"]
mod dial_tests;
#[cfg(test)]
#[path = "runner_gate_tests.rs"]
mod gate_tests;
#[cfg(test)]
#[path = "runner_lifecycle_tests.rs"]
mod lifecycle_tests;
#[cfg(test)]
#[path = "runner_order_tests.rs"]
mod order_tests;
#[cfg(test)]
#[path = "runner_race_tests.rs"]
mod race_tests;
#[cfg(test)]
#[path = "runner_reply_tests.rs"]
mod reply_tests;
#[cfg(test)]
#[path = "runner_seat_tests.rs"]
mod seat_tests;
#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "runner_turns_tests.rs"]
mod turns_tests;
