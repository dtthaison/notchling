use super::*;
use crate::accounts_ops::{AccountsOps, GatedHttp, GatedSecurity};
use crate::acting_ops::{ActingOps, NoTerminal, Room};
use crate::acting_ops_tests::FakeRoom;
use crate::limits_ops::LimitsOps;
use crate::limits_ops_tests::{rig as limits_rig, TempDir};
use crate::limits_sources::ProviderLimits;
use notchling_engine::accounts::book::{self, Saved};
use notchling_engine::accounts::chunked::{self, Plain};
use notchling_engine::accounts::claude::{ClaudeAccounts, ClaudeEnv};
use notchling_engine::accounts::codex::store::lane::{
    read_record, session_account, set_session_account, MAX_SESSIONS,
};
use notchling_engine::accounts::codex::store::{CodexDeps, CodexPaths, CodexStore, SERVICE};
use notchling_engine::accounts::fake::{PanicHttp as ClaudePanicHttp, PanicKeychain};
use notchling_engine::accounts::generic_password::{FakeKeychain, Keychain};
use notchling_engine::accounts::ids::AccountIds;
use notchling_engine::accounts::keychain::Keys;
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::bridge::net::crypto::base64;
use notchling_engine::control::FakeLauncher;
use notchling_engine::docfile::DocFile;
use notchling_engine::lanes::LaneStore;
use notchling_engine::organizations::{Kind, Organizations};
use notchling_engine::providers::{
    AccountProvider, HttpClient, HttpRequest, HttpResponse, ProviderId,
};
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const SESSION_1: &str = "019a5c3e-d100-7bbb-8ccc-000000000201";
const SESSION_2: &str = "019a5c3e-d100-7bbb-8ccc-000000000202";
const SESSION_OLD: &str = "019a5c3e-d100-7bbb-8ccc-000000000209";
const ACTIVE_ID: &str = "u-active:ws-1";
const SPARE_ID: &str = "u-spare:ws-2";
const OTHER_ID: &str = "u-other:ws-3";
const ACTIVE_EMAIL: &str = "alice.secret@acme.invalid";
const SPARE_EMAIL: &str = "bob.secret@acme.invalid";
const OTHER_EMAIL: &str = "carol.secret@globex.invalid";
const NOW: f64 = 1_794_000_000.0;
const FUTURE: i64 = 2_000_000_000;
const PS: &str = "/bin/ps -axo pid=,etime=,command=";
const DONE: &str = r#"{"type":"turn.completed","usage":{}}"#;
const TURN_STARTED: &str = r#"{"type":"turn.started"}"#;

fn started_line(session: &str) -> String {
    format!(r#"{{"type":"thread.started","thread_id":"{session}"}}"#)
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct DenyHttp {
    calls: AtomicUsize,
}

impl HttpClient for DenyHttp {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err("network forbidden in tests".into())
    }
}

struct WatchRoom {
    inner: FakeRoom,
    cv: Condvar,
    gate: Mutex<()>,
}

impl WatchRoom {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: FakeRoom::default(),
            cv: Condvar::new(),
            gate: Mutex::new(()),
        })
    }

    fn wait_turn_state(&self, state: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(10);
        let mut guard = self.gate.lock().unwrap();
        loop {
            if let Some(found) = self
                .inner
                .named(topics::CODEX_TURN)
                .into_iter()
                .find(|e| e["state"] == state)
            {
                return found;
            }
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                panic!(
                    "waited for codex.turn {state}, got {:?}",
                    self.inner.named(topics::CODEX_TURN)
                );
            };
            let (next, _) = self.cv.wait_timeout(guard, left).unwrap();
            guard = next;
        }
    }

    fn wait_turn_count(&self, count: usize) -> Vec<Value> {
        let until = Instant::now() + Duration::from_secs(10);
        let mut guard = self.gate.lock().unwrap();
        loop {
            let turns = self.inner.named(topics::CODEX_TURN);
            if turns.len() >= count {
                return turns;
            }
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                panic!("waited for {count} codex.turn events, got {turns:?}");
            };
            let (next, _) = self.cv.wait_timeout(guard, left).unwrap();
            guard = next;
        }
    }
}

