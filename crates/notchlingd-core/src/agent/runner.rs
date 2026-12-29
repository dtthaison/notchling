use crate::acting::{Acting, ACTING_OFF};
use crate::acting_ops::{bad, switch_off, Room};
use crate::agent_launch::Pick;
use crate::agent_sink::AgentSink;
use crate::command_routes;
use crate::layout::Layout;
use crate::outbox_ops::OutboxOps;
use crate::outbox_runners::Back;
use crate::session_directory::Offered;
use crate::vault_ops::VaultOps;
use notchling_agent::defaults::IDLE_KEY;
use notchling_agent::endpoints::{Registry, FILE};
use notchling_engine::settings::Settings;
use notchling_engine::tools::acp::{RealSpawner, Spawned, Spawner};
use notchling_engine::tools::notchling_agent::list::{self as agent_list, ROW_PREFIX};
use notchling_engine::tools::notchling_agent::{
    Compacting, Delivery, Pick as HostPick, Retract, Route, RunError, Runner, Stage, Timing,
};
use notchling_engine::transcript::agent as agent_transcript;
use notchling_engine::transcript::agent::landed::{landed, Landed};
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale as t;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub const KEY_VAR: &str = "NOTCHLING_AGENT_HOST_KEY";
pub const KEY_ENTRY_VAR: &str = "NOTCHLING_AGENT_HOST_KEY_ENTRY";
pub const IDLE_DEFAULT_MINUTES: i64 = 10;
const IDLE_MAX_MINUTES: i64 = 120;
const CLOSE_WAIT: Duration = Duration::from_secs(10);
const CLOSE_GRACE: Duration = Duration::from_secs(3);
const SET_TRIES: usize = 2;
const CLOSING: &str = "That session is closing. Try again in a moment.";
const NOT_HOSTED: &str = "That session isn't running in Notchling.";
const KEY_COMMAND: &str = "notchling agent acp --endpoint";

thread_local! {
    static ENDPOINT: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub struct Key {
    pub entry: String,
    pub value: Zeroizing<String>,
}

pub trait KeySource: Send + Sync {
    fn release(&self, endpoint: &str, folder: &str) -> Result<Option<Key>, ApiError>;

    fn record(&self, _endpoint: &str, _key: &Key, _folder: &str) -> bool {
        true
    }

    fn unstarted(&self, _endpoint: &str, _key: &Key, _folder: &str) {}
}

pub struct VaultKeys {
    pub vault: Arc<VaultOps>,
    pub endpoints: PathBuf,
}

impl KeySource for VaultKeys {
    fn release(&self, endpoint: &str, folder: &str) -> Result<Option<Key>, ApiError> {
        let registry = Registry::load(&self.endpoints)
            .map_err(|e| ApiError::new(ErrorCode::Failed, e.to_string()))?;
        let Some(entry) = registry.get(endpoint).and_then(|row| row.entry.clone()) else {
            return Ok(None);
        };
        let command = format!("{KEY_COMMAND} {endpoint}");
        let value = self.vault.release_host_key(&entry, folder, &command)?;
        Ok(Some(Key { entry, value }))
    }

    fn record(&self, endpoint: &str, key: &Key, folder: &str) -> bool {
        let command = format!("{KEY_COMMAND} {endpoint}");
        self.vault.note_host_key(&key.entry, folder, &command, true)
    }

    fn unstarted(&self, endpoint: &str, key: &Key, folder: &str) {
        let command = format!("{KEY_COMMAND} {endpoint}");
        self.vault
            .note_host_key(&key.entry, folder, &command, false);
    }
}

struct HostSpawner {
    inner: Arc<dyn Spawner>,
    keys: Arc<dyn KeySource>,
    acting: Arc<Acting>,
}

impl Spawner for HostSpawner {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        self.spawn_while(program, args, folder, &|| true)
    }

    fn spawn_while(
        &self,
        program: &str,
        args: &[String],
        folder: &str,
        wanted: &dyn Fn() -> bool,
    ) -> Result<Spawned, String> {
        let stopped = || !self.acting.is_on() || !wanted();
        if stopped() {
            return Err(ACTING_OFF.to_string());
        }
        let mut env: Vec<(String, String)> = Vec::new();
        let endpoint = ENDPOINT.with(|e| e.borrow().clone());
        let mut released: Option<(String, Key)> = None;
        if let Some(endpoint) = endpoint {
            match self.keys.release(&endpoint, folder) {
                Ok(Some(key)) => {
                    if stopped() {
                        self.keys.unstarted(&endpoint, &key, folder);
                        return Err(ACTING_OFF.to_string());
                    }
                    if !self.keys.record(&endpoint, &key, folder) {
                        return Err("The use of the key could not be recorded.".to_string());
                    }
                    released = Some((endpoint, key));
                }
                Ok(None) => {}
                Err(e) => return Err(e.message),
            }
        }
        if stopped() {
            if let Some((endpoint, key)) = &released {
                self.keys.unstarted(endpoint, key, folder);
            }
            return Err(ACTING_OFF.to_string());
        }
        if let Some((_, key)) = &released {
            env.push((KEY_VAR.to_string(), key.value.to_string()));
            env.push((KEY_ENTRY_VAR.to_string(), key.entry.clone()));
        }
        let spawned = self.inner.spawn_with_env(program, args, folder, &env);
        for (_, value) in env.iter_mut() {
            zeroize::Zeroize::zeroize(value);
        }
        if let (Err(_), Some((endpoint, key))) = (&spawned, &released) {
            self.keys.unstarted(endpoint, key, folder);
        }
        spawned
    }
}

