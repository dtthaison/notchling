use super::*;
use notchling_engine::control::{Command, LaunchError, LaunchOutput, Launcher};
use notchling_engine::organizations::{Kind, DOC};
use notchling_engine::store::put_doc;

struct ScriptedUsageHttp {
    status: u16,
    body: String,
    calls: AtomicUsize,
}

impl HttpClient for ScriptedUsageHttp {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(HttpResponse {
            status: self.status,
            body: self.body.clone().into_bytes(),
        })
    }
}

struct BlockingLauncher {
    entered_tx: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: (Mutex<bool>, Condvar),
    calls: AtomicUsize,
}

impl BlockingLauncher {
    fn new() -> (Arc<Self>, std::sync::mpsc::Receiver<()>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let launcher = Arc::new(Self {
            entered_tx: Mutex::new(Some(tx)),
            release: (Mutex::new(false), Condvar::new()),
            calls: AtomicUsize::new(0),
        });
        (launcher, rx)
    }

    fn release(&self) {
        let (lock, cv) = &self.release;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Launcher for BlockingLauncher {
    fn run(&self, _command: &Command, _timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(tx) = self.entered_tx.lock().unwrap().take() {
            let _ = tx.send(());
        }
        let (lock, cv) = &self.release;
        let until = Instant::now() + Duration::from_secs(10);
        let mut ready = lock.lock().unwrap();
        while !*ready {
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                panic!("blocking launcher timed out");
            };
            let (next, _) = cv.wait_timeout(ready, left).unwrap();
            ready = next;
        }
        Ok(LaunchOutput::ok(""))
    }

    fn run_pty(&self, _script: &notchling_engine::control::PtyScript) -> Result<bool, LaunchError> {
        Ok(false)
    }
}

#[test]
fn opaque_ids_everywhere_and_session_move_accepts_opaque_id() {
    let r = Rig::new("round2-opaque", true);
    let spare_slug = r.slug(SPARE_ID);

    let reply = r.move_codex(SESSION_A, SPARE_ID).unwrap();
    assert_eq!(reply["account"]["id"], spare_slug);
    assert!(!reply.to_string().contains(SPARE_ID), "{reply}");

    let entry = r
        .store_lanes
        .session_account_entry(&format!("codex:{SESSION_A}"))
        .unwrap();
    assert_eq!(entry.0, spare_slug);
    assert!(entry.1.contains('*'));
    assert!(!entry.0.contains(SPARE_ID));

    let session_events = r.room.inner.named(topics::SESSION_CHANGED);
    assert_eq!(session_events[0]["row"]["account"]["id"], spare_slug);
    assert!(!session_events[0].to_string().contains(SPARE_ID));

    let rows = r.every.values((NOW * 1000.0) as i64);
    let row_a = rows
        .iter()
        .find(|v| v["id"] == format!("codex:{SESSION_A}"))
        .unwrap();
    assert_eq!(row_a["account"]["id"], spare_slug);
    assert!(!row_a.to_string().contains(SPARE_ID));

    let control_events = r.sink.events();
    let control_text = format!("{control_events:?}");
    assert!(control_text.contains(&spare_slug), "{control_text}");
    assert!(!control_text.contains(SPARE_ID), "{control_text}");

    let reply_b = r.move_codex(SESSION_B, &spare_slug).unwrap();
    assert_eq!(reply_b["account"]["id"], spare_slug);
    assert!(!reply_b.to_string().contains(SPARE_ID), "{reply_b}");
    assert_eq!(
        session_account(&r.data_dir, SESSION_B).unwrap().as_deref(),
        Some(SPARE_ID)
    );
    let audit_after = format!("{:?}", r.sink.events());
    assert!(!audit_after.contains(SPARE_ID), "{audit_after}");
}

#[test]
fn removed_account_moves_to_active_and_to_saved_account_using_folder_org() {
    let r = Rig::new("round2-removed", true);
    let orgs = Organizations::new(&r.data_dir).with_home(&r.home);
    orgs.set_folders(&r.acme, &[r.work.display().to_string()])
        .unwrap();

    r.move_codex(SESSION_A, SPARE_ID).unwrap();
    r.store.remove(SPARE_ID).unwrap();

    let back = r.move_codex(SESSION_A, "active").unwrap();
    assert_eq!(back["followingActive"], true);
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);

    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    let moved = r.move_codex(SESSION_A, ACTIVE_ID).unwrap();
    assert_eq!(moved["account"]["id"], r.slug(ACTIVE_ID));
    assert_eq!(
        session_account(&r.data_dir, SESSION_A).unwrap().as_deref(),
        Some(ACTIVE_ID)
    );

    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    let err = r.move_codex(SESSION_A, OTHER_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_other_organization());

    orgs.set_folders(&r.acme, &[]).unwrap();
    orgs.set_folders(&r.globex, &[r.work.display().to_string()])
        .unwrap();
    let err = r.move_codex(SESSION_A, "active").unwrap_err();
    assert_eq!(err.message, chat::codex_move_other_organization());

    put_doc(&r.data_dir, DOC, "not json").unwrap();
    assert!(Organizations::new(&r.data_dir)
        .with_home(&r.home)
        .view()
        .is_closed());
    let err = r.move_codex(SESSION_A, ACTIVE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_unknown_organization());
    let cleared = r.move_codex(SESSION_A, "active").unwrap();
    assert_eq!(cleared["followingActive"], true);
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);
}

#[test]
fn a_removed_account_in_a_folder_of_no_organization_has_a_way_back() {
    let r = Rig::new("round2-removed-unassigned", true);
    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    r.store.remove(SPARE_ID).unwrap();
    let back = r.move_codex(SESSION_A, "active").unwrap();
    assert_eq!(back["followingActive"], true);
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);
}