impl Room for WatchRoom {
    fn publish(&self, topic: &str, event: &str, data: &Value) {
        let _guard = self.gate.lock().unwrap();
        self.inner.publish(topic, event, data);
        self.cv.notify_all();
    }

    fn publish_by_tier(&self, topic: &str, event: &str, app: &Value, agents: &Value) {
        let _guard = self.gate.lock().unwrap();
        self.inner.publish_by_tier(topic, event, app, agents);
        self.cv.notify_all();
    }

    fn can_answer(&self) -> bool {
        self.inner.can_answer()
    }

    fn can_follow(&self, topic: &str) -> bool {
        self.inner.can_follow(topic)
    }
}

fn b64url(bytes: &[u8]) -> String {
    base64(bytes)
        .trim_end_matches('=')
        .replace('+', "-")
        .replace('/', "_")
}

fn fake_jwt(claims: &Value) -> String {
    format!(
        "{}.{}.sig",
        b64url(br#"{"alg":"none"}"#),
        b64url(&serde_json::to_vec(claims).unwrap())
    )
}

fn fake_login(user: &str, workspace: &str, refresh: &str) -> Vec<u8> {
    let filler: String = "FAKE-pad-".chars().cycle().take(4000).collect();
    let id = fake_jwt(&json!({
        "sub": user,
        "fake_padding": filler,
        "https://api.openai.com/auth": {
            "chatgpt_account_id": workspace,
            "chatgpt_user_id": user,
            "chatgpt_plan_type": "plus"
        }
    }));
    let access = fake_jwt(&json!({"exp": FUTURE}));
    serde_json::to_vec_pretty(&json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": null,
        "last_refresh": "2026-11-05T07:02:51Z",
        "tokens": {
            "id_token": id,
            "access_token": access,
            "refresh_token": refresh,
            "account_id": workspace
        }
    }))
    .unwrap()
}

fn save_login(keychain: &dyn Keychain, id: &str, bytes: &[u8]) {
    chunked::write(&Plain(keychain), SERVICE, id, &base64(bytes)).unwrap();
}

fn write_rollout(codex_home: &Path, work: &Path, session: &str) {
    let day = codex_home.join("sessions/2026/11/08");
    fs::create_dir_all(&day).unwrap();
    let line = json!({
        "timestamp": "2026-11-08T09:00:00.000Z",
        "type": "session_meta",
        "payload": {
            "id": session,
            "cwd": work.display().to_string(),
        }
    });
    fs::write(
        day.join(format!("rollout-2026-11-08T09-00-00-{session}.jsonl")),
        format!("{line}\n"),
    )
    .unwrap();
}

fn codex_home_of(spec: &notchling_engine::tools::codex::plan::TurnSpec) -> Option<&str> {
    spec.env
        .iter()
        .find(|(k, _)| k == "CODEX_HOME")
        .and_then(|(_, v)| v.as_deref())
}

struct Rig {
    _dir: Dir,
    home: PathBuf,
    codex_home: PathBuf,
    work: PathBuf,
    other_work: PathBuf,
    state_dir: PathBuf,
    data_dir: PathBuf,
    keychain: Arc<FakeKeychain>,
    http: Arc<DenyHttp>,
    store: Arc<CodexStore>,
    limits: Arc<LimitsOps>,
    ids: AccountIds,
    spawner: Arc<FakeSpawner>,
    room: Arc<WatchRoom>,
    codex: Arc<CodexOps>,
    acme: String,
    globex: String,
    _limits_tmp: TempDir,
}

