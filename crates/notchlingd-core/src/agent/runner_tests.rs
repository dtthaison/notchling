use super::*;
use crate::acting_ops_tests::FakeRoom;
use notchling_engine::tools::acp::fake::{FakeHandle, FakeSpawner, Responder};
use notchling_engine::tools::notchling_agent::remove as agent_remove;
use notchling_engine::tools::notchling_agent::Delivery;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

pub const A: &str = "5a1b0001-0000-4000-8000-000000000001";
pub(crate) const A_TEXT: &str = include_str!(
    "../../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);
const LATER: i64 = 4_000_000_000_000;
const WAIT: Duration = Duration::from_secs(10);

pub struct Dir(pub PathBuf);

impl Dir {
    pub(crate) fn new(tag: &str) -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "notchlingd-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Dir(path)
    }

    pub(crate) fn write(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Keys {
    pub calls: Mutex<Vec<(String, String)>>,
    pub give: bool,
}

impl KeySource for Keys {
    fn release(&self, endpoint: &str, folder: &str) -> Result<Option<Key>, ApiError> {
        self.calls
            .lock()
            .unwrap()
            .push((endpoint.to_string(), folder.to_string()));
        Ok(self.give.then(|| Key {
            entry: "agent-local".to_string(),
            value: Zeroizing::new("fake-key-value-0001".to_string()),
        }))
    }
}

pub(crate) fn options(current: &str) -> Value {
    json!([{"id": "model", "name": "Model", "type": "select", "currentValue": current,
        "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}]}])
}

pub(crate) fn responder() -> Responder {
    let next = Arc::new(AtomicUsize::new(0));
    Arc::new(move |message: &Value, host: &FakeHandle| {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
            return;
        };
        if method == "session/prompt" {
            if let Some(outbox) = message["params"]["_meta"]
                .get("outbox")
                .filter(|o| o.is_string())
            {
                host.push(&json!({"jsonrpc": "2.0", "method": "_notchling/accepted",
                    "params": {"sessionId": message["params"]["sessionId"], "outbox": outbox}}));
            }
            return;
        }
        let result = match method {
            "initialize" => json!({}),
            "session/new" => json!({
                "sessionId": format!("s{}", next.fetch_add(1, Ordering::SeqCst)),
                "configOptions": options("a"),
            }),
            "session/load" => json!({"configOptions": options("a")}),
            "_notchling/queue" | "_notchling/steer" | "session/set_config_option" => json!({}),
            _ => return,
        };
        host.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    })
}

pub(crate) fn pick() -> Pick {
    Pick {
        endpoint: "local".into(),
        model: "m1".into(),
        mode: "ask".into(),
        network: None,
    }
}

pub struct Rig {
    pub hosts: Arc<AgentHosts>,
    pub acting: Arc<Acting>,
    pub spawner: Arc<FakeSpawner>,
    pub keys: Arc<Keys>,
    pub room: Arc<FakeRoom>,
    pub dir: Dir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        shut(&self.hosts, &self.spawner);
    }
}

pub(crate) fn shut(hosts: &AgentHosts, spawner: &FakeSpawner) {
    hosts.close();
    for host in spawner.spawned() {
        host.die(None);
    }
}

pub(crate) fn home() -> Dir {
    let dir = Dir::new("hosts");
    dir.write(&format!("agent/sessions/2026/12/05/{A}.jsonl"), A_TEXT);
    dir
}

pub fn rig(on: bool, give: bool) -> Rig {
    rig_with(Arc::new(Acting::in_memory(on)), give)
}

pub(crate) type Quiet = Arc<Mutex<Vec<&'static str>>>;

pub(crate) fn responder_unless(quiet: Quiet) -> Responder {
    let good = responder();
    Arc::new(move |message: &Value, host: &FakeHandle| {
        let method = message["method"].as_str().unwrap_or_default();
        if !quiet.lock().unwrap().contains(&method) {
            good(message, host);
        }
    })
}

pub(crate) fn open_unlocked(r: &Rig, id: &str) {
    let end = Instant::now() + WAIT;
    loop {
        match r.hosts.runner.open(id, "/work/demo") {
            Err(RunError::Closing) if Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(2));
            }
            made => return made.unwrap(),
        }
    }
}

pub(crate) fn close_unlocked(r: &Rig, id: &str) {
    r.hosts.runner.close(id);
}

pub(crate) fn rig_with(acting: Arc<Acting>, give: bool) -> Rig {
    rig_answering(acting, give, responder(), 0.05)
}

pub(crate) fn rig_answering(
    acting: Arc<Acting>,
    give: bool,
    responder: Responder,
    kill_after: f64,
) -> Rig {
    let dir = home();
    let room = Arc::new(FakeRoom::default());
    let spawner = Arc::new(FakeSpawner::with_responder(responder));
    let keys = Arc::new(Keys {
        calls: Mutex::new(Vec::new()),
        give,
    });
    let hosts = AgentHosts::new(
        acting.clone(),
        room.clone(),
        spawner.clone(),
        keys.clone(),
        HostSetup {
            home: dir.0.join("agent"),
            trash: dir.0.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing: Timing {
                kill_after,
                ..Timing::default()
            },
        },
    );
    Rig {
        hosts,
        acting,
        spawner,
        keys,
        room,
        dir,
    }
}

pub(crate) fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn work(r: &Rig, id: &str) {
    r.hosts
        .runner
        .prompt(id, "/work/demo", "hello", "o1", Delivery::Queue)
        .unwrap();
    until("working", || r.hosts.is_working(id));
}

fn cancels(host: &FakeHandle) -> usize {
    host.written()
        .iter()
        .filter(|m| m["method"] == "session/cancel")
        .count()
}

#[test]
fn a_start_with_acting_off_is_refused_and_spawns_nothing() {
    let r = rig(false, true);
    let e = r.hosts.start("/work", &pick()).unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(r.spawner.calls().is_empty());
    assert!(r.keys.calls.lock().unwrap().is_empty());
    assert!(r.hosts.open(A).is_err());
    assert!(r.spawner.calls().is_empty());
}

#[test]
fn a_start_with_acting_on_spawns_the_acp_host_in_the_folder() {
    let r = rig(true, true);
    let id = r.hosts.start("/work", &pick()).unwrap();
    assert_eq!(id, "s0");
    let (program, args, folder) = r.spawner.calls().remove(0);
    assert_eq!(program, "/fake/notchling");
    assert_eq!(args, ["agent", "acp"]);
    assert_eq!(folder, "/work");
    assert!(r.hosts.is_open("notchling:s0"));
    assert_eq!(r.hosts.hosts(), ["s0"]);
}

#[test]
fn the_key_goes_to_the_host_in_its_environment_and_nowhere_else() {
    let r = rig(true, true);
    r.hosts.start("/work", &pick()).unwrap();
    assert_eq!(
        *r.keys.calls.lock().unwrap(),
        [("local".to_string(), "/work".to_string())]
    );
    let env = r.spawner.envs().remove(0);
    assert!(env.contains(&(KEY_VAR.to_string(), "fake-key-value-0001".to_string())));
    assert!(env.contains(&(KEY_ENTRY_VAR.to_string(), "agent-local".to_string())));
    let (_, args, _) = r.spawner.calls().remove(0);
    assert!(!format!("{args:?}").contains("fake-key-value"));
    let host = r.spawner.spawned().remove(0);
    assert!(!format!("{:?}", host.written()).contains("fake-key-value"));
}

#[test]
fn an_endpoint_without_a_key_spawns_with_no_key_in_the_environment() {
    let r = rig(true, false);
    r.hosts.start("/work", &pick()).unwrap();
    assert!(r.spawner.envs().remove(0).is_empty());
}

#[test]
fn a_refused_key_refuses_the_start() {
    struct Refuses;
    impl KeySource for Refuses {
        fn release(&self, _: &str, _: &str) -> Result<Option<Key>, ApiError> {
            Err(ApiError::new(ErrorCode::Failed, "The Vault is off."))
        }
    }
    let r = rig(true, true);
    let hosts = AgentHosts::new(
        r.acting.clone(),
        r.room.clone(),
        r.spawner.clone(),
        Arc::new(Refuses),
        HostSetup {
            home: r.dir.0.join("agent"),
            trash: r.dir.0.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing: Timing::default(),
        },
    );
    let e = hosts.start("/work", &pick()).unwrap_err();
    assert!(e.message.contains("The Vault is off."), "{}", e.message);
    assert!(r.spawner.calls().is_empty());
}

#[test]
fn an_interrupt_sends_a_cancel_to_a_working_session_only() {
    let r = rig(true, false);
    let id = r.hosts.start("/work/demo", &pick()).unwrap();
    let host = r.spawner.spawned().remove(0);
    assert!(r.hosts.interrupt(&id).is_err(), "idle: nothing to stop");
    assert_eq!(cancels(&host), 0);
    work(&r, &id);
    assert_eq!(
        r.hosts.interrupt(&format!("notchling:{id}")).unwrap(),
        json!({"sent": true})
    );
    until("session/cancel", || cancels(&host) == 1);
    assert!(r.hosts.interrupt("notchling:nope").is_err());
}

#[test]
fn a_stop_closes_the_host() {
    let r = rig(true, false);
    let id = r.hosts.start("/work", &pick()).unwrap();
    assert_eq!(r.hosts.stop(&id).unwrap(), json!({"stopped": true}));
    until("the host to close", || !r.hosts.is_open(&id));
    assert!(r.hosts.stop(&id).is_err());
    assert!(r.spawner.spawned().remove(0).input_closed());
}

#[test]
fn removing_an_idle_session_closes_its_host_then_trashes_it() {
    let r = rig(true, false);
    r.hosts.open(A).unwrap();
    assert!(r.hosts.is_open(A));
    r.hosts.close_for_remove(&format!("notchling:{A}")).unwrap();
    assert!(!r.hosts.is_open(A));
    let home = r.dir.0.join("agent");
    let trash = r.dir.0.join("trash");
    agent_remove::remove(&home, &trash, &format!("notchling:{A}"), LATER, &|_| false).unwrap();
    assert!(trash.join(format!("{A}.jsonl")).is_file());
    assert!(agent_list::find(&home, A).is_none());
}

#[test]
fn removing_a_session_that_is_not_hosted_goes_straight_on() {
    let r = rig(true, false);
    r.hosts.close_for_remove(A).unwrap();
    assert!(r.spawner.calls().is_empty());
}

#[test]
fn removing_a_working_session_is_refused_and_leaves_it_running() {
    let r = rig(true, false);
    r.hosts.open(A).unwrap();
    work(&r, A);
    let e = r.hosts.close_for_remove(A).unwrap_err();
    assert!(e.message.contains("still running"), "{}", e.message);
    assert!(r.hosts.is_open(A));
    assert!(r.hosts.is_working(A));
}

#[test]
fn the_state_shows_working_and_the_options() {
    let r = rig(true, false);
    let id = r.hosts.start("/work/demo", &pick()).unwrap();
    let idle = r.hosts.state(&id);
    assert_eq!(idle["id"], format!("notchling:{id}"));
    assert_eq!(idle["open"], true);
    assert_eq!(idle["working"], false);
    assert_eq!(idle["options"][0]["id"], "model");
    work(&r, &id);
    assert_eq!(r.hosts.state(&format!("notchling:{id}"))["working"], true);
    let gone = r.hosts.state("notchling:nope");
    assert_eq!(gone["open"], false);
    assert_eq!(gone["options"], json!([]));
}

fn announce(host: &FakeHandle, id: &str, note: &str, kind: Option<&str>) {
    host.push(
        &json!({"jsonrpc": "2.0", "method": format!("_notchling/turn_{note}"),
        "params": {"sessionId": id, "kind": kind, "stopReason": "end_turn", "error": null}}),
    );
}

#[test]
fn a_compacting_host_is_busy_without_a_running_turn() {
    let r = rig(true, false);
    let id = r.hosts.start("/work/demo", &pick()).unwrap();
    let row = format!("notchling:{id}");
    let host = r.spawner.spawned().pop().unwrap();
    announce(&host, &id, "start", Some("compact"));
    until("busy", || r.hosts.is_working(&id));
    assert!(r.hosts.busy_turn(&row));
    assert_eq!(r.hosts.working(), Vec::<String>::new());
    announce(&host, &id, "start", None);
    until("the turn behind it", || !r.hosts.working().is_empty());
    announce(&host, &id, "end", Some("compact"));
    assert_eq!(r.hosts.working(), [row]);
    announce(&host, &id, "end", None);
    until("idle", || !r.hosts.is_working(&id));
}

fn changes(r: &Rig) -> Vec<Value> {
    let events = r.room.events.lock().unwrap();
    events
        .iter()
        .filter(|(event, _)| event == "session.changed")
        .map(|(_, data)| data.clone())
        .filter(|data| data["change"] != "started")
        .collect()
}

#[test]
fn the_state_says_when_the_host_is_only_compacting() {
    let r = rig(true, false);
    let id = r.hosts.start("work/demo", &pick()).unwrap();
    let row = format!("notchling:{id}");
    let host = r.spawner.spawned().pop().unwrap();
    assert!(r.hosts.state(&row)["compacting"].is_null());
    announce(&host, &id, "start", Some("compact"));
    until("busy", || r.hosts.is_working(&id));
    assert_eq!(r.hosts.state(&row)["compacting"], true);
    assert_eq!(r.hosts.state(&row)["working"], true);
    announce(&host, &id, "start", None);
    until("the turn behind it", || !r.hosts.working().is_empty());
    assert!(r.hosts.state(&row)["compacting"].is_null());
    announce(&host, &id, "end", Some("compact"));
    announce(&host, &id, "end", None);
    until("idle", || !r.hosts.is_working(&id));
    assert!(r.hosts.state(&row)["compacting"].is_null());
}

#[test]
fn a_stopped_compaction_is_published_apart_from_one_that_compacted() {
    let r = rig(true, false);
    let id = r.hosts.start("work/demo", &pick()).unwrap();
    let host = r.spawner.spawned().pop().unwrap();
    for (stop, compacted) in [
        ("cancelled", false),
        ("end_turn", true),
        ("end_turn", false),
    ] {
        r.room.events.lock().unwrap().clear();
        announce(&host, &id, "start", Some("compact"));
        host.push(&json!({"jsonrpc": "2.0", "method": "_notchling/turn_end",
            "params": {"sessionId": id, "kind": "compact", "stopReason": stop,
                "compacted": compacted, "error": null}}));
        until("the end of it", || changes(&r).len() == 2);
        let told = changes(&r);
        assert_eq!(told[0]["change"], "working");
        assert_eq!(told[0]["kind"], "compact");
        assert_eq!(told[1]["change"], "compacted");
        assert_eq!(told[1]["stop"], stop);
        assert_eq!(told[1]["compacted"], compacted);
        assert!(told[1]["kind"].is_null());
    }
    r.room.events.lock().unwrap().clear();
    work(&r, &id);
    until("the turn", || !changes(&r).is_empty());
    assert_eq!(changes(&r)[0]["change"], "working");
    assert!(changes(&r)[0]["kind"].is_null());
}

#[test]
fn closing_the_daemon_closes_every_host() {
    let r = rig(true, false);
    let a = r.hosts.start("/work/a", &pick()).unwrap();
    let b = r.hosts.start("/work/b", &pick()).unwrap();
    assert_eq!(r.hosts.hosts().len(), 2);
    r.hosts.close();
    until("both hosts to close", || {
        !r.hosts.is_open(&a) && !r.hosts.is_open(&b)
    });
    for host in r.spawner.spawned() {
        assert!(host.input_closed());
    }
}

#[test]
fn turning_acting_off_closes_every_host_and_blocks_new_ones() {
    let r = rig(true, false);
    let id = r.hosts.start("/work", &pick()).unwrap();
    r.acting.set(false);
    r.hosts.acting_off();
    until("the host to close", || !r.hosts.is_open(&id));
    assert!(r.hosts.start("/work", &pick()).is_err());
}

#[test]
fn the_idle_minutes_come_from_the_settings_and_stay_in_range() {
    let dir = Dir::new("idle");
    assert_eq!(idle_timing(&dir.0).idle, 600.0);
    for (setting, minutes) in [(3, 3.0), (0, 1.0), (9999, 120.0)] {
        Settings::open(&dir.0.join("settings.json"))
            .unwrap()
            .set_unchecked(IDLE_KEY, json!(setting))
            .unwrap();
        assert_eq!(idle_timing(&dir.0).idle, minutes * 60.0, "{setting}");
    }
}

struct Unrecorded(Keys);

impl KeySource for Unrecorded {
    fn release(&self, endpoint: &str, folder: &str) -> Result<Option<Key>, ApiError> {
        self.0.release(endpoint, folder)
    }

    fn record(&self, _: &str, _: &Key, _: &str) -> bool {
        false
    }
}

#[test]
fn a_key_whose_use_cannot_be_recorded_never_reaches_a_child() {
    let dir = Dir::new("unrecorded");
    let spawner = Arc::new(FakeSpawner::with_responder(responder()));
    let hosts = AgentHosts::new(
        Arc::new(Acting::in_memory(true)),
        Arc::new(FakeRoom::default()),
        spawner.clone(),
        Arc::new(Unrecorded(Keys {
            calls: Mutex::new(Vec::new()),
            give: true,
        })),
        HostSetup {
            home: dir.0.join("agent"),
            trash: dir.0.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing: Timing::default(),
        },
    );
    assert!(hosts.start("/work", &pick()).is_err());
    assert!(spawner.calls().is_empty(), "a child was spawned");
    assert!(spawner.envs().is_empty());
}

struct Order {
    keys: Keys,
    recorded: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
}

impl KeySource for Order {
    fn release(&self, endpoint: &str, folder: &str) -> Result<Option<Key>, ApiError> {
        self.keys.release(endpoint, folder)
    }

    fn record(&self, _: &str, _: &Key, _: &str) -> bool {
        self.recorded.store(true, Ordering::SeqCst);
        true
    }

    fn unstarted(&self, _: &str, _: &Key, _: &str) {
        self.failed.store(true, Ordering::SeqCst);
    }
}

struct Checking {
    inner: FakeSpawner,
    recorded: Arc<AtomicBool>,
    seen: Arc<AtomicBool>,
}

impl Spawner for Checking {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        self.spawn_with_env(program, args, folder, &[])
    }

    fn spawn_with_env(
        &self,
        program: &str,
        args: &[String],
        folder: &str,
        env: &[(String, String)],
    ) -> Result<Spawned, String> {
        self.seen
            .store(self.recorded.load(Ordering::SeqCst), Ordering::SeqCst);
        self.inner.spawn_with_env(program, args, folder, env)
    }
}

