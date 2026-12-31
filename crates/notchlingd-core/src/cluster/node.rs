use crate::acting_ops::Room;
use crate::cluster_driver::Driver;
use crate::late_emit::Events as LogEvents;
use notchling_cluster::core::{LocalCmd, SnapAsk, CALL_MS, DELEGATE_CALL_MS, PEER_STALE_TERM};
use notchling_cluster::failover::Failover;
use notchling_cluster::invite::Invite;
use notchling_cluster::snapshot::Observed;
use notchling_cluster::wire::{Origin, WireError};
use notchling_cluster::{ClusterState, Desired, Input, NodeId, Versions};
use notchling_cluster_net::{Conn, LinkEvents, Pins, Transport};
use notchling_engine::outbox::STARTED_REASON;
use notchling_events::kinds::choices::SwitchName;
use notchling_events::kinds::security::{
    ClusterStep, ClusterStepTaken, LinkBroken, LinkWith, SwitchCause, SwitchChanged,
};
use notchling_events::spec::Outcome;
use notchling_events::{field_ref::Machine, Count, Event, Op, Ref};
use notchling_local_api::{ApiError, ErrorCode};
use notchling_platform::waiting::{Break, Breaks};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

pub const TICK: Duration = Duration::from_secs(1);
pub const CLOSE_WAIT: Duration = Duration::from_secs(3);
pub const LOCAL_WAIT: Duration = Duration::from_millis(CALL_MS + 2_000);
pub const DELEGATE_WAIT: Duration = Duration::from_millis(DELEGATE_CALL_MS + 5_000);

pub trait LocalCalls: Send + Sync {
    fn call(&self, op: &str, args: &Value, origin: &Origin) -> Result<Value, ApiError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinAsk {
    pub item: String,
    pub node: NodeId,
    pub name: String,
    pub os: String,
    pub arch: String,
    pub addr: Option<String>,
    pub can_be_master: bool,
    pub headless: bool,
    pub minter: NodeId,
    pub minter_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteJoin {
    pub node: NodeId,
    pub name: String,
    pub os: String,
    pub arch: String,
    pub minter: NodeId,
    pub minter_name: String,
}

pub trait Hooks: Send + Sync {
    fn join_request(&self, _ask: JoinAsk, _node: Submit) {}
    fn invite_joined(&self, _joined: InviteJoin) {}
    fn desired(&self, _desired: Desired) {}
    fn wiped(&self) -> bool {
        true
    }
    fn in_cluster(&self) {}
    fn peer_sessions(&self, _from: &NodeId) {}
    fn snapshot(&self, _ask: SnapAsk) {}
    fn peer_prompt(&self, _from: &NodeId, _event: &str, _data: &Value) {}
    fn failover(&self, _value: Failover, _order: u64) {}
    fn peer_outbox(&self, _from: &NodeId, _name: &str, _data: &Value) {}
}

pub struct NoHooks;

impl Hooks for NoHooks {}

pub type Probe = Box<dyn FnMut() -> Versions + Send>;

pub struct ClusterSetup {
    pub cluster_dir: PathBuf,
    pub fixture: bool,
    pub loopback_ok: bool,
    pub port: u16,
    pub versions: Versions,
    pub client: bool,
    pub name: String,
    pub tick: Duration,
    pub versions_gap_ms: u64,
    pub probe: Option<Probe>,
}

pub struct NetSide {
    pub transport: Arc<dyn Transport>,
    pub pins: Pins,
    pub fingerprint: String,
}

pub(crate) type Answer = Sender<Result<Value, WireError>>;

pub(crate) struct Parts {
    pub room: Arc<dyn Room>,
    pub local: Arc<dyn LocalCalls>,
    pub hooks: Arc<dyn Hooks>,
    pub audit: ClusterLog,
}

pub(crate) enum In {
    Opened(Arc<dyn Conn>),
    Line(String, Vec<u8>),
    Closed(String, u64),
    DialDone(NodeId),
    Local(LocalCmd, Option<Answer>),
    Create(String, Answer),
    Token(Option<NodeId>, Answer),
    Invite(Option<NodeId>, Invite, Answer),
    Join(String, bool, Answer),
    Core(Input),
    Link(bool),
    Tell(String, String, Value),
    TellTo(Vec<NodeId>, bool, String, String, Value),
    Stop,
}

#[derive(Clone)]
pub struct Submit {
    tx: Sender<In>,
}

impl Submit {
    pub(crate) fn new(tx: Sender<In>) -> Submit {
        Submit { tx }
    }

    pub fn send(&self, cmd: LocalCmd) {
        let _ = self.tx.send(In::Local(cmd, None));
    }
}

pub(crate) struct Events {
    pub tx: Sender<In>,
    pub breaks: Arc<Breaks>,
}

impl LinkEvents for Events {
    fn opened(&self, conn: Arc<dyn Conn>) {
        let _ = self.tx.send(In::Opened(conn));
    }

    fn line(&self, peer_fp: &str, line: Vec<u8>) {
        let _ = self.tx.send(In::Line(peer_fp.to_string(), line));
    }

    fn closed(&self, peer_fp: &str, conn_id: u64) {
        let _ = self.tx.send(In::Closed(peer_fp.to_string(), conn_id));
    }

    fn breaks(&self) -> Option<Arc<Breaks>> {
        Some(self.breaks.clone())
    }
}

#[derive(Default)]
pub(crate) struct Shared {
    pub status: Mutex<Value>,
    pub rejoin: Mutex<Option<NodeId>>,
    pub state: Mutex<Option<ClusterState>>,
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct ClusterNode {
    me: NodeId,
    tx: Sender<In>,
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

pub const KEPT_CODES: [&str; 4] = [
    "refused",
    "not_sent",
    "stale_term",
    crate::control_ops::SIGNED_OUT,
];

pub fn api_error(e: WireError) -> ApiError {
    let code = match e.code.as_str() {
        "forbidden" | "stale_term" | PEER_STALE_TERM => ErrorCode::Forbidden,
        "bad_args" => ErrorCode::BadRequest,
        "unavailable" => ErrorCode::Unavailable,
        _ => ErrorCode::Failed,
    };
    let kept = KEPT_CODES.contains(&e.code.as_str());
    let mut error = ApiError::new(code, e.message);
    if let Some(reason) = e.reason {
        error = error.with_reason(&reason);
    }
    if kept {
        error.with_field("wire", json!(e.code))
    } else {
        error
    }
}

pub fn refused(why: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Failed, why).with_data(json!({"wire": "refused"}))
}

pub fn wire_error(e: ApiError) -> WireError {
    let kept = e
        .data
        .as_ref()
        .and_then(|d| d.get("wire"))
        .and_then(Value::as_str)
        .filter(|code| KEPT_CODES.contains(code))
        .map(str::to_string);
    let mut error = WireError::new(kept.as_deref().unwrap_or(e.code.as_str()), e.message);
    let reason = e.data.as_ref().and_then(|data| data["reason"].as_str());
    let needed = matches!(e.code, ErrorCode::Unavailable | ErrorCode::NeedsApproval);
    if needed || reason == Some(STARTED_REASON) {
        error.reason = reason.map(str::to_string);
    }
    error
}

#[derive(Clone)]
pub struct ClusterLog {
    events: Option<LogEvents>,
}

pub(crate) fn known_node_ops() -> &'static [&'static str] {
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names = crate::op_kinds::known_ops().to_vec();
        names.push(crate::cluster_switches::NODE_SWITCH_SET);
        names.extend(crate::cluster_sessions::NODE_OPS);
        names.extend(crate::cluster_dispatch::NODE_OPS);
        names.extend(crate::cluster_workspace::NODE_OPS);
        names.extend(crate::snap_recv::SNAP_OPS);
        names.extend(crate::cluster_move::MOVE_OPS);
        names.extend(crate::grant_broker::NODE_OPS);
        names.extend(crate::cluster_logins::NODE_OPS);
        names.extend(crate::cluster_inbox::NODE_OPS);
        names
    })
}

