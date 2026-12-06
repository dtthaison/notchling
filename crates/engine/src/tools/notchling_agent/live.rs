use super::sink::{Change, Clock, Delivery, Pick, Route, RunError, Sink, Timing, MAX_HOSTS};
use crate::tools::acp::{
    rpc_text, ConfigOption, Connection, Handler, Permission, Spawner, METHOD_NOT_FOUND,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

const NAME: &str = "Notchling Agent";
const REPLY_WAIT: Duration = Duration::from_secs(10);

pub(super) type Job = Box<dyn FnOnce(Option<String>) + Send>;

pub(super) struct Live {
    pub(super) conn: Connection,
    pub(super) st: Mutex<St>,
}

pub(super) struct Waiting {
    pub(super) rpc_id: Value,
    pub(super) since: f64,
}

#[derive(Default)]
pub(super) struct St {
    pub(super) session_id: Option<String>,
    pub(super) loaded: bool,
    pub(super) working: bool,
    pub(super) closing: bool,
    pub(super) config: Vec<ConfigOption>,
    pub(super) permission: Option<(Permission, f64)>,
    pub(super) ask: Option<Waiting>,
    pub(super) opened_at: f64,
    pub(super) last_used: f64,
    pub(super) when_loaded: Vec<Job>,
}

impl St {
    pub(super) fn idle(&self) -> bool {
        self.loaded
            && !self.working
            && !self.closing
            && self.permission.is_none()
            && self.ask.is_none()
    }
}

impl Live {
    pub(super) fn lock(&self) -> MutexGuard<'_, St> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(super) struct Inner {
    pub(super) spawner: Arc<dyn Spawner>,
    pub(super) binary: Option<String>,
    pub(super) sink: Arc<dyn Sink>,
    pub(super) now: Clock,
    pub(super) timing: Timing,
    pub(super) live: Mutex<HashMap<String, Arc<Live>>>,
    pub(super) seq: AtomicUsize,
    pub(super) reserved: AtomicUsize,
}

struct Slot(Arc<Inner>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.reserved.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(super) fn cancelled() -> Value {
    json!({"outcome": {"outcome": "cancelled"}})
}

impl Inner {
    pub(super) fn lock_live(&self) -> MutexGuard<'_, HashMap<String, Arc<Live>>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn get(&self, id: &str) -> Option<Arc<Live>> {
        self.lock_live().get(id).cloned()
    }

    pub(super) fn emit(&self, live: &Live, change: Change) {
        let id = live.lock().session_id.clone();
        if let Some(id) = id {
            self.sink.changed(&id, change);
        }
    }

    pub(super) fn call(&self, live: &Live, method: &str, params: Value) -> Result<Value, RunError> {
        let (tx, rx) = channel();
        live.conn.request(
            method,
            params,
            Box::new(move |result| {
                let _ = tx.send(result);
            }),
        );
        match rx.recv_timeout(REPLY_WAIT) {
            Ok(result) => result.map_err(RunError::Refused),
            Err(_) => Err(RunError::Refused(format!("{NAME} didn't answer in time."))),
        }
    }

    fn reserve(self: &Arc<Self>) -> Result<Slot, RunError> {
        let victim = {
            let map = self.lock_live();
            let open: Vec<&Arc<Live>> = map.values().filter(|l| !l.lock().closing).collect();
            let victim = if open.len() + self.reserved.load(Ordering::SeqCst) < MAX_HOSTS {
                None
            } else {
                let found = open
                    .into_iter()
                    .filter_map(|l| {
                        let st = l.lock();
                        st.idle().then(|| (st.last_used, l.clone()))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, l)| l);
                let found = found.ok_or(RunError::Full(MAX_HOSTS))?;
                found.lock().closing = true;
                Some(found)
            };
            self.reserved.fetch_add(1, Ordering::SeqCst);
            victim
        };
        if let Some(victim) = victim {
            self.shutdown(&victim);
        }
        Ok(Slot(self.clone()))
    }

    pub(super) fn begin_close(self: &Arc<Self>, live: &Arc<Live>) {
        {
            let mut st = live.lock();
            if st.closing {
                return;
            }
            st.closing = true;
        }
        self.shutdown(live);
    }

    fn shutdown(self: &Arc<Self>, live: &Arc<Live>) {
        self.settle(live);
        live.conn.close_input();
        let (runner, l) = (self.clone(), live.clone());
        let end = Instant::now() + Duration::from_secs_f64(self.timing.kill_after);
        std::thread::spawn(move || {
            while !l.conn.is_closed() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            runner.finish(&l, None);
        });
    }

    fn settle(&self, live: &Arc<Live>) {
        let (permission, ask) = {
            let mut st = live.lock();
            (st.permission.take(), st.ask.take())
        };
        if let Some((p, _)) = permission {
            self.gone_permission(live, &p, "cancelled");
            live.conn.respond(&p.rpc_id, cancelled());
        }
        if let Some(a) = ask {
            self.gone_ask(live, &a.rpc_id, false);
            live.conn.respond(&a.rpc_id, json!({}));
        }
    }

    pub(super) fn gone_permission(&self, live: &Live, p: &Permission, outcome: &str) {
        self.emit(
            live,
            Change::PermissionGone {
                rpc_id: p.rpc_text(),
                outcome: outcome.into(),
            },
        );
    }

    pub(super) fn gone_ask(&self, live: &Live, rpc_id: &Value, answered: bool) {
        self.emit(
            live,
            Change::AskGone {
                rpc_id: rpc_text(rpc_id),
                answered,
            },
        );
    }

    pub(super) fn finish(&self, live: &Arc<Live>, why: Option<String>) {
        let removed = {
            let mut map = self.lock_live();
            let key = map
                .iter()
                .find(|(_, l)| Arc::ptr_eq(l, live))
                .map(|(k, _)| k.clone());
            key.and_then(|k| map.remove(&k))
        };
        if removed.is_none() {
            return;
        }
        let (jobs, permission, ask) = {
            let mut st = live.lock();
            st.working = false;
            (
                std::mem::take(&mut st.when_loaded),
                st.permission.take(),
                st.ask.take(),
            )
        };
        live.conn.close();
        if let Some((p, _)) = permission {
            self.gone_permission(live, &p, "cancelled");
        }
        if let Some(a) = ask {
            self.gone_ask(live, &a.rpc_id, false);
        }
        let why = why.unwrap_or_else(|| format!("{NAME} stopped."));
        for job in jobs {
            job(Some(why.clone()));
        }
        self.emit(live, Change::Closed);
    }

    fn launch(
        self: &Arc<Self>,
        folder: &str,
        key: String,
        session_id: Option<String>,
    ) -> Result<(Arc<Live>, bool), RunError> {
        let binary = self.binary.clone().ok_or(RunError::NoBinary)?;
        let slot = self.reserve()?;
        let spawned = self
            .spawner
            .spawn(&binary, &["agent".to_string(), "acp".to_string()], folder)
            .map_err(|e| RunError::Start(format!("Couldn't start {NAME}: {e}")))?;
        let conn = Connection::new(spawned, NAME);
        let now = (self.now)();
        let live = Arc::new(Live {
            conn: conn.clone(),
            st: Mutex::new(St {
                session_id,
                opened_at: now,
                last_used: now,
                ..St::default()
            }),
        });
        {
            let mut map = self.lock_live();
            if let Some(existing) = map.get(&key).cloned() {
                drop(map);
                conn.close();
                return Ok((existing, false));
            }
            map.insert(key, live.clone());
            drop(slot);
        }
        conn.start(Arc::new(Wire {
            live: Arc::downgrade(&live),
            runner: Arc::downgrade(self),
        }));
        Ok((live, true))
    }

    fn initialize(
        self: &Arc<Self>,
        live: &Arc<Live>,
        then: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) {
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            "clientInfo": {"name": "Notchling", "version": "1"},
        });
        live.conn
            .request("initialize", params, Box::new(move |r| then(r.map(|_| ()))));
    }

    pub(super) fn open(self: &Arc<Self>, id: &str, folder: &str) -> Result<Arc<Live>, RunError> {
        if let Some(live) = self.get(id) {
            let mut st = live.lock();
            if st.closing {
                return Err(RunError::Closing);
            }
            st.last_used = (self.now)();
            drop(st);
            return Ok(live);
        }
        let (live, created) = self.launch(folder, id.to_string(), Some(id.to_string()))?;
        if !created {
            let closing = live.lock().closing;
            return if closing {
                Err(RunError::Closing)
            } else {
                Ok(live)
            };
        }
        let (runner, l, session, cwd) = (
            self.clone(),
            live.clone(),
            id.to_string(),
            folder.to_string(),
        );
        self.initialize(
            &live,
            Box::new(move |ready| match ready {
                Err(e) => runner.finish(&l, Some(e)),
                Ok(()) => {
                    let params = json!({"sessionId": session, "cwd": cwd, "mcpServers": []});
                    let (runner2, l2) = (runner.clone(), l.clone());
                    l.conn.request(
                        "session/load",
                        params,
                        Box::new(move |result| match result {
                            Ok(r) => runner2.loaded(&l2, &r),
                            Err(e) => runner2.finish(&l2, Some(e)),
                        }),
                    );
                }
            }),
        );
        Ok(live)
    }

    pub(super) fn start(self: &Arc<Self>, folder: &str, pick: &Pick) -> Result<String, RunError> {
        let key = format!("starting-{}", self.seq.fetch_add(1, Ordering::SeqCst));
        let (live, _) = self.launch(folder, key, None)?;
        let (tx, rx) = channel();
        let claimed = Arc::new(AtomicBool::new(false));
        let late = claimed.clone();
        let (runner, l, cwd, meta) = (
            self.clone(),
            live.clone(),
            folder.to_string(),
            pick.to_meta(),
        );
        self.initialize(
            &live,
            Box::new(move |ready| match ready {
                Err(e) => {
                    let _ = tx.send(Err(RunError::Start(e)));
                }
                Ok(()) => {
                    let params = json!({"cwd": cwd, "mcpServers": [], "_meta": meta});
                    let (runner2, l2) = (runner.clone(), l.clone());
                    l.conn.request(
                        "session/new",
                        params,
                        Box::new(move |result| {
                            let made = result.and_then(|r| {
                                let id = r.get("sessionId").and_then(Value::as_str);
                                id.map(|id| (id.to_string(), r.clone()))
                                    .ok_or_else(|| format!("{NAME} didn't start a session."))
                            });
                            let _ = tx.send(match made {
                                Ok(_) if late.swap(true, Ordering::SeqCst) => {
                                    l2.conn.close();
                                    Err(RunError::Start(format!("{NAME} didn't start in time.")))
                                }
                                Ok((id, r)) if runner2.rekey(&l2, &id) => {
                                    runner2.loaded(&l2, &r);
                                    Ok(id)
                                }
                                Ok(_) => Err(RunError::Start(format!("{NAME} was closed."))),
                                Err(e) => Err(RunError::Start(e)),
                            });
                        }),
                    );
                }
            }),
        );
        let wait = Duration::from_secs_f64(self.timing.load);
        match rx.recv_timeout(wait) {
            Ok(Ok(id)) => Ok(id),
            Ok(Err(e)) => {
                self.finish(&live, Some(e.to_string()));
                Err(e)
            }
            Err(_) if claimed.swap(true, Ordering::SeqCst) => match rx.recv_timeout(REPLY_WAIT) {
                Ok(result) => result,
                Err(_) => Err(RunError::Start(format!("{NAME} didn't start in time."))),
            },
            Err(_) => {
                self.finish(&live, None);
                Err(RunError::Start(format!("{NAME} didn't start in time.")))
            }
        }
    }

    fn rekey(&self, live: &Arc<Live>, id: &str) -> bool {
        let mut map = self.lock_live();
        let key = map
            .iter()
            .find(|(_, l)| Arc::ptr_eq(l, live))
            .map(|(k, _)| k.clone());
        let Some(key) = key else {
            return false;
        };
        if map.contains_key(id) {
            return false;
        }
        map.remove(&key);
        live.lock().session_id = Some(id.to_string());
        map.insert(id.to_string(), live.clone());
        true
    }

    fn loaded(&self, live: &Arc<Live>, result: &Value) {
        let (jobs, closing) = {
            let mut st = live.lock();
            let closing = st.closing;
            if !closing {
                st.loaded = true;
                st.last_used = (self.now)();
                st.config = ConfigOption::parse(result.get("configOptions"));
            }
            (std::mem::take(&mut st.when_loaded), closing)
        };
        if closing {
            for job in jobs {
                job(Some(RunError::Closing.to_string()));
            }
            return;
        }
        self.emit(live, Change::Started);
        for job in jobs {
            job(None);
        }
    }

    pub(super) fn send_prompt(
        self: &Arc<Self>,
        live: &Arc<Live>,
        text: &str,
        outbox: &str,
        delivery: Delivery,
    ) -> Result<Route, RunError> {
        let route = {
            let mut st = live.lock();
            if st.closing {
                return Err(RunError::Closing);
            }
            st.last_used = (self.now)();
            if st.working {
                match delivery {
                    Delivery::Queue => Route::Queue,
                    Delivery::Steer => Route::Steer,
                }
            } else {
                st.working = true;
                Route::Prompt
            }
        };
        let id = live.lock().session_id.clone().unwrap_or_default();
        match route {
            Route::Prompt => {
                self.emit(live, Change::Working);
                let (runner, l) = (self.clone(), live.clone());
                live.conn.request(
                    "session/prompt",
                    json!({"sessionId": id, "prompt": [{"type": "text", "text": text}], "_meta": {"outbox": outbox}}),
                    Box::new(move |result| runner.turn_done(&l, result)),
                );
            }
            _ => {
                let method = match route {
                    Route::Steer => "_notchling/steer",
                    _ => "_notchling/queue",
                };
                live.conn.request(
                    method,
                    json!({"sessionId": id, "text": text, "outbox": outbox}),
                    Box::new(|_| {}),
                );
            }
        }
        Ok(route)
    }

    fn turn_done(&self, live: &Arc<Live>, result: Result<Value, String>) {
        let (permission, ask) = {
            let mut st = live.lock();
            st.working = false;
            st.last_used = (self.now)();
            (st.permission.take(), st.ask.take())
        };
        if let Some((p, _)) = permission {
            self.gone_permission(live, &p, "cancelled");
        }
        if let Some(a) = ask {
            self.gone_ask(live, &a.rpc_id, false);
        }
        let (stop, error) = match result {
            Ok(r) => (
                r.get("stopReason")
                    .and_then(Value::as_str)
                    .map(String::from),
                None,
            ),
            Err(e) => (None, Some(e)),
        };
        self.emit(live, Change::TurnEnded { stop, error });
    }
}