#[test]
fn the_use_of_a_key_is_recorded_before_the_child_gets_it_and_a_failed_spawn_is_noted() {
    let dir = Dir::new("order");
    let (recorded, failed, seen) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let spawner = Arc::new(Checking {
        inner: FakeSpawner::with_responder(responder()),
        recorded: recorded.clone(),
        seen: seen.clone(),
    });
    let hosts = AgentHosts::new(
        Arc::new(Acting::in_memory(true)),
        Arc::new(FakeRoom::default()),
        spawner.clone(),
        Arc::new(Order {
            keys: Keys {
                calls: Mutex::new(Vec::new()),
                give: true,
            },
            recorded: recorded.clone(),
            failed: failed.clone(),
        }),
        HostSetup {
            home: dir.0.join("agent"),
            trash: dir.0.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing: Timing::default(),
        },
    );
    hosts.start("/work", &pick()).unwrap();
    assert!(seen.load(Ordering::SeqCst), "spawned before the record");
    assert!(!failed.load(Ordering::SeqCst));
    spawner.inner.refuse_with("no such program");
    assert!(hosts.start("/work", &pick()).is_err());
    assert!(
        failed.load(Ordering::SeqCst),
        "the failed spawn was not noted"
    );
    shut(&hosts, &spawner.inner);
}