#[test]
fn lists_and_accounts_changed_never_read_keychain_or_spawn_procs() {
    let usage_body = json!({
        "plan_type": "plus",
        "rate_limit": {
            "primary_window": {"used_percent": 12, "limit_window_seconds": 18000, "reset_at": 1_800_000_000}
        }
    });
    let http = Arc::new(ScriptedUsageHttp {
        status: 200,
        body: usage_body.to_string(),
        calls: AtomicUsize::new(0),
    });
    let r = Rig::new_with("round2-no-keychain", true, None, Some(http.clone()));
    chunked::delete(&Plain(r.keychain.as_ref()), SERVICE, OTHER_ID).unwrap();
    r.store.sync(true);

    r.keychain.reset();
    let procs_before = r.procs.calls().len();
    http.calls.store(0, Ordering::SeqCst);

    let reply = r
        .accounts
        .call(&app(), ops::LANES_LIST, &json!({}))
        .unwrap();
    let list = reply["codexAccounts"].as_array().unwrap();
    let active = list.iter().find(|a| a["id"] == ACTIVE_ID).unwrap();
    let spare = list.iter().find(|a| a["id"] == SPARE_ID).unwrap();
    let other = list.iter().find(|a| a["id"] == OTHER_ID).unwrap();
    assert_eq!(active["signedIn"], true);
    assert_eq!(spare["signedIn"], true);
    assert_eq!(other["signedIn"], false);

    r.accounts.publish_changed();
    let state = r.store.state();
    let summary = r
        .store_lanes
        .agent_accounts_json(&r.acme, &r.home, &r.ids, &state);
    assert_eq!(summary.len(), 2);

    assert_eq!(
        r.keychain.calls(),
        0,
        "lists and accounts.changed must not read the Keychain"
    );
    assert_eq!(
        r.procs.calls().len(),
        procs_before,
        "lists and accounts.changed must not start a program"
    );
    assert_eq!(http.calls.load(Ordering::SeqCst), 0);

    let _ = Kind::Codex;
}

#[test]
fn delete_and_move_exclude_each_other() {
    let (launcher, entered) = BlockingLauncher::new();
    let r = Rig::new_with("round2-delete-move", true, Some(launcher.clone()), None);
    r.move_codex(SESSION_A, SPARE_ID).unwrap();

    let codex = r.codex.clone();
    let deleter = std::thread::spawn(move || {
        codex.remove_session(&json!({"id": format!("codex:{SESSION_A}")}))
    });
    entered
        .recv_timeout(Duration::from_secs(10))
        .expect("delete entered launcher");

    assert_eq!(r.codex.move_busy(SESSION_A), Some("turn_running"));
    let err = r.move_codex(SESSION_A, ACTIVE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_running());

    launcher.release();
    let deleted = deleter.join().unwrap().unwrap();
    assert_eq!(deleted["removed"], true);
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);

    r.move_codex(SESSION_B, SPARE_ID).unwrap();
    let calls_before = launcher.calls();
    let guard = r.codex.runs().try_begin_move(SESSION_B).unwrap();
    let err = r
        .codex
        .remove_session(&json!({"id": format!("codex:{SESSION_B}")}))
        .unwrap_err();
    assert_eq!(err.message, chat::codex_delete_running());
    assert_eq!(launcher.calls(), calls_before);
    assert_eq!(
        session_account(&r.data_dir, SESSION_B).unwrap().as_deref(),
        Some(SPARE_ID)
    );
    drop(guard);
}

#[test]
fn move_holds_shared_writer_lock_during_bring_home_and_releases_on_every_path() {
    let r = Rig::new("round2-writer-lock", true);
    let locks = r.codex_home.join("thread-writer-locks");
    fs::create_dir_all(&locks).unwrap();

    let seen = Arc::new(Mutex::new(Vec::new()));
    let probe_seen = seen.clone();
    let home = r.codex_home.clone();
    r.codex.set_on_bring_home(Arc::new(move || {
        probe_seen
            .lock()
            .unwrap()
            .push(writer::locked(&home, SESSION_A));
    }));

    r.move_codex(SESSION_A, SPARE_ID).unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![true],
        "shared writer lock must be held during bring_home"
    );
    assert!(
        !writer::locked(&r.codex_home, SESSION_A),
        "shared writer lock must be released after ok move"
    );

    let lane_dir = lane_home(&r.state_dir, &r.slug(SPARE_ID)).unwrap();
    write_rollout(&lane_dir, &r.work, SESSION_A);
    let lane_file = lane_dir.join(format!(
        "sessions/2026/11/08/rollout-2026-11-08T09-00-00-{SESSION_A}.jsonl"
    ));
    let mut text = fs::read_to_string(&lane_file).unwrap();
    text.push_str("{\"type\":\"conflict-lane\"}\n");
    fs::write(&lane_file, text).unwrap();
    let shared_file = r.codex_home.join(format!(
        "sessions/2026/11/08/rollout-2026-11-08T09-00-00-{SESSION_A}.jsonl"
    ));
    let mut stext = fs::read_to_string(&shared_file).unwrap();
    stext.push_str("{\"type\":\"conflict-shared\"}\n");
    fs::write(&shared_file, stext).unwrap();

    let err = r.move_codex(SESSION_A, ACTIVE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_history_conflict());
    assert_eq!(*seen.lock().unwrap(), vec![true, true]);
    assert!(
        !writer::locked(&r.codex_home, SESSION_A),
        "shared writer lock must be released after failed move"
    );
}