impl Rig {
    fn new(tag: &str, links_supported: bool, single_org_accounts: bool) -> Self {
        let root =
            std::env::temp_dir().join(format!("nl-codex-start-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let work = home.join("work");
        let other_work = home.join("globex-work");
        let codex_home = home.join("codex");
        let claude_dir = home.join("claude");
        let state_dir = root.join("state");
        let data_dir = home.join("data");
        for dir in [
            &work,
            &other_work,
            &codex_home.join("sessions"),
            &codex_home.join("prompts"),
            &codex_home.join("skills"),
            &claude_dir,
            &state_dir,
            &data_dir,
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        let home = fs::canonicalize(&home).unwrap();
        let work = home.join("work");
        let other_work = home.join("globex-work");
        let codex_home = home.join("codex");
        let claude_dir = home.join("claude");
        let data_dir = home.join("data");
        fs::write(codex_home.join("AGENTS.md"), b"shared").unwrap();
        fs::write(codex_home.join("config.toml"), b"").unwrap();
        fs::write(codex_home.join("models_cache.json"), b"{\"models\":[]}").unwrap();

        let active = fake_login("u-active", "ws-1", "rt-a1");
        let spare = fake_login("u-spare", "ws-2", "rt-b1");
        let other = fake_login("u-other", "ws-3", "rt-c1");
        fs::write(codex_home.join("auth.json"), &active).unwrap();

        let keychain = Arc::new(FakeKeychain::new());
        save_login(keychain.as_ref(), ACTIVE_ID, &active);
        save_login(keychain.as_ref(), SPARE_ID, &spare);
        if !single_org_accounts {
            save_login(keychain.as_ref(), OTHER_ID, &other);
        }

        let mut saved = vec![
            Saved {
                id: ACTIVE_ID.into(),
                email: ACTIVE_EMAIL.into(),
                plan: Some("plus".into()),
                organization: Some("acme".into()),
            },
            Saved {
                id: SPARE_ID.into(),
                email: SPARE_EMAIL.into(),
                plan: Some("pro".into()),
                organization: Some("acme".into()),
            },
        ];
        if !single_org_accounts {
            saved.push(Saved {
                id: OTHER_ID.into(),
                email: OTHER_EMAIL.into(),
                plan: Some("plus".into()),
                organization: Some("globex".into()),
            });
        }
        let book = DocFile::new(&data_dir, book::CODEX_DOC, state_dir.join("codex.json"));
        book::write_accounts(&book, &saved);

        let orgs = Organizations::new(&data_dir).with_home(&home);
        let acme = orgs.create("acme", None, None).unwrap();
        let globex = orgs.create("globex", None, None).unwrap();
        orgs.set_organization(Kind::Codex, ACTIVE_ID, &acme)
            .unwrap();
        orgs.set_organization(Kind::Codex, SPARE_ID, &acme).unwrap();
        if !single_org_accounts {
            orgs.set_organization(Kind::Codex, OTHER_ID, &globex)
                .unwrap();
        }
        for entry in &mut saved {
            entry.organization = Some(if entry.id == OTHER_ID {
                globex.clone()
            } else {
                acme.clone()
            });
        }
        book::write_accounts(&book, &saved);

        let http = Arc::new(DenyHttp {
            calls: AtomicUsize::new(0),
        });
        let procs = Arc::new(FakeProcs::new().answer(PS, ""));
        let store = Arc::new(CodexStore::new(
            CodexDeps {
                keychain: keychain.clone(),
                http: http.clone(),
                procs,
                apps: Arc::new(FakeApps::new()),
                clock: Arc::new(|| NOW),
            },
            CodexPaths {
                home: codex_home.clone(),
                state_dir: state_dir.clone(),
                data_dir: data_dir.clone(),
            },
        ));
        store.sync(false);
        http.calls.store(0, Ordering::SeqCst);

        let (limits_tmp, accounts_flag, _, limits_raw) = limits_rig();
        accounts_flag.set(true);
        let limits = Arc::new(limits_raw);
        limits.set_codex_store(store.clone());
        limits.set_codex(
            Arc::new(ProviderLimits::new(accounts_flag.clone(), store.clone())),
            Box::new(|| false),
        );

        let spawner = Arc::new(FakeSpawner::new());
        let room = WatchRoom::new();
        let switch = Arc::new(Acting::in_memory(true));
        let bin = home.join("bin").join("codex");
        let codex = Arc::new(
            CodexOps::new(
                switch.clone(),
                CodexSetup {
                    codex_home: codex_home.clone(),
                    home: home.clone(),
                    data_dir: data_dir.clone(),
                    fixture: false,
                },
                spawner.clone(),
                Arc::new(FakeLauncher::new()),
                room.clone(),
            )
            .with_resolver(Box::new(move || Some((bin.clone(), "usr-bin".into())))),
        );
        let store_lanes = Arc::new(
            StoreLanes::with_clock(store.clone(), data_dir.clone(), &limits, Arc::new(|| NOW))
                .with_links_supported(links_supported),
        );
        codex.attach_store_lanes(store_lanes.clone());

        let claude_env = ClaudeEnv {
            keys: Keys {
                runner: Arc::new(GatedSecurity {
                    flag: accounts_flag.clone(),
                    inner: Arc::new(PanicKeychain),
                }),
                user: "me".into(),
            },
            undo_keys: Keys {
                runner: Arc::new(PanicKeychain),
                user: "me".into(),
            },
            http: Arc::new(GatedHttp {
                flag: accounts_flag.clone(),
                inner: Arc::new(ClaudePanicHttp),
            }),
            now_ms: Arc::new(|| (NOW * 1000.0) as i64),
            config_file: home.join(".claude.json"),
            data_dir: data_dir.clone(),
            list_file: data_dir.join("daemon/accounts.json"),
            lanes: LaneStore::new(&home, &data_dir),
            events: Arc::new(notchling_events::MemorySink::new()),
            history: Arc::new(notchling_engine::cost::account_log::NoSwitches),
        };
        let accounts = Arc::new(AccountsOps::new(
            accounts_flag,
            Arc::new(ClaudeAccounts::new(claude_env)),
            room.clone(),
            Arc::new(|| Some([1u8; 64])),
        ));
        accounts.attach_codex(store_lanes.clone(), home.clone());
        let notify = accounts.clone();
        codex.attach_accounts_changed(Arc::new(move || notify.publish_changed()));
        let _ = ActingOps::new(
            switch,
            Arc::new(Mutex::new(json!([]))),
            notchling_engine::sessions::Roots {
                main_dir: claude_dir,
                lanes_file: data_dir.join("lanes.json"),
            },
            room.clone(),
            Box::new(NoTerminal),
        );

        let ids = AccountIds::in_dir(&data_dir.join("daemon"));
        Self {
            _dir: Dir(root),
            home,
            codex_home,
            work,
            other_work,
            state_dir,
            data_dir,
            keychain,
            http,
            store,
            limits,
            ids,
            spawner,
            room,
            codex,
            acme,
            globex,
            _limits_tmp: limits_tmp,
        }
    }

    fn slug(&self, id: &str) -> String {
        self.ids.id(ProviderId::CODEX, id).unwrap()
    }

    fn assign_folder(&self, folder: &Path, org: &str) {
        let orgs = Organizations::new(&self.data_dir).with_home(&self.home);
        orgs.set_folders(org, &[folder.to_string_lossy().into_owned()])
            .unwrap();
    }

    fn spare_home(&self) -> PathBuf {
        notchling_engine::accounts::codex::store::lane::home(&self.state_dir, &self.slug(SPARE_ID))
            .unwrap()
    }

    fn wait_spawns(&self, count: usize) {
        let until = Instant::now() + Duration::from_secs(10);
        while self.spawner.specs().len() < count && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            self.spawner.specs().len() >= count,
            "waited for {count} spawns, got {}",
            self.spawner.specs().len()
        );
    }

    fn wait_idle(&self) {
        let until = Instant::now() + Duration::from_secs(10);
        while self.codex.runs().active() > 0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(self.codex.runs().active(), 0, "runs stayed active");
    }

    fn fresh_lanes(&self) -> StoreLanes {
        StoreLanes::with_clock(
            self.store.clone(),
            self.data_dir.clone(),
            &self.limits,
            Arc::new(|| NOW),
        )
        .with_links_supported(true)
    }
}

#[test]
fn draft_with_spare_account_runs_on_its_lane_and_records_before_reply() {
    let r = Rig::new("spare", true, true);
    r.assign_folder(&r.work, &r.acme);
    let spare = r.slug(SPARE_ID);
    let started = started_line(SESSION_1);
    r.spawner.push(FakeRun::ok(&[&started, TURN_STARTED, DONE]));
    let active_before = fs::read(r.codex_home.join("auth.json")).unwrap();

    let reply = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "hello spare",
                "draft": "codex-new:d1",
                "account": spare,
            }),
        )
        .unwrap();

    assert_eq!(reply["id"], format!("codex:{SESSION_1}"));
    assert_eq!(
        session_account(&r.data_dir, SESSION_1).unwrap().as_deref(),
        Some(SPARE_ID),
        "record must be written before codex.send returns"
    );
    assert_eq!(
        r.store.state().active_id.as_deref(),
        Some(ACTIVE_ID),
        "active account must stay untouched"
    );
    assert_eq!(
        fs::read(r.codex_home.join("auth.json")).unwrap(),
        active_before,
        "shared auth.json must stay untouched"
    );
    assert_eq!(r.http.calls.load(Ordering::SeqCst), 0);

    let specs = r.spawner.specs();
    assert_eq!(specs.len(), 1);
    let used_home = codex_home_of(&specs[0]).expect("CODEX_HOME");
    assert_eq!(PathBuf::from(used_home), r.spare_home());
    r.wait_idle();

    let record = read_record(&r.data_dir);
    let entry = record
        .sessions
        .iter()
        .find(|e| e.session == SESSION_1)
        .expect("saved lane entry");
    assert_eq!(entry.organization.as_deref(), Some(r.acme.as_str()));
}

