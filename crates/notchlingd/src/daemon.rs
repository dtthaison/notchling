use crate::acting::{file_says_on, SETTINGS_NAME};
use crate::acting_ops::Room;
pub use crate::daemon_wiring::{Ops, Wired};
use crate::daemon_wiring_setup::{bridge_listen, BRIDGE_PORTS_ENV};
pub use crate::late_room::LateRoom;
use crate::layout::Layout;
use crate::log_activity::Publish;
use crate::log_bus::wall_ms;
use crate::log_checks::InboxWarnings;
use crate::log_ops::LogOps;
use crate::log_rotate::{StderrLog, CHECK_EVERY};
use crate::log_start;
use crate::outbox_over::JobsOver;
use crate::signals;
use notchling_bridge::net::ports as bridge_ports;
use notchling_engine::logs::KeyStore;
use notchling_engine::machines::roots::MachineRoots;
use notchling_engine::organizations::Organizations;
use notchling_engine::sessions::fresh::Over;
use notchling_engine::sessions::{config_dirs, names, Agent, ExitedStore, Monitor, Probes};
use notchling_engine::settings::KeepFinished;
use notchling_events::kinds::choices::SwitchName;
use notchling_events::kinds::diagnostics::OrganizationsChecked;
use notchling_events::kinds::security::{
    DaemonReplaced, DaemonStopped, StopCause, SwitchCause, SwitchChanged,
};
use notchling_events::spec::Outcome;
use notchling_events::{Count, Emit, Event, Millis};
use notchling_local_api::descriptors;
use notchling_local_api::lock::InstanceLock;
use notchling_local_api::restarts::Restarts;
use notchling_local_api::spawn::in_cargo_target;
use notchling_local_api::tier::installed_app_paths;
use notchling_local_api::{Allowlist, Handler, Limits, Server, ServerConfig, APP_TIER_PATHS_ENV};
use notchling_platform::watch::{Batch, WatchConfig, Watcher};
use notchling_work::checks::pids::Pids;
use serde_json::Value;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[path = "open_files.rs"]
mod open_files;

pub const RESCAN_EVERY: Duration = Duration::from_secs(5);

pub const FIRST_LIST_WAIT: Duration = Duration::from_secs(4);

pub fn replaced_pid(said: Option<std::ffi::OsString>) -> Option<u32> {
    said?.to_str()?.parse().ok().filter(|pid| *pid > 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BridgeListen {
    pub lan: u16,
    pub tunnel: u16,
    pub loopback_only: bool,
}

impl From<(u16, u16)> for BridgeListen {
    fn from((lan, tunnel): (u16, u16)) -> BridgeListen {
        BridgeListen {
            lan,
            tunnel,
            loopback_only: false,
        }
    }
}

#[derive(Debug)]
pub enum DaemonError {
    AlreadyRunning(PathBuf),
    ServedNobody,
    HeardNobody(io::Error),
    Io(io::Error),
}

impl std::fmt::Display for DaemonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DaemonError::AlreadyRunning(socket) => {
                write!(f, "a notchling daemon already serves {}", socket.display())
            }
            DaemonError::ServedNobody => {
                write!(f, "the daemon closed every connection it got, so it ends")
            }
            DaemonError::HeardNobody(e) => {
                write!(
                    f,
                    "the daemon lost the socket it listens on ({e}), so it ends"
                )
            }
            DaemonError::Io(e) => write!(f, "{e}"),
        }
    }
}

pub struct FirstScan {
    done: Mutex<bool>,
    landed: Condvar,
}

impl FirstScan {
    pub fn pending() -> Arc<FirstScan> {
        Arc::new(FirstScan {
            done: Mutex::new(false),
            landed: Condvar::new(),
        })
    }

    pub fn open() -> Arc<FirstScan> {
        let first = FirstScan::pending();
        first.finish();
        first
    }

    pub fn finish(&self) {
        *self.done.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.landed.notify_all();
    }

    pub fn wait(&self, within: Duration) -> bool {
        let guard = self.done.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = self
            .landed
            .wait_timeout_while(guard, within, |done| !*done)
            .unwrap_or_else(|e| e.into_inner());
        *guard
    }
}

struct Lister {
    layout: Layout,
    monitor: Monitor,
    over: JobsOver,
}

pub(crate) fn completed_window_ms(layout: &Layout) -> i64 {
    if layout.fixture {
        i64::MAX / 4
    } else {
        KeepFinished::window_ms_in(&layout.data_dir)
    }
}

