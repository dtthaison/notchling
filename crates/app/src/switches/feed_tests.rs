use super::*;
use crate::acting::Acting;
use crate::actions::Actions;
use crate::phone::bridge::Bridge;
use crate::remembered::{Loaded, Memory, SwitchStore};
use crate::switches::restart::{
    turn_back_on, turn_on_picked, Area, LiveTurnOn, RestartNotice, TurnOn,
};
use crate::testutil::{Noted, Scratch};
use notchling_local_api::{
    Allowlist, ApiError, Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle, Tier,
};
use std::path::Path;
use std::thread::JoinHandle;

type Running = (ServerHandle, JoinHandle<std::io::Result<()>>);
type Calls = Arc<Mutex<Vec<(String, Value)>>>;

struct Daemon {
    calls: Calls,
    on: Mutex<Switches>,
    turned_off: Vec<&'static str>,
}

impl Handler for Daemon {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::SETTINGS_SWITCHES => Some(OpSpec::AGENT_READ),
            ops::SETTINGS_SET_SWITCH | ops::VAULT_PENDING => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, _: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((op.to_owned(), args.clone()));
        let mut on = self.on.lock().unwrap_or_else(|e| e.into_inner());
        match op {
            ops::SETTINGS_SWITCHES => Ok(json!({
                "accounts": on.accounts, "vault": on.vault, "install": on.install,
                "machines": on.machines, "bots": on.bots,
                "turnedOff": self.turned_off
            })),
            ops::VAULT_PENDING => Ok(json!({
                "approvals": [{"id": "ap-early", "names": ["github"], "command": "gh api /user"}],
                "requests": []
            })),
            _ => {
                on.apply(args);
                Ok(args.clone())
            }
        }
    }

    fn topics(&self) -> &[&str] {
        &["settings", "accounts", "providers", "limits", "vault"]
    }

    fn topic_tier(&self, _: &str) -> Tier {
        Tier::App
    }
}

fn serve(socket: &Path, calls: &Calls) -> Running {
    serve_after(socket, calls, Vec::new())
}

fn serve_after(socket: &Path, calls: &Calls, turned_off: Vec<&'static str>) -> Running {
    Server::bind(
        ServerConfig {
            socket: socket.to_path_buf(),
            allowlist: Allowlist::new([std::env::current_exe().expect("this test binary")]),
            events: None,
            version: "test".into(),
            limits: Limits::default(),
        },
        Arc::new(Daemon {
            calls: calls.clone(),
            on: Mutex::new(Switches::all_off()),
            turned_off,
        }),
    )
    .expect("bind")
    .spawn()
    .expect("serve")
}

struct Direct {
    socket: std::path::PathBuf,
}

impl Transport for Direct {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        let options = ConnectOptions {
            check_server: false,
            ..ConnectOptions::default()
        };
        Client::connect_with(&self.socket, ClientKind::App, "test", &options)?.call(op, args)
    }
}

fn start(socket: &Path) -> SwitchFeed {
    start_with(socket, Arc::default())
}

fn start_with(socket: &Path, restart: Arc<RestartNotice>) -> SwitchFeed {
    let config = FeedConfig {
        socket: socket.to_path_buf(),
        version: "test".into(),
        check_server: false,
        backoff: Backoff {
            first: Duration::from_millis(20),
            max: Duration::from_millis(80),
        },
    };
    SwitchFeed::start(
        config,
        Arc::new(Direct {
            socket: socket.to_path_buf(),
        }),
        restart,
    )
}

fn wait_until(what: &str, ok: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !ok() {
        assert!(Instant::now() < end, "waited for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_remembered_choice_sends_nothing_and_only_the_confirmed_notice_turns_them_on() {
    let scratch = Scratch::new("sf-rs");
    let socket = scratch.path().join(SOCKET_NAME);
    let calls: Calls = Arc::default();
    let daemon = serve(&socket, &calls);
    let notice = Noted::with(&Area::ALL).notice();
    let feed = start_with(&socket, notice.clone());
    wait_until("the follow", || {
        feed.following() && notice.state().due().len() == Switch::ALL.len()
    });
    let sent: Vec<String> = calls.lock().unwrap().iter().map(|c| c.0.clone()).collect();
    assert_eq!(
        sent,
        ["settings.switches", "vault.pending"],
        "no switch is turned on"
    );
    let waiting = feed.approvals();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0]["id"], "ap-early");
    let s = feed.switches();
    assert!(
        s.attached && !s.vault && !s.accounts && !s.install && !s.machines && !s.bots,
        "{s:?}"
    );
    let confirm = notice.state().confirm().unwrap();
    assert_eq!(
        confirm.areas,
        [
            Area::Accounts,
            Area::Vault,
            Area::Install,
            Area::Machines,
            Area::Bots
        ]
    );
    let failed = turn_back_on(&confirm.areas, &FeedOnly(&feed));
    assert!(failed.is_empty(), "{failed:?}");
    let sets: Vec<Value> = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.0 == "settings.set_switch")
        .map(|c| c.1.clone())
        .collect();
    assert_eq!(
        sets,
        [
            json!({"switch": "accounts", "on": true}),
            json!({"switch": "vault", "on": true}),
            json!({"switch": "install", "on": true}),
            json!({"switch": "machines", "on": true}),
            json!({"switch": "bots", "on": true})
        ]
    );
    assert_eq!(notice.state().offer(), []);
    daemon.0.shutdown();
    let _ = daemon.1.join();
}