fn reason(err: &ApiError) -> Option<&str> {
    err.data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
}

#[test]
fn draft_account_checks_match_move_rules() {
    let r = Rig::new("checks", true, false);
    r.assign_folder(&r.work, &r.acme);
    r.assign_folder(&r.other_work, &r.globex);
    let other = r.slug(OTHER_ID);
    let spare = r.slug(SPARE_ID);

    let err = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({"draft_folder": r.work.to_string_lossy(), "text": "hi", "account": "acct-0000000000000000"}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert_eq!(reason(&err), Some("no_account"));

    let err = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({"draft_folder": r.work.to_string_lossy(), "text": "hi", "account": SPARE_ID}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert_eq!(reason(&err), Some("usage"));

    let err = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({"draft_folder": r.work.to_string_lossy(), "text": "hi", "account": other}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(reason(&err), Some("other_organization"));

    let err = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({"draft_folder": r.other_work.to_string_lossy(), "text": "hi", "account": "active"}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(reason(&err), Some("other_organization"));

    chunked::delete(&Plain(r.keychain.as_ref()), SERVICE, SPARE_ID).unwrap();
    let err = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({"draft_folder": r.work.to_string_lossy(), "text": "hi", "account": spare, "check": true}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(reason(&err), Some("signed_out"));

    let err = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({"id": format!("codex:{SESSION_1}"), "text": "hi", "account": spare}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert_eq!(reason(&err), Some("usage"));

    assert!(r.spawner.specs().is_empty());

    let no_lanes = Rig::new("unsupported", false, true);
    let spare_u = no_lanes.slug(SPARE_ID);
    let err = no_lanes
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({"draft_folder": no_lanes.work.to_string_lossy(), "text": "hi", "account": spare_u}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Failed);
    assert_eq!(reason(&err), Some("unsupported"));
    assert!(no_lanes.spawner.specs().is_empty());
}

#[test]
fn record_write_failure_stops_the_turn_and_blocks_later_wrong_account_turns() {
    let r = Rig::new("full", true, false);
    for i in 0..MAX_SESSIONS {
        let id = format!("019a5c3e-f111-7bbb-8ccc-{i:012}");
        write_rollout(&r.codex_home, &r.work, &id);
        set_session_account(&r.data_dir, &id, ACTIVE_ID).unwrap();
    }
    let spare = r.slug(SPARE_ID);
    let started = started_line(SESSION_1);
    r.spawner
        .push(FakeRun::held(&[&started, TURN_STARTED, DONE]));
    let spare_home = r.spare_home();
    write_rollout(&spare_home, &r.work, SESSION_1);

    let err = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "should stop",
                "draft": "codex-new:full",
                "account": spare,
            }),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Failed);
    r.wait_idle();

    let procs = r.spawner.processes();
    assert_eq!(procs.len(), 1);
    assert!(
        procs[0].interrupts() > 0 || procs[0].kills() > 0,
        "process must be stopped when record cannot be written"
    );
    assert_eq!(session_account(&r.data_dir, SESSION_1).unwrap(), None);
    assert!(
        !r.room
            .inner
            .named(topics::CODEX_TURN)
            .iter()
            .any(|e| e["state"] == "started" && e["session"] == SESSION_1),
        "must not emit started for an unrecorded session"
    );
    assert!(
        notchling_engine::tools::codex::list::find_rollout(
            &r.codex_home.join("sessions"),
            SESSION_1
        )
        .is_none(),
        "unrecorded rollout must not be brought into shared sessions"
    );
    assert!(
        r.fresh_lanes().acquire(SESSION_1).is_err(),
        "unrecorded session must never fall back to the active account"
    );
}

#[test]
fn crash_between_start_and_record_blocks_second_turn_on_active_account() {
    let r = Rig::new("crash", true, true);
    write_rollout(&r.codex_home, &r.work, SESSION_OLD);
    let spare = r.slug(SPARE_ID);
    r.spawner
        .push(FakeRun::gated(&[&started_line(SESSION_1), DONE]));
    r.codex.set_reply_wait(Duration::from_millis(80));
    r.codex.runs().set_announce_wait(Duration::from_secs(5));

    let reply = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "first turn",
                "draft": "codex-new:crash",
                "start": "st-crash",
                "account": spare,
            }),
        )
        .unwrap();
    assert_eq!(reply["state"], "starting");
    r.wait_spawns(1);

    lane::write_rollout_at(&r.codex_home, &r.work, SESSION_1, lane::wall_ms());
    let restarted = r.fresh_lanes();
    assert!(
        restarted.acquire(SESSION_1).is_err(),
        "session written during an unrecorded start must not run on active account"
    );
    assert!(
        matches!(
            restarted.acquire(SESSION_OLD),
            Ok(notchling_engine::tools::codex::turn_lane::TurnAccount::Default)
        ),
        "an older unrelated session in the same folder must not be blocked"
    );

    r.spawner.processes()[0].release();
    r.room.wait_turn_state("named");
    r.wait_idle();
    assert_eq!(
        session_account(&r.data_dir, SESSION_1).unwrap().as_deref(),
        Some(SPARE_ID)
    );
}

