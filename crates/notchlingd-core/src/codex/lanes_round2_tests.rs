use super::*;
use crate::outbox_runners::Delivery;
use notchling_engine::accounts::codex::store::lane::session_account;
use notchling_engine::providers::{HttpClient, HttpRequest, HttpResponse};
use std::sync::mpsc::channel;

struct BlockingHttp {
    entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl HttpClient for BlockingHttp {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        if let Some(tx) = self.entered.lock().unwrap().take() {
            let _ = tx.send(());
        }
        if let Some(rx) = self.release.lock().unwrap().take() {
            let _ = rx.recv_timeout(Duration::from_secs(10));
        }
        Err("blocked".into())
    }
}

#[test]
fn removed_account_refuses_then_resignin_works_and_delete_forgets_record() {
    let r = Rig::new("remove-resignin-delete");
    set_session_account(&r.data_dir, SESSION_A, THIRD_ID).unwrap();
    let third_bytes = read_saved(&r.keychain, THIRD_ID).unwrap();
    let third_dir = lane_home(&r.state_dir, &r.slug(THIRD_ID)).unwrap();

    r.store.remove(THIRD_ID).unwrap();
    assert_eq!(
        session_account(&r.data_dir, SESSION_A).unwrap().as_deref(),
        Some(THIRD_ID)
    );
    let err = r.send(SESSION_A, "after remove").unwrap_err();
    assert_eq!(err.message, chat::codex_account_removed());
    assert!(r.spawner.specs().is_empty());

    save_login(&r.keychain, THIRD_ID, &third_bytes);
    let book = notchling_engine::docfile::DocFile::new(
        &r.data_dir,
        notchling_engine::accounts::book::CODEX_DOC,
        r.state_dir.join("codex.json"),
    );
    let mut accounts = notchling_engine::accounts::book::read_accounts(&book);
    accounts.push(notchling_engine::accounts::book::Saved {
        id: THIRD_ID.into(),
        email: "c@example.invalid".into(),
        plan: Some("plus".into()),
        organization: None,
    });
    notchling_engine::accounts::book::write_accounts(&book, &accounts);

    let store = Arc::new(CodexStore::new(
        CodexDeps {
            keychain: r.keychain.clone(),
            http: Arc::new(FakeHttp::default()),
            procs: r.procs.clone(),
            apps: Arc::new(FakeApps::new()),
            clock: Arc::new(|| NOW),
        },
        CodexPaths {
            home: r.ops.codex_home().to_path_buf(),
            state_dir: r.state_dir.clone(),
            data_dir: r.data_dir.clone(),
        },
    ));
    let home = r.ops.codex_home().parent().unwrap().to_path_buf();
    let bin = home.join("bin").join("codex");
    let spawner = Arc::new(FakeSpawner::new());
    let room = NotifyingRoom::new();
    let ops = CodexOps::new(
        Arc::new(Acting::in_memory(true)),
        CodexSetup {
            codex_home: r.ops.codex_home().to_path_buf(),
            home,
            data_dir: r.data_dir.clone(),
            fixture: false,
        },
        spawner.clone(),
        Arc::new(FakeLauncher::new()),
        room.clone(),
    )
    .with_resolver(Box::new(move || Some((bin.clone(), "usr-bin".into()))));
    ops.attach_lanes(Arc::new(StoreLanes::with_clock(
        store,
        r.data_dir.clone(),
        r.limits.clone(),
        Arc::new(|| NOW),
    )));

    spawner.push(FakeRun::ok(&[DONE]));
    ops.call(
        ops::CODEX_SEND,
        &json!({"id": format!("codex:{SESSION_A}"), "text": "back"}),
    )
    .unwrap();
    room.wait_turns(2);
    let until = Instant::now() + Duration::from_secs(10);
    while ops.runs().active() > 0 && Instant::now() < until {
        std::thread::yield_now();
    }
    assert_eq!(
        codex_home_of(&spawner.specs()[0]),
        Some(third_dir.to_string_lossy().as_ref())
    );

    let removed = ops
        .remove_session(&json!({"id": format!("codex:{SESSION_A}")}))
        .unwrap();
    assert_eq!(removed["removed"], true);
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);
}