impl ClusterLog {
    pub fn new(events: LogEvents) -> ClusterLog {
        ClusterLog {
            events: Some(events),
        }
    }

    pub fn off() -> ClusterLog {
        ClusterLog { events: None }
    }

    pub fn step(&self, step: ClusterStep, peer: Option<&str>, op: Option<&str>, outcome: Outcome) {
        let Some(events) = &self.events else {
            return;
        };
        events.push(Event::new(
            &ClusterStepTaken {
                step,
                peer: peer.map(Ref::<Machine>::new),
                op: op.map(|op| Op::parse(op, known_node_ops())),
            },
            outcome,
            crate::acting_ops::now_ms(),
        ));
    }

    pub(crate) fn breaks(self: &Arc<Self>) -> Arc<Breaks> {
        let log = self.clone();
        Breaks::new(move |broke| log.link_broke(broke))
    }

    fn link_broke(&self, broke: Break) {
        let Some(events) = &self.events else {
            return;
        };
        events.push(Event::new(
            &LinkBroken {
                with: LinkWith::Machine,
                count: Count(broke.count),
                os_error: broke
                    .os_error
                    .and_then(|n| u64::try_from(n).ok())
                    .map(Count),
            },
            Outcome::Failed,
            crate::acting_ops::now_ms(),
        ));
    }

    pub fn switch(&self, switch: &str, on: bool, cause: SwitchCause, outcome: Outcome) {
        let Some(events) = &self.events else {
            return;
        };
        events.push(Event::new(
            &SwitchChanged {
                switch: SwitchName::from_name(switch).unwrap_or(SwitchName::Other),
                on,
                cause,
            },
            outcome,
            crate::acting_ops::now_ms(),
        ));
    }
}