#[test]
fn a_restored_choice_says_so_and_a_users_does_not() {
    let scratch = Scratch::new("sf-restored");
    let socket = scratch.path().join(SOCKET_NAME);
    let calls: Calls = Arc::default();
    let daemon = serve(&socket, &calls);
    let notice = Arc::new(RestartNotice::default());
    let feed = start_with(&socket, notice);
    wait_until("the follow", || feed.following());
    feed.choose_as(Switch::Vault, true, true).unwrap();
    feed.choose(Switch::Accounts, true).unwrap();
    let sets: Vec<Value> = calls
        .lock()
        .unwrap()
        .iter()
        .filter(|c| c.0 == "settings.set_switch")
        .map(|c| c.1.clone())
        .collect();
    assert_eq!(
        sets,
        [
            json!({"switch": "vault", "on": true, "restored": true}),
            json!({"switch": "accounts", "on": true})
        ]
    );
    daemon.0.shutdown();
    let _ = daemon.1.join();
}

struct Locked(Mutex<std::sync::mpsc::Receiver<()>>);

impl SwitchStore for Locked {
    fn load(&mut self) -> Loaded {
        let _ = self.0.lock().unwrap().recv_timeout(Duration::from_secs(60));
        Loaded {
            on: [Area::Vault, Area::Acting].into(),
            ask: None,
        }
    }
    fn set(&mut self, _: Area, _: bool) {}
    fn answered(&mut self, _: &[Area]) {}
    fn memory(&self) -> Memory {
        Memory::Kept
    }
}

#[test]
fn a_locked_keychain_holds_up_no_switch_no_chat_and_no_phone() {
    let scratch = Scratch::new("sf-wait");
    let socket = scratch.path().join(SOCKET_NAME);
    let daemon = serve(&socket, &Arc::default());
    let (release, wait) = std::sync::mpsc::channel();
    let notice = RestartNotice::keeping(Box::new(Locked(Mutex::new(wait))));
    let feed = start_with(&socket, notice.clone());
    let up = Arc::new(AtomicBool::new(false));
    let actions = Actions::over(Box::new(Up(up.clone()))).with_restart(notice.clone());
    let bridge = Bridge::over(Box::new(Up(up.clone()))).with_restart(notice.clone());
    let started = Instant::now();
    assert_eq!(actions.refresh(), Acting::Detached);
    bridge.refresh();
    up.store(true, Ordering::SeqCst);
    assert_eq!(actions.refresh(), Acting::On);
    bridge.refresh();
    assert!(bridge.snapshot().attached);
    actions.send(&crate::acting::Request::stop("s1")).unwrap();
    wait_until("the follow", || feed.switches().attached);
    feed.choose(Switch::Vault, true).unwrap();
    feed.choose(Switch::Vault, false).unwrap();
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(!notice.flush(Duration::from_millis(50)), "still locked");
    drop(release);
    assert!(notice.flush(Duration::from_secs(10)));
    assert_eq!(notice.state().due(), [], "vault was turned off meanwhile");
    daemon.0.shutdown();
    let _ = daemon.1.join();
}

struct Up(Arc<AtomicBool>);

impl Transport for Up {
    fn call(&self, op: &str, _: Value) -> Result<Value, ClientError> {
        if !self.0.load(Ordering::SeqCst) {
            return Err(ClientError::NotRunning(std::io::ErrorKind::NotFound.into()));
        }
        Ok(match op {
            "daemon.status" => json!({"acting": true}),
            "bridge.status" => json!({"state": "off"}),
            _ => json!({}),
        })
    }
}

#[test]
fn a_switch_turned_off_while_the_app_was_closed_stays_off_and_is_forgotten() {
    let scratch = Scratch::new("sf-off");
    let socket = scratch.path().join(SOCKET_NAME);
    let daemon = serve_after(&socket, &Arc::default(), vec!["vault", "acting", "cluster"]);
    let kept = Noted::with(&[Area::Acting, Area::Vault, Area::Bots]);
    let notice = kept.notice();
    notice.observe(Area::Acting, Said::Off);
    assert_eq!(notice.state().due(), [], "not before the daemon was heard");
    let _feed = start_with(&socket, notice.clone());
    wait_until("what to restore", || !notice.state().due().is_empty());
    notice.observe(Area::Acting, Said::Off);
    assert_eq!(notice.state().due(), [Area::Bots]);
    assert!(notice.flush(Duration::from_secs(10)));
    assert_eq!(kept.on(), [Area::Bots]);
    daemon.0.shutdown();
    let _ = daemon.1.join();
}