impl Lister {
    fn new(layout: Layout) -> Lister {
        let mut monitor = Monitor::default().with_exited_store(ExitedStore::new(
            layout.data_dir.join("daemon").join("exited-sessions.json"),
        ));
        monitor.completed_window_ms = completed_window_ms(&layout);
        let over = JobsOver::new(layout.roots());
        Lister {
            layout,
            monitor,
            over,
        }
    }

    fn poll(&mut self) -> Value {
        if !self.layout.fixture {
            if let Some(keep) = KeepFinished::read(&self.layout.data_dir) {
                self.monitor.completed_window_ms = keep.window_ms();
            }
        }
        let mut agents = self.monitor.poll_with_process(
            &self.layout.roots(),
            &Probes::from_proc(),
            &crate::process_facts::process,
            now_ms(),
        );
        let file = crate::session_asks::names::file(&self.layout.data_dir);
        names::apply(&names::NameStore::new(file).load(), &mut agents);
        let mut list = serde_json::to_value(&agents).unwrap_or(Value::Array(Vec::new()));
        self.mark_jobs_over(&agents, &mut list);
        list
    }

    fn mark_jobs_over(&self, agents: &[Agent], list: &mut Value) {
        let rows = list.as_array_mut().into_iter().flatten();
        for (row, over) in rows.zip(self.over.each(agents)) {
            match over {
                Some(over) if over.offered() => row["jobOver"] = Value::Bool(true),
                Some(Over::Unsure) => row["jobUnsure"] = Value::Bool(true),
                Some(Over::Continued(later)) => {
                    row["jobContinued"] = serde_json::json!({"id": later.id, "name": later.name});
                }
                _ => {}
            }
        }
    }

    fn watched(&self) -> Vec<PathBuf> {
        config_dirs(&self.layout.roots())
            .into_iter()
            .flat_map(|c| [c.dir.join("jobs"), c.dir.join("sessions")])
            .filter(|d| d.is_dir())
            .collect()
    }
}

fn poll_or_keep(poll: impl FnOnce() -> Value) -> Option<Value> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(poll)) {
        Ok(list) => Some(list),
        Err(payload) => {
            let why = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "no message".into());
            eprintln!("notchling: reading the sessions failed ({why}); serving the last list");
            None
        }
    }
}

fn scan(lister: &mut Lister, options: &DaemonOptions, sessions: &Mutex<Value>, wired: &Wired) {
    if let Some(hold) = &options.before_scan {
        hold();
    }
    let Some(next) = poll_or_keep(|| lister.poll()) else {
        return;
    };
    wired.awake.set_own_sessions(lister.monitor.own_working());
    let differs = {
        let mut current = sessions.lock().unwrap_or_else(|e| e.into_inner());
        let differs = *current != next;
        if differs {
            *current = next.clone();
        }
        differs
    };
    if differs {
        wired.cluster.local_changed();
        wired.ask.sessions_changed();
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone)]
pub struct DaemonOptions {
    pub watch: WatchConfig,
    pub rescan_every: Duration,
    pub first_list_wait: Duration,
    pub before_scan: Option<Arc<dyn Fn() + Send + Sync>>,
    pub bridge_ports: (u16, u16),
    pub keys: Option<Arc<dyn KeyStore>>,
    pub disk: Option<Arc<dyn crate::disk::FreeSpace>>,
    pub replaced: Option<u32>,
    pub running: Option<&'static notchling_engine::vault::exec::Groups>,
    pub pids: Pids,
    pub limits: Limits,
}

impl Default for DaemonOptions {
    fn default() -> Self {
        DaemonOptions {
            watch: WatchConfig::default(),
            rescan_every: RESCAN_EVERY,
            first_list_wait: FIRST_LIST_WAIT,
            before_scan: None,
            bridge_ports: (bridge_ports::LAN, bridge_ports::TUNNEL),
            keys: None,
            disk: None,
            replaced: None,
            running: None,
            pids: Pids::default(),
            limits: Limits::default(),
        }
    }
}

pub(crate) fn migrate_organizations(
    layout: &Layout,
) -> Result<notchling_engine::organizations::Report, notchling_engine::organizations::MigrateError>
{
    let registry = MachineRoots::in_data(&layout.data_dir).registry();
    Organizations::new(&layout.data_dir).migrate(Some(&registry))
}