pub(super) struct Wire {
    live: Weak<Live>,
    runner: Weak<Inner>,
}

impl Wire {
    fn both(&self) -> Option<(Arc<Live>, Arc<Inner>)> {
        Some((self.live.upgrade()?, self.runner.upgrade()?))
    }
}

impl Handler for Wire {
    fn notification(&self, method: &str, params: &Value) {
        let Some((live, runner)) = self.both() else {
            return;
        };
        let Some(update) = params.get("update").filter(|u| u.is_object()) else {
            return;
        };
        if method != "session/update" {
            return;
        }
        let change = {
            let mut st = live.lock();
            match update.get("sessionUpdate").and_then(Value::as_str) {
                Some("config_option_update") => {
                    let fresh = ConfigOption::parse(update.get("configOptions"));
                    (!fresh.is_empty()).then(|| {
                        st.config = fresh;
                        Change::Config
                    })
                }
                _ if st.loaded => {
                    st.last_used = (runner.now)();
                    Some(Change::Chunk)
                }
                _ => None,
            }
        };
        if let Some(change) = change {
            runner.emit(&live, change);
        }
    }

    fn request(&self, id: &Value, method: &str, params: &Value) {
        let Some((live, runner)) = self.both() else {
            return;
        };
        let now = (runner.now)();
        if live.lock().closing || live.conn.is_closed() {
            return;
        }
        match method {
            "session/request_permission" => {
                let Some(permission) = Permission::parse(id, params) else {
                    live.conn
                        .respond_error(id, METHOD_NOT_FOUND, "Not supported");
                    return;
                };
                let old = live.lock().permission.take();
                if let Some((old, _)) = old {
                    runner.gone_permission(&live, &old, "cancelled");
                    live.conn.respond(&old.rpc_id, cancelled());
                }
                {
                    let mut st = live.lock();
                    if st.closing || live.conn.is_closed() {
                        return;
                    }
                    st.permission = Some((permission.clone(), now));
                }
                runner.emit(&live, Change::Permission(Box::new(permission)));
            }
            "_notchling/ask" => {
                let question = params
                    .get("question")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let options = params
                    .get("options")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|o| o.as_str().map(String::from))
                    .collect();
                let old = live.lock().ask.take();
                if let Some(old) = old {
                    runner.gone_ask(&live, &old.rpc_id, false);
                    live.conn.respond(&old.rpc_id, json!({}));
                }
                {
                    let mut st = live.lock();
                    if st.closing || live.conn.is_closed() {
                        return;
                    }
                    st.ask = Some(Waiting {
                        rpc_id: id.clone(),
                        since: now,
                    });
                }
                runner.emit(
                    &live,
                    Change::Ask {
                        rpc_id: rpc_text(id),
                        question,
                        options,
                    },
                );
            }
            _ => live
                .conn
                .respond_error(id, METHOD_NOT_FOUND, "Not supported"),
        }
    }

    fn exit(&self, message: Option<String>) {
        if let Some((live, runner)) = self.both() {
            runner.finish(&live, message);
        }
    }
}
