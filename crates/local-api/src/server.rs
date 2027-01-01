use crate::hub::Hub;
use crate::lock::{lock_path_for, InstanceLock};
use crate::own::{lost, Own};
use crate::presence::Presence;
use crate::tier::Allowlist;
use crate::transport::{self, Listener};
use crate::unserved::{Unserved, SERVES_NOBODY_AFTER};
use crate::wire::{ApiError, ClientKind, DaemonStatus, OpenConnections, Tier};
use notchling_events::kinds::choices::AgentTool;
use notchling_events::kinds::security::UnservedWhy;
use notchling_events::{Emit, Event};
use serde_json::{Map, Value};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpSpec {
    pub tier: Tier,
    pub approval: bool,
    pub quiet_ok: bool,
    pub acts: bool,
    pub hook: bool,
}

impl OpSpec {
    const fn of(tier: Tier, approval: bool, quiet_ok: bool, acts: bool, hook: bool) -> OpSpec {
        OpSpec {
            tier,
            approval,
            quiet_ok,
            acts,
            hook,
        }
    }

    pub const AGENT_READ: OpSpec = OpSpec::of(Tier::Agent, false, false, false, false);
    pub const AGENT_ACTS: OpSpec = OpSpec::of(Tier::Agent, false, false, true, false);
    pub const AGENT_HOOK: OpSpec = OpSpec::of(Tier::Agent, false, false, false, true);
    pub const APP: OpSpec = OpSpec::of(Tier::App, false, false, false, false);
    pub const APP_QUIET: OpSpec = OpSpec::of(Tier::App, false, true, false, false);
    pub const APPROVAL: OpSpec = OpSpec::of(Tier::Agent, true, false, true, false);