struct Hung;

impl Transport for Hung {
    fn call(&self, _: &str, _: Value) -> Result<Value, ClientError> {
        Err(ClientError::Timeout)
    }
}

#[test]
fn a_yes_to_a_daemon_that_hangs_is_not_lost() {
    let scratch = Scratch::new("sf-hung");
    let kept = Noted::default();
    let notice = kept.notice();
    notice.observe(Area::Vault, Said::Off);
    notice.remember(Loaded {
        ask: Some(crate::remembered::Ask::Moved),
        ..Loaded::default()
    });
    notice.pick(Area::Vault);
    let live = LiveTurnOn {
        actions: Arc::new(Actions::over(Box::new(Hung))),
        bridge: Arc::new(Bridge::over(Box::new(Hung))),
        feed: Arc::new(SwitchFeed::start(
            FeedConfig {
                socket: scratch.path().join(SOCKET_NAME),
                version: "test".into(),
                check_server: false,
                backoff: Backoff::default(),
            },
            Arc::new(Hung),
            notice.clone(),
        )),
    };
    turn_on_picked(
        &[Area::Vault],
        Arc::new(live),
        &notice,
        Duration::from_secs(20),
    );
    let state = notice.state();
    assert!(state.shows() && state.stalled());
    assert_eq!(state.reasons(), Vec::<String>::new());
    assert_eq!(state.picked(), [Area::Vault]);
    assert!(notice.flush(Duration::from_secs(10)));
    assert_eq!(kept.on(), []);
}

struct FeedOnly<'a>(&'a SwitchFeed);

impl TurnOn for FeedOnly<'_> {
    fn turn_on(&self, area: Area) -> Result<(), String> {
        let switch = match area {
            Area::Accounts => Switch::Accounts,
            Area::Vault => Switch::Vault,
            Area::Install => Switch::Install,
            Area::Machines => Switch::Machines,
            Area::Bots => Switch::Bots,
            _ => return Err("not the feed's".into()),
        };
        self.0.choose(switch, true).map(|_| ())
    }
}

#[test]
fn the_app_reads_the_switches_and_follows_the_events() {
    let scratch = Scratch::new("switch-feed");
    let socket = scratch.path().join(SOCKET_NAME);
    let calls: Calls = Arc::default();
    let daemon = serve(&socket, &calls);
    let feed = start(&socket);
    wait_until("the follow", || {
        feed.following() && daemon.0.app_following("vault")
    });
    let s = feed.switches();
    assert!(s.attached && !s.vault && !s.accounts, "{s:?}");
    assert_eq!(
        feed.control_of(Switch::Accounts).tooltip,
        Some(super::super::ACCOUNTS_OFF)
    );
    let sent: Vec<String> = calls.lock().unwrap().iter().map(|c| c.0.clone()).collect();
    assert_eq!(sent, ["settings.switches", "vault.pending"]);
    wait_until("the early approval", || feed.approvals().len() == 1);
    daemon.0.publish(
        "vault",
        "vault.approval.resolved",
        &json!({"id": "ap-early", "decision": "deny"}),
    );
    wait_until("early resolved", || feed.approvals().is_empty());

    daemon.0.publish(
        "settings",
        "settings.switch",
        &json!({"switch": "accounts", "on": true}),
    );
    wait_until("accounts on", || feed.switches().accounts);
    assert!(feed.control_of(Switch::Accounts).enabled);

    daemon.0.publish(
        "vault",
        "vault.approval.pending",
        &json!({"id": "ap-1", "names": ["github"], "command": "gh api", "folder": "/w"}),
    );
    wait_until("the approval", || !feed.approvals().is_empty());
    assert_eq!(feed.approvals()[0]["id"], "ap-1");
    daemon.0.publish(
        "vault",
        "vault.approval.resolved",
        &json!({"id": "ap-1", "decision": "deny"}),
    );
    wait_until("resolved", || feed.approvals().is_empty());

    let after = feed.choose(Switch::Install, true).unwrap();
    assert!(after.install);
    assert_eq!(
        calls.lock().unwrap().last().unwrap().1,
        json!({"switch": "install", "on": true})
    );
    daemon.0.shutdown();
    let _ = daemon.1.join();
    wait_until("the loss", || !feed.following());
    assert!(
        !feed.switches().attached,
        "detached when the daemon is gone"
    );
}

impl SwitchFeed {
    fn control_of(&self, switch: Switch) -> crate::acting::Control {
        self.switches().control(switch)
    }
}
