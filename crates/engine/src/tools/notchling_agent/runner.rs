use super::live::{cancelled, Inner};
use super::sink::{Change, Clock, Delivery, Pick, Route, RunError, Sink, Timing};
use crate::tools::acp::{ConfigOption, Permission, Spawner};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

const NAME: &str = "Notchling Agent";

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
                seq: AtomicUsize::new(0),
                reserved: AtomicUsize::new(0),
            }),
        }
    }

    pub fn start(&self, folder: &str, pick: &Pick) -> Result<String, RunError> {
        self.inner.start(folder, pick)
    }

    pub fn open(&self, id: &str, folder: &str) -> Result<(), RunError> {
        self.inner.open(id, folder).map(|_| ())
    }

    pub fn prompt(
        &self,
        id: &str,
        folder: &str,
        text: &str,
        outbox: &str,
        delivery: Delivery,
    ) -> Result<Route, RunError> {
        let inner = &self.inner;
        let live = inner.open(id, folder)?;
        let queued = {
            let mut st = live.lock();
            if st.closing {
                return Err(RunError::Closing);
            }
            if st.loaded {
                false
            } else {
                let (runner, l) = (inner.clone(), live.clone());
                let (text, outbox) = (text.to_string(), outbox.to_string());
                st.when_loaded.push(Box::new(move |failed| match failed {
                    None => {
                        if let Err(e) = runner.send_prompt(&l, &text, &outbox, delivery) {
                            runner.emit(
                                &l,
                                Change::TurnEnded {
                                    stop: None,
                                    error: Some(e.to_string()),
                                },
                            );
                        }
                    }
                    Some(error) => runner.emit(
                        &l,
                        Change::TurnEnded {
                            stop: None,
                            error: Some(error),
                        },
                    ),
                }));
                true
            }
        };
        if queued {
            return Ok(Route::Loading);
        }
        inner.send_prompt(&live, text, outbox, delivery)
    }

    pub fn cancel(&self, id: &str) {
        let Some(live) = self.inner.get(id) else {
            return;
        };
        let (permission, ask, working) = {
            let mut st = live.lock();
            (
                st.permission.take(),
                st.ask.take(),
                st.working && !st.closing,
            )
        };
        if let Some((p, _)) = permission {
            self.inner.gone_permission(&live, &p, "cancelled");
            live.conn.respond(&p.rpc_id, cancelled());
        }
        if let Some(a) = ask {
            self.inner.gone_ask(&live, &a.rpc_id, false);
            live.conn.respond(&a.rpc_id, json!({}));
        }
        if working {
            live.conn.notify("session/cancel", json!({"sessionId": id}));
        }
    }

    pub fn take_back(&self, id: &str, outbox: &str) -> Result<bool, RunError> {
        let live = self.host(id)?;
        let params = json!({"sessionId": id, "outbox": outbox});
        let result = self.inner.call(&live, "_notchling/take_back", params)?;
        Ok(result.get("taken").and_then(Value::as_bool) == Some(true))
    }

    pub fn set_option(&self, id: &str, option: &str, value: &str) -> Result<(), RunError> {
        let live = self.host(id)?;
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
        let params = json!({"sessionId": id, "configId": option, "value": value});
        let result = self
            .inner
            .call(&live, "session/set_config_option", params)?;
        {
            let mut st = live.lock();
            let fresh = ConfigOption::parse(result.get("configOptions"));
            if !fresh.is_empty() {
                st.config = fresh;
            } else if let Some(o) = st.config.iter_mut().find(|o| o.id == option) {
                o.current = value.to_string();
            }
        }
        self.inner.emit(&live, Change::Config);
        Ok(())
    }

    pub fn answer_permission(
        &self,
        id: &str,
        rpc_id: &str,
        option: Option<&str>,
    ) -> Result<String, RunError> {
        let live = self.host(id)?;
        let (permission, outcome) = {
            let mut st = live.lock();
            let waiting = st
                .permission
                .as_ref()
                .filter(|(p, _)| p.rpc_text() == rpc_id)
                .map(|(p, _)| p)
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
        let Some((permission, _)) = permission else {
            return Err(RunError::Refused("no permission is waiting".into()));
        };
        let result = match option {
            Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o}}),
            None => cancelled(),
        };
        self.inner.gone_permission(&live, &permission, &outcome);
        live.conn.respond(&permission.rpc_id, result);
        Ok(outcome)
    }

    pub fn answer_ask(&self, id: &str, rpc_id: &str, answer: Option<&str>) -> Result<(), RunError> {
        let live = self.host(id)?;
        let waiting = {
            let mut st = live.lock();
            let matches = st
                .ask
                .as_ref()
                .is_some_and(|a| crate::tools::acp::rpc_text(&a.rpc_id) == rpc_id);
            if matches {
                st.ask.take()
            } else {
                None
            }
        };
        let waiting = waiting
            .ok_or_else(|| RunError::Refused("no question with that id is waiting".into()))?;
        let result = match answer {
            Some(a) => json!({"answer": a}),
            None => json!({}),
        };
        self.inner
            .gone_ask(&live, &waiting.rpc_id, answer.is_some());
        live.conn.respond(&waiting.rpc_id, result);
        Ok(())
    }

    pub fn close(&self, id: &str) {
        if let Some(live) = self.inner.get(id) {
            self.inner.begin_close(&live);
        }
    }

    pub fn close_all(&self) {
        let all: Vec<_> = self.inner.lock_live().values().cloned().collect();
        for live in all {
            self.inner.begin_close(&live);
        }
    }

    pub fn reap(&self) {
        let inner = &self.inner;
        let now = (inner.now)();
        let timing = inner.timing;
        let all: Vec<_> = inner.lock_live().values().cloned().collect();
        for live in all {
            let (closing, hung, idle, stale_permission, stale_ask) = {
                let st = live.lock();
                (
                    st.closing,
                    !st.loaded && now - st.opened_at > timing.load,
                    st.idle() && now - st.last_used > timing.idle,
                    st.permission
                        .as_ref()
                        .is_some_and(|(_, at)| now - at > timing.permission),
                    st.ask
                        .as_ref()
                        .is_some_and(|a| now - a.since > timing.permission),
                )
            };
            if closing {
                continue;
            }
            if hung {
                inner.finish(&live, Some(format!("{NAME} didn't answer in time.")));
            } else if live.conn.is_closed() {
                inner.finish(&live, None);
            } else {
                if stale_permission {
                    self.deny(&live);
                }
                if stale_ask {
                    let ask = live.lock().ask.take();
                    if let Some(a) = ask {
                        inner.gone_ask(&live, &a.rpc_id, false);
                        live.conn.respond(&a.rpc_id, json!({}));
                    }
                }
                if idle {
                    inner.begin_close(&live);
                }
            }
        }
    }

    fn deny(&self, live: &Arc<super::live::Live>) {
        let waiting = live.lock().permission.take();
        let Some((p, _)) = waiting else {
            return;
        };
        let result = match p.options.iter().find(|o| o.kind.starts_with("reject")) {
            Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o.id}}),
            None => cancelled(),
        };
        self.inner.gone_permission(live, &p, "timeout");
        live.conn.respond(&p.rpc_id, result);
    }

    fn host(&self, id: &str) -> Result<Arc<super::live::Live>, RunError> {
        self.inner
            .get(id)
            .ok_or_else(|| RunError::Refused(format!("{NAME} session isn't open")))
    }

    pub fn is_open(&self, id: &str) -> bool {
        self.inner.get(id).is_some()
    }

    pub fn is_working(&self, id: &str) -> bool {
        self.inner.get(id).is_some_and(|l| l.lock().working)
    }

    pub fn hosts(&self) -> Vec<String> {
        self.inner.lock_live().keys().cloned().collect()
    }

    pub fn permission(&self, id: &str) -> Option<Permission> {
        self.inner
            .get(id)
            .and_then(|l| l.lock().permission.as_ref().map(|(p, _)| p.clone()))
    }

    pub fn config(&self, id: &str) -> Vec<ConfigOption> {
        self.inner
            .get(id)
            .map(|l| l.lock().config.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
#[path = "runner_race_tests.rs"]
mod race_tests;
#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