pub(crate) type Check<'a> = &'a dyn Fn() -> Result<(), ApiError>;

pub(crate) fn close_wait(timing: &Timing) -> Duration {
    timing
        .kill_wait()
        .saturating_add(CLOSE_GRACE)
        .max(CLOSE_WAIT)
}

pub(crate) fn option_wait(timing: &Timing) -> Duration {
    timing.load_wait().saturating_add(close_wait(timing))
}

pub struct HostSetup {
    pub home: PathBuf,
    pub trash: PathBuf,
    pub binary: Option<String>,
    pub timing: Timing,
}

pub struct AgentHosts {
    pub runner: Runner,
    acting: Arc<Acting>,
    pub(crate) setup: HostSetup,
    pub(crate) sink: Arc<AgentSink>,
    gate: RwLock<()>,
    sessions: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    outbox: OnceLock<Arc<OutboxOps>>,
}

fn run_error(e: RunError) -> ApiError {
    match e {
        RunError::Refused(why) | RunError::Start(why) => ApiError::new(ErrorCode::Failed, why),
        other => ApiError::new(ErrorCode::Failed, other.to_string()),
    }
}

pub(crate) fn bare(id: &str) -> &str {
    id.strip_prefix(ROW_PREFIX).unwrap_or(id)
}

struct Scope;

impl Drop for Scope {
    fn drop(&mut self) {
        ENDPOINT.with(|e| *e.borrow_mut() = None);
    }
}

fn endpoint_scope<R>(endpoint: Option<String>, then: impl FnOnce() -> R) -> R {
    ENDPOINT.with(|e| *e.borrow_mut() = endpoint);
    let _scope = Scope;
    then()
}

pub fn idle_timing(data_dir: &Path) -> Timing {
    let minutes = Settings::open(&data_dir.join("settings.json"))
        .ok()
        .and_then(|s| s.get_i64(IDLE_KEY))
        .unwrap_or(IDLE_DEFAULT_MINUTES)
        .clamp(1, IDLE_MAX_MINUTES);
    Timing {
        idle: minutes as f64 * 60.0,
        ..Timing::default()
    }
}

impl AgentHosts {
    pub fn new(
        acting: Arc<Acting>,
        room: Arc<dyn Room>,
        spawner: Arc<dyn Spawner>,
        keys: Arc<dyn KeySource>,
        setup: HostSetup,
    ) -> Arc<AgentHosts> {
        let spawner = Arc::new(HostSpawner {
            inner: spawner,
            keys,
            acting: acting.clone(),
        });
        let sink = Arc::new(AgentSink::new(room));
        let runner = Runner::new(
            spawner,
            setup.binary.clone(),
            sink.clone(),
            Arc::new(crate::agy_sink::now_secs),
            setup.timing,
        );
        #[cfg(unix)]
        let runner = runner.with_dial(Arc::new(
            notchling_engine::tools::notchling_agent::socket::SocketDial::new(&setup.home),
        ));
        Arc::new(AgentHosts {
            runner,
            acting,
            setup,
            sink,
            gate: RwLock::new(()),
            sessions: Mutex::new(HashMap::new()),
            outbox: OnceLock::new(),
        })
    }

    pub fn attach_outbox(&self, outbox: Arc<OutboxOps>) {
        let _ = self.outbox.set(outbox);
    }