#[test]
fn a_wait_that_gives_up_says_acting_is_off_once_it_is() {
    let r = rig(true, false);
    let epoch = r.hosts.admit().unwrap();
    assert_eq!(r.hosts.gave_up(epoch).code, ErrorCode::Failed);
    r.acting.set(false);
    let off = r.hosts.gave_up(epoch);
    assert_eq!(off.code, ErrorCode::Forbidden, "{}", off.message);
    assert_eq!(off.message, ACTING_OFF);
}

#[test]
fn a_started_session_fills_the_agent_catalog_without_an_option_change() {
    use notchling_engine::accounts::fake::PanicHttp;
    use notchling_engine::catalog::live_cache::LiveCache;
    use notchling_engine::catalog::{Catalog, Tool};
    let r = rig(true, false);
    let catalog = Arc::new(crate::catalog_ops::CatalogService::new(
        Catalog::built_in(),
        LiveCache::new(r.dir.0.join("live-models.json")),
        r.dir.0.join("codex"),
        None,
        Arc::new(PanicHttp),
    ));
    r.hosts.attach_catalog(catalog.clone());
    assert!(catalog.live_models(Tool::Notchling).is_empty());
    r.hosts.start("/work/demo", &pick()).unwrap();
    until("the catalog", || {
        !catalog.live_models(Tool::Notchling).is_empty()
    });
    let ids: Vec<String> = catalog
        .live_models(Tool::Notchling)
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, ["a", "b"]);
    assert!(catalog.is_allowed(Tool::Notchling, "b"));
}