impl ClusterNode {
    pub fn start(
        setup: ClusterSetup,
        net: NetSide,
        room: Arc<dyn Room>,
        local: Arc<dyn LocalCalls>,
        hooks: Arc<dyn Hooks>,
        audit: ClusterLog,
    ) -> Result<Arc<ClusterNode>, String> {
        let me = NodeId::from_fingerprint(&net.fingerprint)
            .ok_or_else(|| "the node certificate has no usable fingerprint".to_string())?;
        let (tx, rx) = channel();
        let shared = Arc::new(Shared::default());
        let mut driver = Driver::new(
            setup,
            net,
            me.clone(),
            tx.clone(),
            shared.clone(),
            Parts {
                room,
                local,
                hooks,
                audit,
            },
        );
        let thread = std::thread::Builder::new()
            .name("cluster-node".into())
            .spawn(move || driver.run(rx))
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(ClusterNode {
            me,
            tx,
            shared,
            thread: Mutex::new(Some(thread)),
        }))
    }

    pub fn me(&self) -> &NodeId {
        &self.me
    }

    pub fn status(&self) -> Value {
        let status = lock(&self.shared.status).clone();
        if status.is_null() {
            return json!({"cluster": Value::Null, "joining": Value::Null, "me": self.me, "members": []});
        }
        status
    }

    pub fn started(&self) -> bool {
        !lock(&self.shared.status).is_null()
    }

    pub fn state(&self) -> Option<ClusterState> {
        lock(&self.shared.state).clone()
    }

    pub fn submit(&self) -> Submit {
        Submit::new(self.tx.clone())
    }

    pub fn observe(&self, observed: Observed) {
        let _ = self.tx.send(In::Core(Input::Observed { observed }));
    }

    pub fn set_link(&self, on: bool) {
        let _ = self.tx.send(In::Link(on));
    }

    pub fn tell(&self, topic: &str, name: &str, data: Value) {
        let _ = self
            .tx
            .send(In::Tell(topic.to_string(), name.to_string(), data));
    }

    pub fn tell_to(&self, nodes: Vec<NodeId>, topic: &str, name: &str, data: Value) {
        self.send_to(nodes, false, topic, name, data);
    }

    pub fn tell_clients(&self, nodes: Vec<NodeId>, topic: &str, name: &str, data: Value) {
        self.send_to(nodes, true, topic, name, data);
    }

    fn send_to(&self, nodes: Vec<NodeId>, clients: bool, topic: &str, name: &str, data: Value) {
        let _ = self.tx.send(In::TellTo(
            nodes,
            clients,
            topic.to_string(),
            name.to_string(),
            data,
        ));
    }

    fn wait(&self, make: impl FnOnce(Answer) -> In) -> Result<Value, ApiError> {
        self.wait_within(make, LOCAL_WAIT)
    }

    fn wait_within(
        &self,
        make: impl FnOnce(Answer) -> In,
        within: Duration,
    ) -> Result<Value, ApiError> {
        let (answer, rx) = channel();
        self.tx
            .send(make(answer))
            .map_err(|_| ApiError::internal("the cluster node has stopped"))?;
        match rx.recv_timeout(within) {
            Ok(result) => result.map_err(api_error),
            Err(_) => Err(ApiError::new(
                ErrorCode::Failed,
                "the cluster node didn't answer",
            )),
        }
    }

    pub fn local(&self, cmd: LocalCmd) -> Result<Value, ApiError> {
        self.wait(|answer| In::Local(cmd, Some(answer)))
    }

    pub fn local_within(&self, cmd: LocalCmd, within: Duration) -> Result<Value, ApiError> {
        self.wait_within(|answer| In::Local(cmd, Some(answer)), within)
    }

    pub fn local_wire(&self, cmd: LocalCmd, within: Duration) -> Result<Value, WireError> {
        let (answer, rx) = channel();
        self.tx
            .send(In::Local(cmd, Some(answer)))
            .map_err(|_| WireError::new("not_sent", "the cluster node has stopped"))?;
        rx.recv_timeout(within)
            .unwrap_or_else(|_| Err(WireError::new("timeout", "the cluster node didn't answer")))
    }

    pub fn create(&self, name: &str) -> Result<Value, ApiError> {
        self.wait(|answer| In::Create(name.to_string(), answer))
    }

    pub fn join_token(&self) -> Result<Value, ApiError> {
        self.wait(|answer| In::Token(None, answer))
    }

    pub fn join_token_for(&self, minter: NodeId) -> Result<Value, ApiError> {
        self.wait(|answer| In::Token(Some(minter), answer))
    }

    pub fn invite(&self, invite: Invite) -> Result<Value, ApiError> {
        self.wait(|answer| In::Invite(None, invite, answer))
    }

    pub fn invite_for(&self, minter: NodeId, invite: Invite) -> Result<Value, ApiError> {
        self.wait(|answer| In::Invite(Some(minter), invite, answer))
    }

    pub fn join(&self, token: &str, headless: bool) -> Result<Value, ApiError> {
        self.wait(|answer| In::Join(token.to_string(), headless, answer))
    }

    pub fn rejoin_home(&self) -> Option<NodeId> {
        lock(&self.shared.rejoin).clone()
    }

    pub fn close(&self) {
        let _ = self.tx.send(In::Stop);
        let Some(thread) = lock(&self.thread).take() else {
            return;
        };
        let deadline = std::time::Instant::now() + CLOSE_WAIT;
        while !thread.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if thread.is_finished() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
#[path = "node_tests.rs"]
mod tests;