fn organizations_event(
    result: &Result<
        notchling_engine::organizations::Report,
        notchling_engine::organizations::MigrateError,
    >,
) -> Event {
    let count = |n: usize| Count(u64::try_from(n).unwrap_or(u64::MAX));
    match result {
        Ok(report) => Event::new(
            &OrganizationsChecked {
                marked: count(report.stamped + report.machines),
                restored: count(report.restored),
                skipped: count(report.skipped.len()),
                backups: count(report.backups.len()),
            },
            if report.skipped.is_empty() {
                Outcome::Ok
            } else {
                Outcome::Info
            },
            wall_ms(),
        ),
        Err(_) => Event::new(
            &OrganizationsChecked {
                marked: count(0),
                restored: count(0),
                skipped: count(0),
                backups: count(0),
            },
            Outcome::Failed,
            wall_ms(),
        ),
    }
}

pub fn run(
    layout: Layout,
    options: DaemonOptions,
    stop: &dyn Fn() -> bool,
) -> Result<(), DaemonError> {
    crate::link_work();
    open_files::raise_limit();
    if !layout.socket_given {
        notchling_platform::files::ensure_private_dir(&layout.state_dir())
            .map_err(|e| DaemonError::Io(io::Error::other(e)))?;
    }
    let _data_lock = match layout.data_lock() {
        Some(path) => {
            notchling_platform::files::ensure_private_dir(&layout.data_dir)
                .map_err(|e| DaemonError::Io(io::Error::other(e)))?;
            match InstanceLock::acquire_to_start(&path).map_err(DaemonError::Io)? {
                Some(lock) => Some(lock),
                None => return Err(DaemonError::AlreadyRunning(layout.data_dir.clone())),
            }
        }
        None => None,
    };
    let own_exe = std::env::current_exe().ok();
    let allowlist = Allowlist::for_daemon(
        &installed_app_paths(),
        std::env::var_os(APP_TIER_PATHS_ENV).as_deref(),
        own_exe.as_deref(),
    );
    let listen = bridge_listen(
        std::env::var_os(BRIDGE_PORTS_ENV).as_deref(),
        own_exe.as_deref().is_some_and(in_cargo_target),
        layout.fixture,
        options.bridge_ports,
    );
    let mut lister = Lister::new(layout.clone());
    let sessions = Arc::new(Mutex::new(Value::Array(Vec::new())));
    let first_scan = FirstScan::pending();
    let room = Arc::new(LateRoom::default());
    let publish: Publish = {
        let room = room.clone();
        Arc::new(move |topic, event, data| room.publish(topic, event, &data))
    };
    let keys = options.keys.clone().unwrap_or_else(|| layout.key_store());
    let logs = log_start::start_with(&layout, env!("CARGO_PKG_VERSION"), publish.clone(), keys);
    let began = Instant::now();
    logs.bus
        .push(organizations_event(&migrate_organizations(&layout)));
    let wired = Wired::build(&layout, sessions.clone(), room.clone(), listen);
    let _ = wired.programs.set(options.pids.clone());
    if let Some(checks) = wired.checks.get() {
        checks.link_programs(options.pids.clone());
    }
    wired.set_events(logs.bus.clone(), logs.salt);
    let rescan = Arc::new(AtomicBool::new(false));
    wired.settings.bind_sessions_poke({
        let rescan = rescan.clone();
        Arc::new(move || rescan.store(true, Ordering::Relaxed))
    });
    let warnings = Arc::new(InboxWarnings::new(wired.inbox.clone(), Arc::new(wall_ms)));
    let checker = logs.checker(warnings.clone(), publish);
    wired.set_log(
        logs.db.clone(),
        Arc::new(LogOps::new(logs.audit.clone(), checker.clone())),
    );
    let _check_schedule = checker.spawn_schedule();
    let handler: Arc<dyn Handler> = Arc::new(wired.ops(
        &layout,
        sessions.clone(),
        first_scan.clone(),
        options.first_list_wait,
    ));
    wired.cluster.serve(&handler);
    let shortage_dir = layout.data_dir.clone();
    notchling_local_api::on_descriptor_shortage(move || {
        let project = shortage_dir.display().to_string();
        notchling_work::delegate_ledger::own_failures::record(
            &shortage_dir,
            &project,
            notchling_work::delegate_ledger::own_failures::FD_EXHAUSTED,
            notchling_work::delegate_ledger::own_failures::DAEMON,
            ("daemon", now_ms()),
        );
    });
    let server = Server::bind(
        ServerConfig {
            socket: layout.socket.clone(),
            allowlist,
            events: Some(logs.bus.clone()),
            version: env!("CARGO_PKG_VERSION").to_string(),
            limits: options.limits,
        },
        handler.clone(),
    )
    .map_err(|e| match e.kind() {
        io::ErrorKind::AddrInUse => DaemonError::AlreadyRunning(layout.socket.clone()),
        _ => DaemonError::Io(e),
    })?;
    if file_says_on(&layout.data_dir.join(SETTINGS_NAME)) {
        logs.bus.push(Event::new(
            &SwitchChanged {
                switch: SwitchName::Acting,
                on: false,
                cause: SwitchCause::FileSaidOnIgnored,
            },
            Outcome::Refused,
            wall_ms(),
        ));
        eprintln!("notchling: {SETTINGS_NAME} says acting is on; ignored, acting starts off");
    }
    wired.load();
    let (handle, thread) = server.spawn().map_err(DaemonError::Io)?;
    room.set(handle.clone());
    wired.start();
    if let Some(pid) = options.replaced {
        logs.bus.push(Event::new(
            &DaemonReplaced {
                pid: Count(u64::from(pid)),
            },
            Outcome::Info,
            wall_ms(),
        ));
    }
    let disk_watching = options.disk.clone().map(|probe| {
        Arc::new(
            crate::disk::watch::DiskWatch::new(layout.data_dir.clone(), probe, wired.inbox.clone())
                .with_cleaner(crate::disk::cleaner_for(&layout.data_dir, &wired.consent))
                .with_pause(crate::disk::pause::Pause::new(
                    layout.data_dir.clone(),
                    Arc::new(crate::disk::pause::SystemJobs::new(layout.data_dir.clone())),
                ))
                .with_reserve(crate::disk::reserve::Reserve::new(&layout.data_dir)),
        )
        .spawn(Arc::new(wall_ms))
    });
    eprintln!(
        "notchling daemon {} serving {}",
        env!("CARGO_PKG_VERSION"),
        layout.socket.display()
    );

    let log = StderrLog::adopt(&layout.log_path());
    let mut last_log_check = Instant::now();
    if let Some(log) = &log {
        rotate_log(log);
    }
    let mut watched = lister.watched();
    let mut watch = start_watch(&watched, options.watch);
    scan(&mut lister, &options, &sessions, &wired);
    first_scan.finish();
    wired.cluster.recover_moves();
    wired.cluster.recover_shells();
    let mut last_poll = Instant::now();
    let mut gauge = open_files::Gauge::default();
    let mut last_files_check = Instant::now();
    let mut served_nobody = false;
    let mut restarts = Restarts::beside(&layout.socket);
    while !stop() {
        if thread.is_finished() || handle.serves_nobody() {
            served_nobody = restarts.may_end(wall_ms(), began.elapsed());
            if served_nobody || thread.is_finished() {
                break;
            }
        }
        if let Some(log) = log
            .as_ref()
            .filter(|_| last_log_check.elapsed() >= CHECK_EVERY)
        {
            last_log_check = Instant::now();
            rotate_log(log);
        }
        if last_files_check.elapsed() >= open_files::CHECK_EVERY {
            last_files_check = Instant::now();
            gauge.check(descriptors::open_files(), warnings.as_ref());
        }
        let changed = match &watch {
            Some((_, rx)) => wait_batch(rx, Duration::from_millis(100)),
            None => {
                std::thread::sleep(Duration::from_millis(100));
                false
            }
        };
        let poked = rescan.swap(false, Ordering::Relaxed);
        if !changed && !poked && last_poll.elapsed() < options.rescan_every {
            continue;
        }
        last_poll = Instant::now();
        scan(&mut lister, &options, &sessions, &wired);
        wired.agy.reap();
        wired.hosts.reap();
        wired.turns.tick(wall_ms());
        wired.network_turns.tick(wall_ms());
        wired.every.settle_failures(wall_ms());
        let now = lister.watched();
        if now != watched {
            drop(watch.take());
            watch = start_watch(&now, options.watch);
            watched = now;
        }
    }
    if let Some(running) = options.running {
        running.end_all();
    }
    match disk_watching {
        Some(watching) if thread.is_finished() => watching.finish(),
        watching => drop(watching),
    }
    first_scan.finish();
    wired.close();
    handle.shutdown();
    let served = match thread.join() {
        Ok(result) => result.map_err(DaemonError::HeardNobody),
        Err(_) => Err(DaemonError::HeardNobody(io::Error::other(
            "the server thread panicked",
        ))),
    };
    wired.release();
    restarts.ended();
    logs.bus.push(Event::new(
        &DaemonStopped {
            cause: if served_nobody || served.is_err() {
                StopCause::ServedNobody
            } else if signals::stop_requested() {
                StopCause::Signal
            } else {
                StopCause::Quit
            },
            uptime_ms: Millis(u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX)),
        },
        Outcome::Info,
        wall_ms(),
    ));
    logs.close(Duration::from_secs(2));
    room.release();
    drop(handle);
    if served_nobody {
        return Err(DaemonError::ServedNobody);
    }
    served
}