    pub fn records_agent_call(&self) -> bool {
        self.tier == Tier::Agent && self.acts
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentIdentity {
    pub tool: AgentTool,
    pub session: Option<String>,
    pub verified: bool,
    pub root: Option<String>,
    pub folder: Option<String>,
    pub organization: Option<String>,
    pub cmd_hash: Option<String>,
    pub out_hash: Option<String>,
}

impl AgentIdentity {
    pub fn shell() -> AgentIdentity {
        AgentIdentity {
            tool: AgentTool::Shell,
            session: None,
            verified: false,
            root: None,
            folder: None,
            organization: None,
            cmd_hash: None,
            out_hash: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct AgentCall {
    pub scope: notchling_events::scope::Scope,
    pub identity: AgentIdentity,
    pub pid: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpHome {
    Kind,
    Called,
    Quiet,
}

#[derive(Clone, Debug)]
pub struct Caller {
    pub tier: Tier,
    pub client: ClientKind,
    pub peer: Option<PathBuf>,
    pub pid: Option<u32>,
}

pub trait Handler: Send + Sync + 'static {
    fn spec(&self, op: &str) -> Option<OpSpec>;
    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError>;
    fn may_call(&self, _caller: &Caller, _op: &str) -> Result<(), ApiError> {
        Ok(())
    }
    fn loud(&self, _op: &str, _args: &Value) -> bool {
        false
    }
    fn identity_of(&self, _pid: u32) -> AgentIdentity {
        AgentIdentity::shell()
    }
    fn agent_called(&self, _call: &AgentCall) {}
    fn home(&self, _op: &str) -> OpHome {
        OpHome::Called
    }
    fn known_ops(&self) -> &[&'static str] {
        &[]
    }
    fn call_with_extras(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> (Result<Value, ApiError>, Map<String, Value>) {
        (self.call(caller, op, args), Map::new())
    }
    fn topics(&self) -> &[&str] {
        &[]
    }
    fn topic_tier(&self, _topic: &str) -> Tier {
        Tier::Agent
    }
    fn acting(&self) -> Option<bool> {
        None
    }
    fn agent_path(&self, _op: &str) -> Option<(String, Value)> {
        None
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_clients: usize,
    pub app_reserved: usize,
    pub hello_within: Duration,
    pub idle_within: Duration,
    pub line_within: Duration,
    pub write_within: Duration,
    pub queue: usize,
    pub tick: Duration,
    pub serves_nobody_after: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_clients: 64,
            app_reserved: 4,
            hello_within: Duration::from_secs(5),
            idle_within: Duration::from_secs(60),
            line_within: Duration::from_secs(10),
            write_within: Duration::from_secs(10),
            queue: 256,
            tick: Duration::from_millis(200),
            serves_nobody_after: SERVES_NOBODY_AFTER,
        }
    }
}

pub struct ServerConfig {
    pub socket: PathBuf,
    pub allowlist: Allowlist,
    pub events: Option<Arc<dyn Emit>>,
    pub version: String,
    pub limits: Limits,
}

pub(crate) struct Shared {
    pub(crate) handler: Arc<dyn Handler>,
    pub(crate) allowlist: Allowlist,
    pub(crate) events: Option<Arc<dyn Emit>>,
    pub(crate) presence: Presence,
    pub(crate) version: String,
    pub(crate) limits: Limits,
    pub(crate) hub: Hub,
    pub(crate) started: Instant,
    pub(crate) stop: AtomicBool,
    pub(crate) my_uid: u32,
    pub(crate) open: AtomicUsize,
    pub(crate) unserved: Unserved,
    #[cfg(test)]
    pub(crate) no_threads: std::sync::Mutex<Option<&'static str>>,
}

pub(crate) struct Slot {
    shared: Arc<Shared>,
    pub(crate) reserved: bool,
}

impl Slot {
    fn take(shared: &Arc<Shared>) -> Option<Slot> {
        let limits = shared.limits;
        let open = shared.open.load(Ordering::SeqCst);
        if open >= limits.max_clients {
            return None;
        }
        shared.open.fetch_add(1, Ordering::SeqCst);
        let reserved = open >= limits.max_clients.saturating_sub(limits.app_reserved);
        Some(Slot {
            shared: shared.clone(),
            reserved,
        })
    }
}

#[cfg(all(test, unix))]
const NO_THREAD: i32 = libc::EAGAIN;
#[cfg(all(test, not(unix)))]
const NO_THREAD: i32 = 1455;

impl Drop for Slot {
    fn drop(&mut self) {
        self.shared.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Shared {
    pub(crate) fn emit(&self, event: Event) {
        if let Some(events) = &self.events {
            events.push(event);
        }
    }

    pub(crate) fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub(crate) fn start_thread(
        &self,
        name: &'static str,
        work: impl FnOnce() + Send + 'static,
    ) -> io::Result<JoinHandle<()>> {
        #[cfg(test)]
        if *self.no_threads.lock().unwrap_or_else(|e| e.into_inner()) == Some(name) {
            return Err(io::Error::from_raw_os_error(NO_THREAD));
        }
        std::thread::Builder::new().name(name.into()).spawn(work)
    }

    pub(crate) fn seats(&self) -> OpenConnections {
        OpenConnections {
            open: self.open.load(Ordering::SeqCst) as u64,
            limit: self.limits.max_clients as u64,
            unserved: self.unserved.total(),
        }
    }

    pub(crate) fn crowded(&self) -> bool {
        let limits = self.limits;
        let (there, gone) = self.hub.there_and_gone();
        there + gone >= limits.max_clients.saturating_sub(limits.app_reserved) && there > gone
    }

    pub(crate) fn status(&self) -> DaemonStatus {
        DaemonStatus {
            version: self.version.clone(),
            pid: std::process::id(),
            uptime_secs: self.started.elapsed().as_secs(),
            clients: self.hub.counts(),
            acting: self.handler.acting(),
            files: crate::descriptors::open_files(),
            connections: Some(self.seats()),
        }
    }
}

pub(crate) const CONN_THREAD: &str = "notchling-api-conn";
pub(crate) const WRITE_THREAD: &str = "notchling-api-write";

pub struct Server {
    listener: Listener,
    socket: PathBuf,
    shared: Arc<Shared>,
    _lock: InstanceLock,
}

#[derive(Clone)]
pub struct ServerHandle {
    pub(crate) shared: Arc<Shared>,
}

impl ServerHandle {
    pub fn publish(&self, topic: &str, event: &str, data: &Value) -> usize {
        self.shared.hub.publish(topic, event, data)
    }

    pub fn publish_to(&self, owner: &str, topic: &str, event: &str, data: &Value) -> usize {
        self.shared.hub.publish_to(owner, topic, event, data)
    }

    pub fn publish_by_tier(&self, topic: &str, event: &str, app: &Value, agents: &Value) -> usize {
        self.shared.hub.publish_by_tier(topic, event, app, agents)
    }

    pub fn shutdown(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.hub.close_all();
    }

    pub fn status(&self) -> DaemonStatus {
        self.shared.status()
    }

    pub fn app_attached(&self) -> bool {
        self.shared.hub.app_client_attached()
    }

    pub fn app_following(&self, topic: &str) -> bool {
        self.shared.hub.app_client_following(topic)
    }

    pub fn followed(&self, topic: &str) -> bool {
        self.shared.hub.followed(topic)
    }

    pub fn connections(&self) -> usize {
        self.shared.hub.len()
    }

    pub fn serves_nobody(&self) -> bool {
        let after = self.shared.limits.serves_nobody_after;
        self.shared.unserved.serves_nobody(after, Instant::now())
    }
}

pub fn already_running(socket: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AddrInUse,
        format!("another notchling daemon is serving {}", socket.display()),
    )
}

impl Server {
    pub fn bind(config: ServerConfig, handler: Arc<dyn Handler>) -> io::Result<Server> {
        let socket = config.socket.clone();
        if let Some(parent) = socket.parent().filter(|p| !p.as_os_str().is_empty()) {
            if !parent.exists() {
                notchling_platform::files::ensure_private_dir(parent).map_err(io::Error::other)?;
            }
        }
        let lock = InstanceLock::acquire_to_start(&lock_path_for(&socket))?
            .ok_or_else(|| already_running(&socket))?;
        match transport::is_socket(&socket) {
            Ok(true) => std::fs::remove_file(&socket)?,
            Ok(false) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} exists and is not a socket", socket.display()),
                ))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = transport::bind(&socket)?;
        listener.set_nonblocking(true)?;
        let shared = Arc::new(Shared {
            handler,
            allowlist: config.allowlist,
            events: config.events,
            presence: Presence::new(),
            version: config.version,
            limits: config.limits,
            hub: Hub::default(),
            started: Instant::now(),
            stop: AtomicBool::new(false),
            my_uid: crate::peer::current_uid(),
            open: AtomicUsize::new(0),
            unserved: Unserved::default(),
            #[cfg(test)]
            no_threads: std::sync::Mutex::new(None),
        });
        Ok(Server {
            listener,
            socket,
            shared,
            _lock: lock,
        })
    }

    pub fn handle(&self) -> ServerHandle {
        ServerHandle {
            shared: self.shared.clone(),
        }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn run(self) -> io::Result<()> {
        let result = self.accept_loop();
        let listener_lost = result.as_ref().is_err_and(lost);
        if let Err(e) = &result {
            self.shared.unserved(UnservedWhy::SocketError, Some(e));
            self.shared.unserved.hears_nobody();
        }
        if let (true, Err(e)) = (listener_lost, &result) {
            let number = transport::number(&self.listener);
            self.shared.descriptor_lost(number, e, false);
        }
        self.shared.hub.close_all();
        self.shared.tell_all_unserved();
        let _ = std::fs::remove_file(&self.socket);
        if listener_lost {
            std::mem::forget(self.listener);
        }
        result
    }

    pub fn spawn(self) -> io::Result<(ServerHandle, JoinHandle<io::Result<()>>)> {
        let handle = self.handle();
        let thread = std::thread::Builder::new()
            .name("notchling-api".into())
            .spawn(move || self.run())?;
        Ok((handle, thread))
    }

    fn accept_loop(&self) -> io::Result<()> {
        let mut checked = Instant::now();
        while !self.shared.stopping() {
            if checked.elapsed() >= Duration::from_secs(1) {
                checked = Instant::now();
                self.shared.detach_dropped_apps();
                self.shared.tell_late_unserved();
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    let own = Own::new(stream, self.shared.clone());
                    let Some(slot) = Slot::take(&self.shared) else {
                        own.shut();
                        self.shared.unserved(UnservedWhy::SlotsFull, None);
                        continue;
                    };
                    if let Err(e) = own.stream().set_nonblocking(true) {
                        own.failed(&e);
                        continue;
                    }
                    let shared = self.shared.clone();
                    let started = self
                        .shared
                        .start_thread(CONN_THREAD, move || crate::conn::serve(own, shared, slot));
                    if let Err(e) = started {
                        self.shared.unserved(UnservedWhy::NoThread, Some(&e));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock || passing(&e) => {
                    if short_of_descriptors(&e) {
                        report_shortage();
                    }
                    if let Some(why) = dropped_by_accept(&e) {
                        self.shared.unserved(why, Some(&e));
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

type Shortage = Box<dyn Fn() + Send + Sync>;

static SHORTAGE: OnceLock<Shortage> = OnceLock::new();
static SHORTAGE_AT: Mutex<Option<Instant>> = Mutex::new(None);

const SHORTAGE_EVERY: Duration = Duration::from_secs(60);

pub fn on_descriptor_shortage(sink: impl Fn() + Send + Sync + 'static) -> bool {
    SHORTAGE.set(Box::new(sink)).is_ok()
}

fn shortage_due(last: &mut Option<Instant>, now: Instant) -> bool {
    if last.is_some_and(|at| now.saturating_duration_since(at) < SHORTAGE_EVERY) {
        return false;
    }
    *last = Some(now);
    true
}

fn report_shortage() {
    let Some(sink) = SHORTAGE.get() else { return };
    let due = {
        let mut last = SHORTAGE_AT.lock().unwrap_or_else(|e| e.into_inner());
        shortage_due(&mut last, Instant::now())
    };
    if due {
        sink();
    }
}

fn short_of_descriptors(e: &io::Error) -> bool {
    #[cfg(unix)]
    if let Some(code) = e.raw_os_error() {
        return [libc::EMFILE, libc::ENFILE].contains(&code);
    }
    let _ = e;
    false
}

fn dropped_by_accept(e: &io::Error) -> Option<UnservedWhy> {
    let nobody = matches!(
        e.kind(),
        io::ErrorKind::WouldBlock
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    );
    if nobody || !cfg!(target_os = "macos") {
        return None;
    }
    Some(if short_of_descriptors(e) {
        UnservedWhy::NoDescriptor
    } else {
        UnservedWhy::SocketError
    })
}

fn passing(e: &io::Error) -> bool {
    if matches!(
        e.kind(),
        io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset
    ) {
        return true;
    }
    #[cfg(unix)]
    if let Some(code) = e.raw_os_error() {
        return [libc::EMFILE, libc::ENFILE, libc::ENOBUFS, libc::ENOMEM].contains(&code);
    }
    false
}

#[cfg(test)]
mod accept_tests {
    use super::{passing, short_of_descriptors, shortage_due, SHORTAGE_EVERY};
    use std::io;
    use std::time::Instant;

    #[test]
    fn running_out_of_descriptors_is_reported_at_most_once_a_minute() {
        #[cfg(unix)]
        {
            assert!(short_of_descriptors(&io::Error::from_raw_os_error(
                libc::EMFILE
            )));
            assert!(short_of_descriptors(&io::Error::from_raw_os_error(
                libc::ENFILE
            )));
            assert!(!short_of_descriptors(&io::Error::from_raw_os_error(
                libc::ENOMEM
            )));
        }
        assert!(!short_of_descriptors(&io::Error::from(
            io::ErrorKind::ConnectionReset
        )));
        let start = Instant::now();
        let mut last = None;
        assert!(shortage_due(&mut last, start));
        assert!(!shortage_due(&mut last, start + SHORTAGE_EVERY / 2));
        assert!(shortage_due(&mut last, start + SHORTAGE_EVERY));
    }

    #[test]
    fn a_client_giving_up_or_a_short_of_descriptors_moment_keeps_the_server_up() {
        assert!(passing(&io::Error::from(io::ErrorKind::ConnectionAborted)));
        assert!(passing(&io::Error::from(io::ErrorKind::ConnectionReset)));
        #[cfg(unix)]
        {
            assert!(passing(&io::Error::from_raw_os_error(libc::EMFILE)));
            assert!(passing(&io::Error::from_raw_os_error(libc::ENFILE)));
            assert!(!passing(&io::Error::from_raw_os_error(libc::EBADF)));
            assert!(!passing(&io::Error::from_raw_os_error(libc::EINVAL)));
        }
        assert!(!passing(&io::Error::from(io::ErrorKind::PermissionDenied)));
    }
}
