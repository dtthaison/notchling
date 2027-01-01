#![cfg(unix)]

use crate::daemon::{run, DaemonError, DaemonOptions};
use crate::daemon_wiring_bots::repro_scratch;
use crate::layout::Layout;
use notchling_engine::logs::{KeyStore, MemoryKeyStore};
use notchling_local_api::lock::{lock_path_for, InstanceLock};
use notchling_local_api::{ops, Client, ClientKind, ConnectOptions};
use notchling_work::checks::bot_box::MarkNames;
use notchling_work::checks::pids::Pids;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn hold() -> (Arc<dyn Fn() + Send + Sync>, Sender<()>) {
    let (release, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(Some(wait));
    let hold: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let first = wait.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(wait) = first {
            let _ = wait.recv_timeout(Duration::from_secs(30));
        }
    });
    (hold, release)
}

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Running {
    _turn: MutexGuard<'static, ()>,
    layout: Layout,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Result<(), DaemonError>>>,
    release: Option<Sender<()>>,
    root: PathBuf,
}

impl Running {
    fn start(tag: &str, options: DaemonOptions, held: bool) -> Running {
        Running::start_prepared(tag, options, held, &|_| {})
    }

    fn start_prepared(
        tag: &str,
        mut options: DaemonOptions,
        held: bool,
        prepare: &dyn Fn(&Layout),
    ) -> Running {
        let turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let root = notchling_platform::files::short_temp()
            .join(format!("nl-dt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        copy_tree(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/fixtures/notch"),
            &root,
        );
        let socket = root.join("s/notchlingd.sock");
        let layout = Layout::resolve(Some(&socket), Some(root.as_os_str()), || None).unwrap();
        prepare(&layout);
        let release = held.then(|| {
            let (before_scan, release) = hold();
            options.before_scan = Some(before_scan);
            release
        });
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (layout, stop) = (layout.clone(), stop.clone());
            std::thread::spawn(move || run(layout, options, &|| stop.load(Ordering::SeqCst)))
        };
        Running {
            _turn: turn,
            layout,
            stop,
            thread: Some(thread),
            release,
            root,
        }
    }

    fn release(&mut self) {
        self.release.take();
    }

    fn stop(&mut self) {
        self.release.take();
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    fn socket(&self) -> &Path {
        &self.layout.socket
    }

    fn answers_within(&self, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        while Instant::now() < deadline {
            if std::os::unix::net::UnixStream::connect(self.socket()).is_ok() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    fn client(&self) -> Client {
        let options = ConnectOptions {
            timeout: Duration::from_secs(20),
            check_server: false,
        };
        Client::connect_with(self.socket(), ClientKind::Cli, "0.1.0", &options).unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.release.take();
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_start_that_replaced_a_leftover_daemon_is_in_the_audit() {
    let options = DaemonOptions {
        replaced: Some(4242),
        ..DaemonOptions::default()
    };
    let mut daemon = Running::start("replaced", options, false);
    assert!(daemon.answers_within(Duration::from_secs(20)));
    daemon.client().status().unwrap();
    let audit = daemon.layout.audit_dir();
    daemon.stop();
    let lines: String = std::fs::read_dir(audit)
        .unwrap()
        .filter_map(|entry| std::fs::read_to_string(entry.unwrap().path()).ok())
        .collect();
    assert!(
        lines
            .lines()
            .any(|l| l.contains("daemon.replaced") && l.contains("4242")),
        "{lines}"
    );
}

#[test]
fn only_a_real_process_id_counts_as_replaced() {
    let said = |s: &str| crate::daemon::replaced_pid(Some(s.into()));
    assert_eq!(said("4242"), Some(4242));
    assert_eq!(said("1"), None);
    assert_eq!(said("x"), None);
    assert_eq!(crate::daemon::replaced_pid(None), None);
}

fn ids(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_socket_answers_while_the_first_read_is_still_held() {
    let daemon = Running::start("bind", DaemonOptions::default(), true);
    assert!(
        daemon.answers_within(Duration::from_secs(10)),
        "no socket while the first read was held: the daemon reads the list before it binds"
    );
    assert!(daemon.client().status().is_ok());
}

#[test]
fn sessions_list_waits_for_the_first_read_and_returns_it() {
    let mut daemon = Running::start("wait", DaemonOptions::default(), true);
    assert!(daemon.answers_within(Duration::from_secs(10)));
    let mut client = daemon.client();
    client.subscribe(&["sessions"]).unwrap();
    let (answer, answered) = mpsc::channel();
    let asking = std::thread::spawn(move || {
        let _ = answer.send(client.call(ops::SESSIONS_LIST, json!({})));
    });
    assert!(
        answered.recv_timeout(Duration::from_millis(400)).is_err(),
        "answered before the first read was done"
    );
    daemon.release();
    let list = answered
        .recv_timeout(Duration::from_secs(20))
        .expect("an answer once the first read is done")
        .unwrap();
    assert!(ids(&list).contains(&"sess-notch".to_string()), "{list}");
    assert!(list.as_array().unwrap().len() >= 5, "{list}");
    asking.join().unwrap();
}

#[test]
fn a_list_that_runs_out_of_patience_gets_what_there_is_and_the_read_follows_as_an_event() {
    let options = DaemonOptions {
        first_list_wait: Duration::from_millis(150),
        ..DaemonOptions::default()
    };
    let mut daemon = Running::start("late", options, true);
    assert!(daemon.answers_within(Duration::from_secs(10)));
    let mut client = daemon.client();
    client.subscribe(&["sessions"]).unwrap();
    let started = Instant::now();
    let early = client.call(ops::SESSIONS_LIST, json!({})).unwrap();
    assert!(started.elapsed() >= Duration::from_millis(150));
    assert_eq!(early, json!([]), "what there is while the read is held");

    daemon.release();
    let event = client
        .next_event(Duration::from_secs(20))
        .unwrap()
        .expect("the first read, as sessions.changed");
    assert_eq!(event.event, "sessions.changed");
    assert!(ids(&event.data).contains(&"sess-notch".to_string()));
    assert_eq!(
        client.call(ops::SESSIONS_LIST, json!({})).unwrap(),
        event.data
    );
}

#[test]
fn a_stopping_daemon_ends_the_vault_commands_that_still_run() {
    use notchling_engine::vault::exec::Groups;
    use std::os::unix::process::CommandExt;
    static LISTED: Groups = Groups::new();
    let mut command = std::process::Command::new("/bin/sh")
        .args(["-c", "sleep 30"])
        .process_group(0)
        .spawn()
        .unwrap();
    let _kept = LISTED.keep(command.id());
    let options = DaemonOptions {
        running: Some(&LISTED),
        ..DaemonOptions::default()
    };
    let mut daemon = Running::start("quit", options, false);
    assert!(daemon.answers_within(Duration::from_secs(10)));
    assert!(command.try_wait().unwrap().is_none());
    daemon.stop();
    let end = Instant::now() + Duration::from_secs(5);
    while command.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end, "the command outlived the daemon");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_second_daemon_is_refused_before_it_reads_the_list() {
    let first = Running::start("lock", DaemonOptions::default(), false);
    assert!(first.answers_within(Duration::from_secs(10)));

    let read = Arc::new(AtomicBool::new(false));
    let options = DaemonOptions {
        before_scan: Some({
            let read = read.clone();
            Arc::new(move || read.store(true, Ordering::SeqCst))
        }),
        ..DaemonOptions::default()
    };
    let result = run(first.layout.clone(), options, &|| true);
    assert!(
        matches!(result, Err(DaemonError::AlreadyRunning(_))),
        "{result:?}"
    );
    assert!(
        !read.load(Ordering::SeqCst),
        "the second daemon read the list before the lock refused it"
    );
    assert!(first.client().status().is_ok());
}

struct Left(PathBuf);

impl Left {
    fn by_an_earlier_daemon(layout: &Layout) -> Left {
        let scratch = repro_scratch(&layout.data_dir);
        let names = MarkNames::random();
        names.make_in(&scratch).unwrap();
        let marks = serde_json::to_vec(&[names]).unwrap();
        std::fs::write(scratch.join("marks.json"), marks).unwrap();
        Left(scratch)
    }
}

impl Drop for Left {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "macos")]
fn holds(layout: &Layout) -> bool {
    let lock = lock_path_for(&layout.socket);
    matches!(InstanceLock::try_acquire(&lock), Ok(None))
}

#[test]
fn a_second_daemon_never_looks_for_the_reproductions_of_the_first() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::resolve(None, Some(root.path().as_os_str()), || None).unwrap();
    std::fs::create_dir_all(layout.state_dir()).unwrap();
    assert_eq!(layout.data_lock(), None);
    let first = InstanceLock::try_acquire(&lock_path_for(&layout.socket)).unwrap();
    assert!(first.is_some());
    let left = Left::by_an_earlier_daemon(&layout);
    let marks = std::fs::read(left.0.join("marks.json")).unwrap();
    let looked = Arc::new(AtomicBool::new(false));
    let options = DaemonOptions {
        pids: Pids::of({
            let looked = looked.clone();
            move || {
                looked.store(true, Ordering::SeqCst);
                Vec::new()
            }
        }),
        ..DaemonOptions::default()
    };
    let result = run(layout, options, &|| true);
    assert!(
        matches!(result, Err(DaemonError::AlreadyRunning(_))),
        "{result:?}"
    );
    assert!(!looked.load(Ordering::SeqCst));
    assert_eq!(std::fs::read(left.0.join("marks.json")).unwrap(), marks);
}

#[cfg(target_os = "macos")]
#[test]
fn a_daemon_ends_the_reproductions_left_behind_once_it_holds_the_data_folder() {
    let (looked, looks) = mpsc::channel();
    let own = Arc::new(Mutex::new(None::<Layout>));
    let options = DaemonOptions {
        pids: Pids::of({
            let own = own.clone();
            move || {
                let _ = looked.send(own.lock().unwrap().as_ref().is_some_and(holds));
                Vec::new()
            }
        }),
        ..DaemonOptions::default()
    };
    let left = Mutex::new(None);
    let _daemon = Running::start_prepared("repro-left", options, false, &|layout| {
        *left.lock().unwrap() = Some(Left::by_an_earlier_daemon(layout));
        *own.lock().unwrap() = Some(layout.clone());
    });
    assert_eq!(looks.recv_timeout(Duration::from_secs(20)), Ok(true));
}

struct Release(Arc<MemoryKeyStore>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[test]
fn the_socket_answers_while_the_keychain_is_blocked() {
    let keys = Arc::new(MemoryKeyStore::new());
    keys.set_key(Some([9; 32]));
    keys.hold();
    let blocked: Arc<dyn KeyStore> = keys.clone();
    let options = DaemonOptions {
        keys: Some(blocked),
        ..DaemonOptions::default()
    };
    let daemon = Running::start("keychain", options, false);
    let _release = Release(keys.clone());
    assert!(
        daemon.answers_within(Duration::from_secs(30)),
        "no socket while the Keychain was blocked: the daemon reads the audit key before it binds"
    );
    let began = Instant::now();
    let mut client = daemon.client();
    assert!(client.status().is_ok());
    let verified = client.call(ops::LOG_VERIFY, json!({})).unwrap();
    assert!(verified["sealing"].is_string(), "{verified}");
    assert!(began.elapsed() < Duration::from_secs(2));
}

#[test]
fn the_first_start_makes_the_personal_organization_and_a_second_start_changes_nothing() {
    use notchling_engine::organizations::{Organizations, State, PERSONAL_ID};
    let daemon = Running::start("orgs", DaemonOptions::default(), false);
    assert!(daemon.answers_within(Duration::from_secs(10)));
    let orgs = Organizations::new(&daemon.layout.data_dir);
    let State::Loaded(doc) = orgs.state() else {
        panic!("no organizations document after the first start");
    };
    assert_eq!(doc.organizations.len(), 1);
    assert_eq!(doc.organizations[0].id, PERSONAL_ID);
    let text = notchling_engine::store::doc(&daemon.layout.data_dir, "organizations").unwrap();
    assert!(crate::daemon::migrate_organizations(&daemon.layout).is_ok());
    assert_eq!(
        notchling_engine::store::doc(&daemon.layout.data_dir, "organizations").unwrap(),
        text
    );
}

#[test]
fn a_start_goes_on_when_the_organizations_document_cannot_be_read() {
    let daemon =
        Running::start_prepared("orgs-broken", DaemonOptions::default(), false, &|layout| {
            notchling_engine::store::put_doc(&layout.data_dir, "organizations", "{").unwrap();
        });
    assert!(daemon.answers_within(Duration::from_secs(10)));
    assert!(daemon.client().status().is_ok());
    assert_eq!(
        notchling_engine::store::doc(&daemon.layout.data_dir, "organizations")
            .unwrap()
            .as_deref(),
        Some("{")
    );
}

#[test]
fn a_stopped_daemon_holds_no_file_under_its_data_folder() {
    let mut daemon = Running::start("fds", DaemonOptions::default(), false);
    assert!(daemon.answers_within(Duration::from_secs(10)));
    assert!(daemon.client().status().is_ok());
    daemon.stop();
    let mut left = crate::fd_testkit::open_under(&daemon.root);
    let begun = Instant::now();
    while !left.is_empty() && begun.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(50));
        left = crate::fd_testkit::open_under(&daemon.root);
    }
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_daemon_started_through_the_library_records_a_stalled_jobs_mistake() {
    use notchling_engine::delegate::{miss_hook, options::Tool, outcome::Outcome, watchdog};
    use notchling_work::checks::ledger::{Ledger, Source};
    let daemon = Running::start("miss", DaemonOptions::default(), false);
    assert!(daemon.answers_within(Duration::from_secs(10)));
    let folder = daemon.root.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let folder = folder.to_string_lossy().into_owned();
    let mut outcome = Outcome::new(Tool::Codex);
    outcome.model = Some("gpt-6".into());
    outcome.account = Some("first".into());
    watchdog::mark(&mut outcome, Duration::from_secs(600));
    let data = &daemon.layout.data_dir;
    assert!(miss_hook::note(data, &outcome, &folder, "job-1", 1_000));
    let rows = Ledger::new(data).rows(None);
    let row = rows
        .iter()
        .find(|r| r.fingerprint == "delegate:stalled:codex")
        .unwrap_or_else(|| panic!("{rows:?}"));
    assert_eq!(row.hits[0].source, Source::Delegate);
    assert_eq!(row.hits[0].example.file.as_deref(), Some(folder.as_str()));
}

#[test]
fn the_other_tools_list_comes_as_an_event_and_a_later_client_lists_it() {
    const DAY: &str = "sessions/2026/11/08";
    const ID: &str = "019aaaaa-0000-7000-8000-00000000000e";
    let daemon = Running::start_prepared("others", DaemonOptions::default(), false, &|layout| {
        std::fs::create_dir_all(layout.codex_dir().join(DAY)).unwrap();
    });
    assert!(daemon.answers_within(Duration::from_secs(10)));
    let mut client = daemon.client();
    client.subscribe(&["sessions.others"]).unwrap();
    let meta = json!({"type": "session_meta", "payload": {"id": ID, "cwd": "/work/app"}});
    let rollout = daemon
        .layout
        .codex_dir()
        .join(DAY)
        .join(format!("rollout-2026-11-08T08-00-00-{ID}.jsonl"));
    std::fs::write(rollout, format!("{meta}\n")).unwrap();

    let codex = |rows: &Value| -> Vec<String> {
        rows.as_array()
            .unwrap()
            .iter()
            .filter(|row| row["tool"] == "codex")
            .map(|row| row["id"].as_str().unwrap().to_string())
            .collect()
    };
    let wanted = vec![format!("codex:{ID}")];
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "no sessions.others with the new session");
        let Some(event) = client.next_event(left).unwrap() else {
            continue;
        };
        if event.event == "sessions.others" && codex(&event.data["rows"]) == wanted {
            break;
        }
    }
    let mut late = daemon.client();
    late.subscribe(&["sessions"]).unwrap();
    let all = late
        .call(ops::SESSIONS_LIST, json!({"tools": "all"}))
        .unwrap();
    assert_eq!(codex(&all), wanted);
}