#[test]
fn op_lock_timeout_returns_delivery_busy_instead_of_account_busy() {
    let r = Rig::new("op-timeout-busy");
    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    let http = Arc::new(BlockingHttp {
        entered: Mutex::new(Some(entered_tx)),
        release: Mutex::new(Some(release_rx)),
    });
    let store = Arc::new(CodexStore::new(
        CodexDeps {
            keychain: r.keychain.clone(),
            http,
            procs: r.procs.clone(),
            apps: Arc::new(FakeApps::new()),
            clock: Arc::new(|| NOW),
        },
        CodexPaths {
            home: r.ops.codex_home().to_path_buf(),
            state_dir: r.state_dir.clone(),
            data_dir: r.data_dir.clone(),
        },
    ));
    let home = r.ops.codex_home().parent().unwrap().to_path_buf();
    let bin = home.join("bin").join("codex");
    let ops = CodexOps::new(
        Arc::new(Acting::in_memory(true)),
        CodexSetup {
            codex_home: r.ops.codex_home().to_path_buf(),
            home,
            data_dir: r.data_dir.clone(),
            fixture: false,
        },
        Arc::new(FakeSpawner::new()),
        Arc::new(FakeLauncher::new()),
        NotifyingRoom::new(),
    )
    .with_resolver(Box::new(move || Some((bin.clone(), "usr-bin".into()))));
    ops.attach_lanes(Arc::new(StoreLanes::with_clock(
        store.clone(),
        r.data_dir.clone(),
        r.limits.clone(),
        Arc::new(|| NOW),
    )));

    let handle = std::thread::spawn(move || store.sync(true));
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let got = ops.start_turn(SESSION_A, "while syncing", None);
    let _ = release_tx.send(());
    handle.join().unwrap();
    assert_eq!(got, Err(Delivery::Busy));
}

#[test]
fn unreadable_lane_record_db_returns_delivery_busy_even_without_record() {
    let r = Rig::new("unreadable-db");
    fs::create_dir_all(&r.data_dir).unwrap();
    fs::write(r.data_dir.join("notchling.db"), b"not a sqlite database").unwrap();
    let got = r.ops.start_turn(SESSION_C, "hi", None);
    assert_eq!(got, Err(Delivery::Busy));
}

#[test]
fn damaged_lane_record_still_returns_unavailable() {
    let r = Rig::new("damaged-record-unavailable");
    notchling_engine::store::put_doc(
        &r.data_dir,
        notchling_engine::accounts::codex::store::lane::RECORD_DOC,
        "{broken",
    )
    .unwrap();
    let got = r.ops.start_turn(SESSION_C, "hi", None);
    assert_eq!(
        got,
        Err(Delivery::Failed(chat::codex_account_unavailable().into()))
    );
}

#[test]
fn delete_session_removes_pending_lane_copy() {
    let r = Rig::new("delete-lane-copy");
    let spare_lane = lane_home(&r.state_dir, &r.slug(SPARE_ID)).unwrap();
    let rel = format!("2026/11/08/rollout-2026-11-08T09-00-00-{SESSION_A}.jsonl");
    let lane_file = spare_lane.join("sessions").join(&rel);
    fs::create_dir_all(lane_file.parent().unwrap()).unwrap();
    fs::write(&lane_file, b"pending\n").unwrap();

    let removed = r
        .ops
        .remove_session(&json!({"id": format!("codex:{SESSION_A}")}))
        .unwrap();
    assert_eq!(removed["removed"], true);
    assert!(!lane_file.exists());
}

#[test]
fn left_turn_checks_lane_rollout_after_crash() {
    use crate::left_turns::Left;
    let r = Rig::new("left-turn-lane");
    let spare_lane = lane_home(&r.state_dir, &r.slug(SPARE_ID)).unwrap();
    let rel = format!("2026/11/08/rollout-2026-11-08T09-00-00-{SESSION_A}.jsonl");
    let shared_file = r.ops.codex_home().join("sessions").join(&rel);
    let lane_file = spare_lane.join("sessions").join(&rel);
    fs::create_dir_all(lane_file.parent().unwrap()).unwrap();
    let started = json!({"type": "event_msg", "payload": {"type": "task_started"}});
    let complete = json!({"type": "event_msg", "payload": {"type": "task_complete"}});
    fs::write(&shared_file, format!("{started}\n")).unwrap();
    let since_ms = fs::metadata(&shared_file)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    fs::write(&lane_file, format!("{started}\n{complete}\n")).unwrap();

    assert_eq!(
        r.ops
            .left_turn(&format!("codex:{SESSION_A}"), since_ms, false),
        Some(Left::Finished)
    );
}