fn rotate_log(log: &StderrLog) {
    match log.check() {
        Ok(true) => eprintln!("notchling: the log passed 5 MB; the old one is notchlingd.log.1"),
        Ok(false) => {}
        Err(e) => eprintln!("notchling: rotating the log failed ({e})"),
    }
}

fn start_watch(folders: &[PathBuf], config: WatchConfig) -> Option<(Watcher, Receiver<Batch>)> {
    if folders.is_empty() {
        return None;
    }
    Watcher::start(folders.to_vec(), config).ok()
}

fn wait_batch(rx: &Receiver<Batch>, wait: Duration) -> bool {
    match rx.recv_timeout(wait) {
        Ok(_) => true,
        Err(RecvTimeoutError::Timeout) => false,
        Err(RecvTimeoutError::Disconnected) => {
            std::thread::sleep(wait);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_local_api::{ops, Caller, ClientKind, Handler, OpSpec, Tier};
    use serde_json::json;

    fn caller() -> Caller {
        Caller {
            tier: Tier::Agent,
            client: ClientKind::Cli,
            peer: None,
            pid: None,
        }
    }

    #[test]
    fn every_m2_op_is_agent_tier_and_nothing_else_exists() {
        let ops = Ops::new(Arc::new(Mutex::new(json!([]))));
        assert_eq!(ops.spec(ops::SESSIONS_LIST), Some(OpSpec::AGENT_READ));
        assert_eq!(ops.spec("approval.answer"), None);
        assert_eq!(ops.spec("settings.set"), None);
        assert_eq!(ops.topics(), &["sessions"]);
    }

    #[test]
    fn a_list_answered_before_the_first_read_says_partial() {
        let first = FirstScan::pending();
        let ops = Ops::new(Arc::new(Mutex::new(json!([]))))
            .with_first_scan(first.clone(), Duration::from_millis(10));
        let (list, extras) = ops.call_with_extras(&caller(), ops::SESSIONS_LIST, &Value::Null);
        assert_eq!(list.unwrap(), json!([]), "the result stays a bare list");
        assert_eq!(extras.get("partial"), Some(&json!(true)));
        first.finish();
        let (_, extras) = ops.call_with_extras(&caller(), ops::SESSIONS_LIST, &Value::Null);
        assert!(extras.is_empty(), "{extras:?}");
    }

    #[test]
    fn the_list_is_the_cached_one() {
        let list = Arc::new(Mutex::new(json!([{"id": "a"}])));
        let ops = Ops::new(list.clone());
        let got = ops
            .call(&caller(), ops::SESSIONS_LIST, &Value::Null)
            .unwrap();
        assert_eq!(got, json!([{"id": "a"}]));
    }

    #[cfg(unix)]
    #[test]
    fn a_second_daemon_on_another_socket_over_the_same_data_folder_is_refused() {
        let root = notchling_platform::files::short_temp()
            .join(format!("nl-datalock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("data")).unwrap();
        let layout = Layout {
            claude_dir: root.join("claude"),
            data_dir: root.join("data"),
            socket: root.join("elsewhere/x.sock"),
            socket_given: true,
            fixture: false,
        };
        let _first = InstanceLock::try_acquire(&root.join("data/notchlingd.lock"))
            .unwrap()
            .unwrap();
        let began = Instant::now();
        let result = run(layout, DaemonOptions::default(), &|| true);
        assert!(
            matches!(result, Err(DaemonError::AlreadyRunning(_))),
            "{result:?}"
        );
        assert!(began.elapsed() >= Duration::from_secs(1), "not at once");
        assert!(!root.join("elsewhere/x.sock").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_first_list_wait_ends_before_a_client_gives_up() {
        assert!(FIRST_LIST_WAIT < notchling_local_api::CALL_TIMEOUT);
    }

    #[test]
    fn the_first_read_wakes_a_waiting_list() {
        let first = FirstScan::pending();
        assert!(!first.wait(Duration::from_millis(20)), "still pending");
        let waiter = {
            let first = first.clone();
            std::thread::spawn(move || first.wait(Duration::from_secs(20)))
        };
        std::thread::sleep(Duration::from_millis(50));
        first.finish();
        assert!(waiter.join().unwrap(), "woken by the first read");
        assert!(first.wait(Duration::ZERO));
        assert!(FirstScan::open().wait(Duration::ZERO));
    }

    #[test]
    fn a_list_past_its_wait_answers_with_what_the_cache_holds() {
        let ops = Ops::new(Arc::new(Mutex::new(json!([{"id": "a"}]))))
            .with_first_scan(FirstScan::pending(), Duration::from_millis(30));
        let started = Instant::now();
        let got = ops
            .call(&caller(), ops::SESSIONS_LIST, &Value::Null)
            .unwrap();
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert_eq!(got, json!([{"id": "a"}]));
    }

    #[test]
    fn a_read_that_panics_keeps_the_last_list() {
        assert_eq!(poll_or_keep(|| json!([1])), Some(json!([1])));
        let kept = poll_or_keep(|| panic!("a reader bug"));
        assert_eq!(kept, None);
    }

    #[test]
    fn a_fixture_lister_watches_only_jobs_and_sessions() {
        let root = std::env::temp_dir().join(format!("nl-lister-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("claude/jobs")).unwrap();
        std::fs::create_dir_all(root.join("claude/projects")).unwrap();
        let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
        let lister = Lister::new(layout);
        assert_eq!(lister.watched(), vec![root.join("claude/jobs")]);
        assert!(lister.monitor.completed_window_ms > 1_000_000_000_000);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_lister_marks_the_jobs_that_have_ended() {
        let root = std::env::temp_dir().join(format!("nl-lister-over-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (job, state) in [
            ("stopped1", "stopped"),
            ("done0001", "done"),
            ("done0002", "done"),
            ("working1", "working"),
            ("failed01", "failed"),
            ("shell001", "done"),
        ] {
            let dir = root.join("claude/jobs").join(job);
            std::fs::create_dir_all(&dir).unwrap();
            let template = if job == "shell001" { "exec" } else { "claude" };
            let record =
                json!({"state": state, "sessionId": job, "cwd": "/w/app", "template": template});
            std::fs::write(dir.join("state.json"), record.to_string()).unwrap();
        }
        let running = root.join("claude/sessions");
        std::fs::create_dir_all(&running).unwrap();
        let pid = std::process::id();
        let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
        let mut lister = Lister::new(layout);
        let mut marked = |session: &str| {
            std::fs::write(running.join(format!("{pid}.json")), session).unwrap();
            let rows = lister.poll();
            ["jobOver", "jobUnsure"].map(|mark| {
                let rows = rows.as_array().unwrap().iter();
                let mut ids: Vec<String> = rows
                    .filter(|row| row[mark] == true)
                    .filter_map(|row| row["id"].as_str().map(String::from))
                    .collect();
                ids.sort_unstable();
                ids
            })
        };
        let unsure = ["failed01", "working1"];
        for open in [
            json!({"pid": pid, "jobId": "done0002", "sessionId": "x"}),
            json!({"pid": pid, "parkedJobId": "done0002", "sessionId": "x"}),
            json!({"pid": pid, "sessionId": "done0002"}),
        ] {
            let [over, cannot_tell] = marked(&open.to_string());
            assert_eq!(over, ["done0001", "stopped1"], "{open}");
            assert_eq!(cannot_tell, unsure, "{open}");
        }
        let [over, cannot_tell] = marked("{ half a wri");
        assert_eq!(over, ["done0001", "done0002", "stopped1"]);
        assert_eq!(cannot_tell, unsure);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_lister_marks_the_job_whose_conversation_went_on() {
        let root = std::env::temp_dir().join(format!("nl-lister-on-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (job, from) in [("old00001", ""), ("new00001", "old00001")] {
            let dir = root.join("claude/jobs").join(job);
            std::fs::create_dir_all(&dir).unwrap();
            let record = json!({
                "state": "stopped", "sessionId": job, "name": job, "movedFromSessionId": from
            });
            std::fs::write(dir.join("state.json"), record.to_string()).unwrap();
        }
        let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
        let rows = Lister::new(layout).poll();
        let row = |id: &str| {
            let rows = rows.as_array().unwrap();
            rows.iter().find(|row| row["id"] == id).unwrap().clone()
        };
        let old = row("old00001");
        let went_on = json!({"id": "new00001", "name": "new00001"});
        assert_eq!(
            (&old["jobOver"], &old["jobContinued"]),
            (&Value::Null, &went_on)
        );
        let new = row("new00001");
        assert_eq!(
            (&new["jobOver"], &new["jobContinued"]),
            (&json!(true), &Value::Null)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_lister_lists_the_exited_sessions_the_daemon_folder_holds() {
        let root = std::env::temp_dir().join(format!("nl-lister-exited-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("claude/jobs")).unwrap();
        std::fs::create_dir_all(root.join("notchling/daemon")).unwrap();
        std::fs::write(
            root.join("notchling/daemon/exited-sessions.json"),
            r#"{"exited":[{"id":"gone","name":"app","project":"app","cwd":"/w/app","sinceMs":1}]}"#,
        )
        .unwrap();
        let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
        let mut lister = Lister::new(layout);
        let rows = lister.poll();
        assert_eq!(rows[0]["id"], "gone");
        assert_eq!(rows[0]["label"], "Exited");
        assert_eq!(rows[0]["target"]["resume"]["session_id"], "gone");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn lister_maps_keep_finished_sessions_and_prunes_when_shortened() {
        use notchling_engine::settings::{Settings, DAY_MS, KEEP_FINISHED_KEY};

        let root = std::env::temp_dir().join(format!("nl-lister-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("claude/jobs")).unwrap();
        std::fs::create_dir_all(root.join("data/daemon")).unwrap();
        let layout = Layout {
            claude_dir: root.join("claude"),
            data_dir: root.join("data"),
            socket: root.join("daemon.sock"),
            socket_given: true,
            fixture: false,
        };
        assert_eq!(completed_window_ms(&layout), DAY_MS);

        let settings_path = layout.data_dir.join("settings.json");
        let mut settings = Settings::open(&settings_path).unwrap();
        settings.set(KEEP_FINISHED_KEY, json!("7d")).unwrap();
        assert_eq!(completed_window_ms(&layout), 7 * DAY_MS);
        settings.set(KEEP_FINISHED_KEY, json!("30d")).unwrap();
        assert_eq!(completed_window_ms(&layout), 30 * DAY_MS);
        settings
            .set_unchecked(KEEP_FINISHED_KEY, json!("90d"))
            .unwrap();
        assert_eq!(completed_window_ms(&layout), DAY_MS);

        settings.set(KEEP_FINISHED_KEY, json!("1d")).unwrap();
        let fixture_layout = Layout {
            claude_dir: layout.claude_dir.clone(),
            data_dir: layout.data_dir.clone(),
            socket: layout.socket.clone(),
            socket_given: true,
            fixture: true,
        };
        assert_eq!(completed_window_ms(&fixture_layout), i64::MAX / 4);

        settings.set(KEEP_FINISHED_KEY, json!("7d")).unwrap();
        let three_days_ago = now_ms() - 3 * DAY_MS;
        let exited_file = layout.data_dir.join("daemon/exited-sessions.json");
        std::fs::write(
            &exited_file,
            format!(
                r#"{{"exited":[{{"id":"three-days","name":"app","project":"app","cwd":"/w/app","sinceMs":{three_days_ago}}}]}}"#
            ),
        )
        .unwrap();

        let mut lister = Lister::new(layout);
        assert_eq!(lister.monitor.completed_window_ms, 7 * DAY_MS);
        let kept = lister.poll();
        assert_eq!(kept.as_array().unwrap().len(), 1);
        assert_eq!(kept[0]["id"], "three-days");

        settings.set(KEEP_FINISHED_KEY, json!("1d")).unwrap();
        let pruned = lister.poll();
        assert_eq!(lister.monitor.completed_window_ms, DAY_MS);
        assert!(pruned.as_array().unwrap().is_empty());
        assert!(ExitedStore::new(exited_file).load().is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}