    pub fn is_row_running(&self, id: &str) -> bool {
        id.strip_prefix(ROW_PREFIX)
            .is_some_and(|s| self.runner.is_working(s))
    }

    fn stop_before(&self, id: &str) -> Option<crate::control_stops::StopBefore> {
        let row = format!("{ROW_PREFIX}{}", bare(id));
        crate::control_stops::stop_before_in(self.outbox.get().map(Arc::as_ref), &row)
    }

    fn clear_stop_after(&self, id: &str, before: Option<crate::control_stops::StopBefore>) {
        let row = format!("{ROW_PREFIX}{}", bare(id));
        crate::control_stops::clear_stop_after_in(self.outbox.get().map(Arc::as_ref), &row, before);
    }

    pub fn for_daemon(
        layout: &Layout,
        acting: Arc<Acting>,
        room: Arc<dyn Room>,
        vault: Arc<VaultOps>,
    ) -> Arc<AgentHosts> {
        let binary = std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().into_owned());
        AgentHosts::new(
            acting,
            room,
            Arc::new(RealSpawner::new(&layout.home())),
            Arc::new(VaultKeys {
                vault,
                endpoints: layout.data_dir.join(FILE),
            }),
            HostSetup {
                home: layout.agent_dir(),
                trash: layout.home().join(".Trash"),
                binary,
                timing: idle_timing(&layout.data_dir),
            },
        )
    }

    pub(crate) fn session_lock(&self, id: &str) -> Arc<Mutex<()>> {
        let mut map = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        map.retain(|_, lock| Arc::strong_count(lock) > 1);
        map.entry(id.to_string()).or_default().clone()
    }

    pub(crate) fn admit(&self) -> Result<u64, ApiError> {
        let _gate = self.gate.read().unwrap_or_else(PoisonError::into_inner);
        if !self.acting.is_on() {
            return Err(switch_off("acting", ACTING_OFF));
        }
        Ok(self.runner.epoch())
    }

    pub(crate) fn settled<T>(&self, epoch: u64, made: Result<T, RunError>) -> Result<T, ApiError> {
        if self.runner.epoch() != epoch || !self.acting.is_on() {
            return Err(switch_off("acting", ACTING_OFF));
        }
        made.map_err(run_error)
    }

    pub fn start(&self, folder: &str, pick: &Pick) -> Result<String, ApiError> {
        let epoch = self.admit()?;
        let host = HostPick {
            endpoint: pick.endpoint.clone(),
            model: Some(pick.model.clone()),
            mode: Some(pick.mode.clone()),
            network: pick.network,
            ..HostPick::default()
        };
        let made = endpoint_scope(Some(pick.endpoint.clone()), || {
            self.runner.start_at(epoch, folder, &host)
        });
        self.settled(epoch, made)
    }

    fn meta_of(&self, id: &str) -> Result<(PathBuf, agent_transcript::Meta), ApiError> {
        let path = agent_list::find(&self.setup.home, id)
            .ok_or_else(|| bad("No such session.").with_reason("no_session"))?;
        let meta = agent_transcript::meta(&path.to_string_lossy())
            .ok_or_else(|| bad("No such session.").with_reason("no_session"))?;
        Ok((path, meta))
    }

    pub fn open(&self, id: &str) -> Result<(), ApiError> {
        let epoch = self.admit()?;
        let id = bare(id);
        let before = self.stop_before(id);
        let lock = self.session_lock(id);
        let _one = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, meta) = self.meta_of(id)?;
        let endpoint = Some(meta.endpoint.clone()).filter(|e| !e.is_empty());
        let made = endpoint_scope(endpoint, || self.runner.open_at(epoch, id, &meta.cwd));
        self.settled(epoch, made)?;
        self.clear_stop_after(id, before);
        Ok(())
    }

    pub fn known(&self, id: &str) -> bool {
        agent_list::find(&self.setup.home, bare(id)).is_some()
    }

    pub fn prompt(
        &self,
        id: &str,
        text: &str,
        outbox: &str,
        delivery: Delivery,
    ) -> Result<Route, ApiError> {
        let epoch = self.admit()?;
        let id = bare(id);
        let before = self.stop_before(id);
        let lock = self.session_lock(id);
        let _one = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, meta) = self.meta_of(id)?;
        let endpoint = Some(meta.endpoint.clone()).filter(|e| !e.is_empty());
        let made = endpoint_scope(endpoint, || {
            self.runner
                .prompt_at(epoch, id, &meta.cwd, text, outbox, delivery)
        });
        let done = self.settled(epoch, made)?;
        self.clear_stop_after(id, before);
        Ok(done)
    }

    pub fn take_back(&self, id: &str, outbox: &str) -> Result<Back, ApiError> {
        let id = bare(id);
        let asked = match self.runner.is_open(id) {
            true => Some(self.runner.retract(id, outbox)),
            false => None,
        };
        let seen = match asked {
            Some(Ok(Retract::Taken)) => return Ok(Back::Taken),
            Some(Ok(Retract::Unseen)) => return Ok(Back::Absent),
            Some(Err(e)) if self.runner.is_open(id) => return Err(run_error(e)),
            Some(Ok(Retract::Kept)) => Some(true),
            Some(Ok(Retract::Unknown)) => Some(false),
            Some(Err(_)) | None => None,
        };
        Ok(match (self.landed(id, outbox), seen) {
            (Landed::Dropped | Landed::Lost, _) | (Landed::Queued, None) => Back::Absent,
            (Landed::No, Some(false) | None) => Back::Absent,
            (Landed::Taken, _) | (Landed::Queued, Some(_)) => Back::Delivered,
            (Landed::No, Some(true)) => Back::Delivered,
        })
    }

    pub fn landed(&self, id: &str, outbox: &str) -> Landed {
        agent_list::find(&self.setup.home, bare(id))
            .map_or(Landed::No, |path| landed(&path.to_string_lossy(), outbox))
    }

    pub fn is_open(&self, id: &str) -> bool {
        self.runner.is_open(bare(id))
    }

    #[cfg(unix)]
    pub fn answers(&self, id: &str) -> bool {
        use notchling_engine::tools::notchling_agent::socket::{reach, Reach};
        !matches!(reach(&self.setup.home, bare(id)), Reach::Absent)
    }

    #[cfg(not(unix))]
    pub fn answers(&self, _id: &str) -> bool {
        false
    }

    pub fn is_working(&self, id: &str) -> bool {
        self.runner.is_working(bare(id))
    }

    pub fn interrupt(&self, id: &str) -> Result<Value, ApiError> {
        let id = bare(id);
        if !self.runner.is_open(id) {
            return Err(bad(NOT_HOSTED).with_reason("usage"));
        }
        if !self.runner.is_working(id) {
            return Err(bad("the session isn't working, so there's nothing to stop"));
        }
        self.runner.cancel(id);
        Ok(json!({"sent": true}))
    }

    pub fn compact(&self, id: &str, focus: &str) -> Result<(), ApiError> {
        let epoch = self.admit()?;
        let id = bare(id);
        if !self.runner.is_open(id) && self.known(id) {
            crate::control_stops::with_stopper(
                crate::control_stops::StopBy::Agent { session: None },
                || self.open(id),
            )?;
        }
        let lock = self.session_lock(id);
        let asked = {
            let _one = lock.lock().unwrap_or_else(PoisonError::into_inner);
            match self.runner.compact_offered(id) {
                Ok(true) => {}
                Ok(false) | Err(RunError::Closing) => return Err(command_routes::unavailable()),
                Err(e) => return self.settled(epoch, Err(e)),
            }
            if self.runner.is_working(id) {
                return Err(bad(t::chat::slash_compact_busy()).with_reason("busy"));
            }
            self.runner.ask_compact(id, focus)
        };
        let made = asked.and_then(Compacting::wait);
        self.settled(epoch, made)?;
        Ok(())
    }

    pub fn stop(&self, id: &str) -> Result<Value, ApiError> {
        let id = bare(id);
        let lock = self.session_lock(id);
        let _one = lock.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.runner.is_open(id) {
            return Err(bad(NOT_HOSTED).with_reason("usage"));
        }
        self.runner.close(id);
        Ok(json!({"stopped": true}))
    }

    pub fn removing<R>(&self, id: &str, then: impl FnOnce() -> R) -> Result<R, ApiError> {
        let id = bare(id);
        let lock = self.session_lock(id);
        let _one = lock.lock().unwrap_or_else(PoisonError::into_inner);
        self.close_idle_and_wait(id)?;
        Ok(then())
    }

    pub fn close_for_remove(&self, id: &str) -> Result<(), ApiError> {
        self.removing(id, || ())
    }

    fn close_idle_and_wait(&self, id: &str) -> Result<(), ApiError> {
        match self.runner.close_unless_working(id) {
            None => return Ok(()),
            Some(false) => {
                return Err(bad("That session is still running.").with_reason("usage"));
            }
            Some(true) => {}
        }
        let end = Instant::now() + CLOSE_WAIT;
        while self.runner.is_open(id) {
            if Instant::now() >= end {
                return Err(ApiError::new(
                    ErrorCode::Failed,
                    "That session didn't close in time.",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    pub fn state(&self, id: &str) -> Value {
        let bare = bare(id);
        let options: Vec<Value> = self
            .runner
            .config(bare)
            .iter()
            .map(|o| o.to_json())
            .collect();
        let mut state = json!({
            "id": format!("{ROW_PREFIX}{bare}"),
            "open": self.runner.is_open(bare),
            "working": self.runner.is_working(bare),
            "options": options,
        });
        if self.runner.compacting(bare) {
            state["compacting"] = json!(true);
        }
        if self.runner.can_compact(bare) {
            state["compact"] = json!(true);
        }
        if matches!(self.runner.stage(bare), Some(Stage::Loading)) {
            state["loading"] = json!(true);
        }
        state
    }

    pub fn compacting(&self, id: &str) -> bool {
        self.runner.compacting(bare(id))
    }

    fn gave_up(&self, epoch: u64) -> ApiError {
        match self.settled(epoch, Ok::<(), RunError>(())) {
            Err(off) => off,
            Ok(()) => ApiError::new(ErrorCode::Failed, CLOSING),
        }
    }

    pub(crate) fn set_or_save(
        &self,
        id: &str,
        option: &str,
        value: &str,
        save: &dyn Fn(Check, bool) -> Result<(), ApiError>,
    ) -> Result<bool, ApiError> {
        let epoch = self.admit()?;
        let id = bare(id);
        let on = || self.settled(epoch, Ok::<(), RunError>(()));
        let limit = option_wait(&self.setup.timing);
        let started = Instant::now();
        let (mut tries, mut hosted) = (0, false);
        loop {
            let ready = {
                let lock = self.session_lock(id);
                let _one = lock.lock().unwrap_or_else(PoisonError::into_inner);
                match self.runner.stage(id) {
                    None => {
                        on()?;
                        save(&on, hosted)?;
                        return Ok(false);
                    }
                    Some(stage) => !matches!(stage, Stage::Closing),
                }
            };
            hosted = true;
            if started.elapsed() >= limit || (ready && tries == SET_TRIES) {
                return Err(self.gave_up(epoch));
            }
            if !ready {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            tries += 1;
            let left = limit.saturating_sub(started.elapsed());
            match self.runner.set_option_within(id, option, value, left) {
                Err(RunError::Closing) => {}
                made => return self.settled(epoch, made).map(|()| true),
            }
        }
    }

    pub fn models(&self, id: &str) -> Offered {
        match self.runner.stage(bare(id)) {
            None | Some(Stage::Closing) => Offered::Closed,
            Some(Stage::Loading) => Offered::Loading,
            Some(Stage::Ready(options)) => {
                let model = options.iter().find(|o| o.id == "model");
                let values = model.map(|m| m.values.iter().map(|v| v.value.clone()).collect());
                Offered::Live(values.unwrap_or_default())
            }
        }
    }

    pub fn hosts(&self) -> Vec<String> {
        self.runner.hosts()
    }

    pub fn busy_turn(&self, row: &str) -> bool {
        row.starts_with(ROW_PREFIX) && self.is_working(row)
    }

    pub fn working(&self) -> Vec<String> {
        self.hosts()
            .iter()
            .filter(|id| self.runner.turn_runs(bare(id)))
            .map(|id| format!("{ROW_PREFIX}{}", bare(id)))
            .collect()
    }

    pub fn attach_catalog(self: &Arc<Self>, catalog: Arc<crate::catalog_ops::CatalogService>) {
        let hosts = Arc::downgrade(self);
        self.sink.on_options(Arc::new(move |session: &str| {
            if let Some(hosts) = hosts.upgrade() {
                catalog.merge_options(
                    notchling_engine::catalog::Tool::Notchling,
                    &hosts.runner.config(bare(session)),
                );
            }
        }));
    }

    pub fn acting_off(&self) {
        let _gate = self.gate.write().unwrap_or_else(PoisonError::into_inner);
        self.runner.close_all();
    }

    pub fn reap(&self) {
        self.runner.reap();
    }

    pub fn close(&self) {
        self.runner.close_all();
    }
}

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "runner_tests.rs"]
pub mod tests;

#[cfg(test)]
#[path = "runner_takeback_tests.rs"]
mod takeback_tests;

#[cfg(test)]
#[path = "runner_races_tests.rs"]
mod races;