#[test]
fn session_named_late_records_account_before_named_event() {
    let r = Rig::new("late", true, true);
    r.codex.set_reply_wait(Duration::from_millis(80));
    r.codex.runs().set_announce_wait(Duration::from_secs(5));
    let spare = r.slug(SPARE_ID);
    let started = started_line(SESSION_1);
    r.spawner
        .push(FakeRun::gated(&[&started, TURN_STARTED, DONE]));

    let reply = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "slow start",
                "draft": "codex-new:late",
                "start": "st-late",
                "account": spare,
            }),
        )
        .unwrap();
    assert_eq!(reply["state"], "starting");
    assert_eq!(reply["draft"], "codex-new:late");
    assert_eq!(reply["start"], "st-late");

    r.wait_spawns(1);
    r.spawner.processes()[0].release();
    let named = r.room.wait_turn_state("named");
    assert_eq!(named["id"], format!("codex:{SESSION_1}"));
    assert_eq!(named["start"], "st-late");
    assert_eq!(
        session_account(&r.data_dir, SESSION_1).unwrap().as_deref(),
        Some(SPARE_ID),
        "record must already exist when named event arrives"
    );
    r.wait_idle();
}

#[test]
fn retry_of_the_same_draft_is_refused_while_starting_and_allowed_after_failure() {
    let r = Rig::new("retry", true, true);
    r.codex.set_reply_wait(Duration::from_millis(80));
    r.codex.runs().set_announce_wait(Duration::from_secs(5));
    let spare = r.slug(SPARE_ID);
    let active = r.slug(ACTIVE_ID);

    r.spawner.push(FakeRun::gated(&[]).exiting(1));
    let first = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "first try",
                "draft": "codex-new:same",
                "start": "st-1",
                "account": spare,
            }),
        )
        .unwrap();
    assert_eq!(first["state"], "starting");
    r.wait_spawns(1);

    let dup = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "retry",
                "draft": "codex-new:same",
                "start": "st-2",
                "account": active,
            }),
        )
        .unwrap_err();
    assert_eq!(dup.code, ErrorCode::Failed);
    assert_eq!(r.spawner.specs().len(), 1, "retry must not spawn twice");

    r.spawner.processes()[0].release();
    r.room.wait_turn_state("not_started");
    r.wait_idle();

    r.codex.set_reply_wait(Duration::from_secs(5));
    r.spawner
        .push(FakeRun::ok(&[&started_line(SESSION_1), TURN_STARTED, DONE]));
    let second = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "second try",
                "draft": "codex-new:same",
                "start": "st-3",
                "account": spare,
            }),
        )
        .unwrap();
    assert_eq!(second["id"], format!("codex:{SESSION_1}"));
    assert_eq!(
        session_account(&r.data_dir, SESSION_1).unwrap().as_deref(),
        Some(SPARE_ID)
    );
    r.wait_idle();
}

