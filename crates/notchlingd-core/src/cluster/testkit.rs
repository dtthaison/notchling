use crate::acting_ops_tests::FakeRoom;
use crate::cluster_node::{
    ClusterLog, ClusterNode, ClusterSetup, Hooks, LocalCalls, NetSide, NoHooks,
};
use crate::cluster_versions::own;
use crate::event_assert::text;
use crate::late_emit::Events;
use notchling_cluster::wire::Origin;
use notchling_cluster::NodeId;
use notchling_cluster_net::{
    fingerprint, Conn, Error, LinkEvents, Listener, MemNet, MemTransport, Pins, Transport,
};
use notchling_events::{MemorySink, Salt};
use notchling_local_api::ApiError;
use notchling_platform::waiting::Breaks;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static NEXT: AtomicU64 = AtomicU64::new(0);

pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(tag: &str) -> Dir {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let name = format!("nlc-{tag}-{}-{n}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Dir(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
pub struct FakeCalls {
    pub calls: Mutex<Vec<(String, Value, Origin)>>,
}

impl LocalCalls for FakeCalls {
    fn call(&self, op: &str, args: &Value, origin: &Origin) -> Result<Value, ApiError> {
        self.calls
            .lock()
            .unwrap()
            .push((op.to_string(), args.clone(), origin.clone()));
        Ok(json!({"session": format!("s-{op}")}))
    }
}

pub struct Counting {
    pub inner: MemTransport,
    pub listens: AtomicUsize,
    pub dials: AtomicUsize,
    pub sent: Arc<Mutex<Vec<String>>>,
    pub breaks: Mutex<Option<Arc<Breaks>>>,
}

impl Counting {
    pub fn sent_lines(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }
}

struct TapConn {
    inner: Arc<dyn Conn>,
    sent: Arc<Mutex<Vec<String>>>,
}

impl Conn for TapConn {
    fn id(&self) -> u64 {
        self.inner.id()
    }

    fn send(&self, line: Vec<u8>) -> Result<(), Error> {
        self.sent
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(&line).into_owned());
        self.inner.send(line)
    }

    fn peer_fingerprint(&self) -> String {
        self.inner.peer_fingerprint()
    }

    fn is_open(&self) -> bool {
        self.inner.is_open()
    }

    fn close(&self) {
        self.inner.close()
    }
}

struct TapEvents {
    inner: Arc<dyn LinkEvents>,
    sent: Arc<Mutex<Vec<String>>>,
}

impl LinkEvents for TapEvents {
    fn opened(&self, conn: Arc<dyn Conn>) {
        self.inner.opened(Arc::new(TapConn {
            inner: conn,
            sent: self.sent.clone(),
        }));
    }

    fn line(&self, peer_fp: &str, line: Vec<u8>) {
        self.inner.line(peer_fp, line);
    }

    fn closed(&self, peer_fp: &str, conn_id: u64) {
        self.inner.closed(peer_fp, conn_id);
    }

    fn breaks(&self) -> Option<Arc<Breaks>> {
        self.inner.breaks()
    }
}

impl Transport for Counting {
    fn addrs(&self) -> Vec<String> {
        self.inner.addrs()
    }

    fn dial(
        &self,
        addrs: &[String],
        port: u16,
        expect: &str,
        events: Arc<dyn LinkEvents>,
    ) -> Result<Arc<dyn Conn>, Error> {
        self.dials.fetch_add(1, Ordering::SeqCst);
        let events = Arc::new(TapEvents {
            inner: events,
            sent: self.sent.clone(),
        });
        self.inner.dial(addrs, port, expect, events)
    }

    fn listen(&self, port: u16, events: Arc<dyn LinkEvents>) -> Result<Listener, Error> {
        self.listens.fetch_add(1, Ordering::SeqCst);
        *self.breaks.lock().unwrap() = events.breaks();
        let events = Arc::new(TapEvents {
            inner: events,
            sent: self.sent.clone(),
        });
        self.inner.listen(port, events)
    }
}

pub struct TestNode {
    pub node: Arc<ClusterNode>,
    pub fp: String,
    pub room: Arc<FakeRoom>,
    pub calls: Arc<FakeCalls>,
    pub transport: Arc<Counting>,
    pub sink: Arc<MemorySink>,
    pub log: ClusterLog,
    pub dir: Dir,
}

pub fn test_log() -> (Arc<MemorySink>, ClusterLog) {
    let sink = Arc::new(MemorySink::new());
    let log = ClusterLog::new(Events::fixed(sink.clone(), Salt([0; 32])));
    (sink, log)
}

pub(crate) fn events_text(sink: &MemorySink) -> String {
    let field = |event: &notchling_events::Event, name: &str| {
        text(event, name).unwrap_or_else(|| "-".to_string())
    };
    sink.events()
        .iter()
        .map(|e| {
            format!(
                "{} step={} switch={} on={} cause={} peer={} op={} {}\n",
                e.spec.name,
                field(e, "step"),
                field(e, "switch"),
                field(e, "on"),
                field(e, "cause"),
                field(e, "peer"),
                field(e, "op"),
                e.outcome.name()
            )
        })
        .collect()
}

impl TestNode {
    pub fn id(&self) -> NodeId {
        self.node.me().clone()
    }

    pub fn cluster_dir(&self) -> PathBuf {
        self.dir.path().join("cluster")
    }

    pub fn audit_text(&self) -> String {
        events_text(&self.sink)
    }
}

impl Drop for TestNode {
    fn drop(&mut self) {
        self.node.close();
    }
}

pub struct Opts {
    pub name: &'static str,
    pub os: &'static str,
    pub client: bool,
    pub fixture: bool,
    pub cluster_dir: Option<PathBuf>,
    pub hooks: Option<Arc<dyn Hooks>>,
    pub local: Option<Arc<dyn LocalCalls>>,
    pub fingerprint: Option<String>,
    pub headless: bool,
    pub room: Option<Arc<FakeRoom>>,
    pub tools: Vec<(notchling_engine::versions::Tool, &'static str)>,
}

impl Opts {
    pub fn named(name: &'static str) -> Opts {
        Opts {
            name,
            os: "linux",
            client: false,
            fixture: false,
            cluster_dir: None,
            hooks: None,
            local: None,
            fingerprint: None,
            headless: false,
            room: None,
            tools: Vec::new(),
        }
    }
}

pub fn node(net: &Arc<MemNet>, opts: Opts) -> TestNode {
    let dir = Dir::new(opts.name);
    let fp = opts.fingerprint.clone().unwrap_or_else(|| {
        fingerprint(format!("{}-{}", opts.name, dir.path().display()).as_bytes())
    });
    let pins = Pins::default();
    let transport = Arc::new(Counting {
        inner: MemTransport::on(net, &fp, pins.clone()),
        listens: AtomicUsize::new(0),
        dials: AtomicUsize::new(0),
        sent: Arc::default(),
        breaks: Mutex::default(),
    });
    let room = opts.room.clone().unwrap_or_default();
    let calls = Arc::new(FakeCalls::default());
    let mut versions = own();
    versions.os = opts.os.to_string();
    for (tool, version) in &opts.tools {
        let parsed = notchling_engine::versions::Version::parse(version).expect("a version");
        versions.tools.insert(*tool, parsed);
    }
    let setup = ClusterSetup {
        cluster_dir: opts
            .cluster_dir
            .unwrap_or_else(|| dir.path().join("cluster")),
        fixture: opts.fixture,
        loopback_ok: false,
        port: 47823,
        versions,
        client: opts.client,
        name: opts.name.to_string(),
        tick: Duration::from_millis(50),
        versions_gap_ms: 0,
        probe: None,
    };
    let (sink, log) = test_log();
    let node = ClusterNode::start(
        setup,
        NetSide {
            transport: transport.clone(),
            pins,
            fingerprint: fp.clone(),
        },
        room.clone(),
        opts.local.unwrap_or_else(|| calls.clone()),
        opts.hooks.unwrap_or_else(|| Arc::new(NoHooks)),
        log.clone(),
    )
    .unwrap();
    TestNode {
        node,
        fp,
        room,
        calls,
        transport,
        sink,
        log,
        dir,
    }
}

pub fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("never happened: {what}");
}

pub fn member<'a>(status: &'a Value, id: &NodeId) -> Option<&'a Value> {
    status["members"]
        .as_array()?
        .iter()
        .find(|m| m["id"] == json!(id))
}

pub fn online(status: &Value, id: &NodeId) -> bool {
    member(status, id).is_some_and(|m| m["online"] == json!(true) && m["state"] == "active")
}

pub fn pair(net: &Arc<MemNet>, home: Opts, worker: Opts) -> (TestNode, TestNode) {
    let headless = worker.headless;
    let a = node(net, home);
    let b = node(net, worker);
    a.node.set_link(true);
    b.node.set_link(true);
    a.node.create("home").unwrap();
    let token = a.node.join_token().unwrap()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let joined = b.node.join(&token, headless).unwrap();
    assert_eq!(joined["state"], "pending", "{joined}");
    a.node
        .local(notchling_cluster::LocalCmd::Approve {
            node: b.id(),
            client: false,
            can_be_master: false,
        })
        .unwrap();
    eventually("both see both online", || {
        online(&a.node.status(), &b.id()) && online(&b.node.status(), &a.id())
    });
    (a, b)
}