#[test]
fn two_drafts_at_once_each_keep_their_own_account() {
    let r = Rig::new("two", true, true);
    r.codex.set_reply_wait(Duration::from_millis(80));
    r.codex.runs().set_announce_wait(Duration::from_secs(5));
    let spare = r.slug(SPARE_ID);
    let active = r.slug(ACTIVE_ID);

    r.spawner.push(FakeRun::gated(&[
        &started_line(SESSION_1),
        TURN_STARTED,
        DONE,
    ]));
    r.spawner.push(FakeRun::gated(&[
        &started_line(SESSION_2),
        TURN_STARTED,
        DONE,
    ]));

    let d1 = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "draft one",
                "draft": "codex-new:one",
                "start": "st-one",
                "account": spare,
            }),
        )
        .unwrap();
    r.wait_spawns(1);
    let d2 = r
        .codex
        .call(
            ops::CODEX_SEND,
            &json!({
                "draft_folder": r.work.to_string_lossy(),
                "text": "draft two",
                "draft": "codex-new:two",
                "start": "st-two",
                "account": active,
            }),
        )
        .unwrap();
    assert_eq!(d1["state"], "starting");
    assert_eq!(d2["state"], "starting");
    r.wait_spawns(2);

    r.spawner.processes()[1].release();
    r.spawner.processes()[0].release();
    r.room.wait_turn_count(4);
    r.wait_idle();

    let specs = r.spawner.specs();
    assert_eq!(
        PathBuf::from(codex_home_of(&specs[0]).unwrap()),
        r.spare_home()
    );
    assert_eq!(
        PathBuf::from(codex_home_of(&specs[1]).unwrap()),
        r.codex_home
    );
    assert_eq!(
        session_account(&r.data_dir, SESSION_1).unwrap().as_deref(),
        Some(SPARE_ID)
    );
    assert_eq!(
        session_account(&r.data_dir, SESSION_2).unwrap().as_deref(),
        Some(ACTIVE_ID)
    );
}

#[path = "start_lane_tests.rs"]
mod lane;
