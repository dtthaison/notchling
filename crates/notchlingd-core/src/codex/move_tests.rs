use super::*;
use crate::accounts_ops::{AccountsOps, GatedHttp, GatedSecurity};
use crate::acting_ops::{ActingOps, NoTerminal, Room};
use crate::acting_ops_tests::{app, FakeRoom};
use crate::every_session::EverySession;
use crate::late_emit::Events;
use crate::limits_ops::LimitsOps;
use crate::limits_ops_tests::{rig as limits_rig, TempDir};
use crate::limits_sources::ProviderLimits;
use crate::op_group::OpGroup;
use crate::outbox_runners::Delivery;
use notchling_engine::accounts::book::{self, Saved};
use notchling_engine::accounts::chunked::{self, Plain};
use notchling_engine::accounts::claude::{ClaudeAccounts, ClaudeEnv};
use notchling_engine::accounts::codex::store::lane::{
    home as lane_home, read_record, session_account, set_session_account, MAX_SESSIONS,
};
use notchling_engine::accounts::codex::store::{CodexDeps, CodexPaths, CodexStore, SERVICE};
use notchling_engine::accounts::fake::{PanicHttp as ClaudePanicHttp, PanicKeychain};
use notchling_engine::accounts::generic_password::{FakeKeychain, Keychain, KeychainError};
use notchling_engine::accounts::ids::AccountIds;
use notchling_engine::accounts::keychain::Keys;
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::bridge::net::crypto::base64;
use notchling_engine::control::FakeLauncher;
use notchling_engine::delegate::options::Tool;
use notchling_engine::docfile::DocFile;
use notchling_engine::lanes::LaneStore;
use notchling_engine::organizations::Organizations;
use notchling_engine::providers::{
    AccountProvider, HttpClient, HttpRequest, HttpResponse, ProviderId,
};
use notchling_engine::sessions::Roots;
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner};
use notchling_engine::tools::codex::writer;
use notchling_events::{MemorySink, Salt};
use notchling_local_api::{Caller, ClientKind, Tier};
use notchling_locale::chat;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

const SESSION_A: &str = "019a5c3e-e2e0-7bbb-8ccc-000000000101";
const SESSION_B: &str = "019a5c3e-e2e0-7bbb-8ccc-000000000102";
const SESSION_C: &str = "019a5c3e-e2e0-7bbb-8ccc-000000000103";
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

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct CountingHttp {
    calls: AtomicUsize,
}

impl HttpClient for CountingHttp {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err("network forbidden in tests".into())
    }
}

struct NotifyingRoom {
    inner: FakeRoom,
    cv: Condvar,
    gate: Mutex<()>,
}

impl NotifyingRoom {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: FakeRoom::default(),
            cv: Condvar::new(),
            gate: Mutex::new(()),
        })
    }

    fn wait_turns(&self, count: usize) -> Vec<Value> {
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

impl Room for NotifyingRoom {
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

struct CountingKeychain {
    inner: FakeKeychain,
    calls: AtomicUsize,
}

impl CountingKeychain {
    fn new() -> Self {
        Self {
            inner: FakeKeychain::new(),
            calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn reset(&self) {
        self.calls.store(0, Ordering::SeqCst);
    }
}

impl Keychain for CountingKeychain {
    fn read(&self, service: &str, account: &str) -> Option<String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.read(service, account)
    }

    fn read_checked(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.read_checked(service, account)
    }

    fn write(&self, service: &str, account: &str, value: &str) -> Result<(), KeychainError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.write(service, account, value)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.delete(service, account)
    }
}

struct Rig {
    _dir: Dir,
    home: PathBuf,
    codex_home: PathBuf,
    work: PathBuf,
    state_dir: PathBuf,
    data_dir: PathBuf,
    keychain: Arc<CountingKeychain>,
    http: Arc<CountingHttp>,
    procs: Arc<FakeProcs>,
    store: Arc<CodexStore>,
    limits: Arc<LimitsOps>,
    ids: AccountIds,
    spawner: Arc<FakeSpawner>,
    room: Arc<NotifyingRoom>,
    sink: Arc<MemorySink>,
    acting: Arc<ActingOps>,
    accounts: Arc<AccountsOps>,
    codex: Arc<CodexOps>,
    store_lanes: Arc<StoreLanes>,
    every: Arc<EverySession>,
    acme: String,
    globex: String,
    _limits_tmp: TempDir,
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

fn agent_caller() -> Caller {
    Caller {
        pid: Some(42),
        peer: None,
        tier: Tier::Agent,
        client: ClientKind::Cli,
    }
}

fn codex_home_of(spec: &notchling_engine::tools::codex::plan::TurnSpec) -> Option<&str> {
    spec.env
        .iter()
        .find(|(k, _)| k == "CODEX_HOME")
        .and_then(|(_, v)| v.as_deref())
}

impl Rig {
    fn new(tag: &str, links_supported: bool) -> Self {
        Self::new_with(tag, links_supported, None, None)
    }

    fn new_with(
        tag: &str,
        links_supported: bool,
        launcher: Option<Arc<dyn notchling_engine::control::Launcher>>,
        http_override: Option<Arc<dyn HttpClient>>,
    ) -> Self {
        let root = std::env::temp_dir().join(format!("nl-codex-move-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let work = home.join("work");
        let codex_home = home.join("codex");
        let claude_dir = home.join("claude");
        let state_dir = root.join("state");
        let data_dir = home.join("data");
        for dir in [
            &work,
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
        let data_dir = home.join("data");
        let codex_home = home.join("codex");
        let claude_dir = home.join("claude");
        let work = home.join("work");
        for session in [SESSION_A, SESSION_B, SESSION_C] {
            write_rollout(&codex_home, &work, session);
        }
        fs::write(codex_home.join("AGENTS.md"), b"shared").unwrap();
        fs::write(codex_home.join("config.toml"), b"").unwrap();
        fs::write(codex_home.join("models_cache.json"), b"{\"models\":[]}").unwrap();

        let active = fake_login("u-active", "ws-1", "rt-a1");
        let spare = fake_login("u-spare", "ws-2", "rt-b1");
        let other = fake_login("u-other", "ws-3", "rt-c1");
        fs::write(codex_home.join("auth.json"), &active).unwrap();

        let keychain = Arc::new(CountingKeychain::new());
        save_login(keychain.as_ref(), ACTIVE_ID, &active);
        save_login(keychain.as_ref(), SPARE_ID, &spare);
        save_login(keychain.as_ref(), OTHER_ID, &other);
        let book = DocFile::new(&data_dir, book::CODEX_DOC, state_dir.join("codex.json"));
        book::write_accounts(
            &book,
            &[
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
                Saved {
                    id: OTHER_ID.into(),
                    email: OTHER_EMAIL.into(),
                    plan: Some("plus".into()),
                    organization: Some("globex".into()),
                },
            ],
        );
        let orgs = Organizations::new(&data_dir).with_home(&home);
        let acme = orgs.create("acme", None, None).unwrap();
        let globex = orgs.create("globex", None, None).unwrap();
        orgs.set_organization(
            notchling_engine::organizations::Kind::Codex,
            ACTIVE_ID,
            &acme,
        )
        .unwrap();
        orgs.set_organization(
            notchling_engine::organizations::Kind::Codex,
            SPARE_ID,
            &acme,
        )
        .unwrap();
        orgs.set_organization(
            notchling_engine::organizations::Kind::Codex,
            OTHER_ID,
            &globex,
        )
        .unwrap();
        book::write_accounts(
            &book,
            &[
                Saved {
                    id: ACTIVE_ID.into(),
                    email: ACTIVE_EMAIL.into(),
                    plan: Some("plus".into()),
                    organization: Some(acme.clone()),
                },
                Saved {
                    id: SPARE_ID.into(),
                    email: SPARE_EMAIL.into(),
                    plan: Some("pro".into()),
                    organization: Some(acme.clone()),
                },
                Saved {
                    id: OTHER_ID.into(),
                    email: OTHER_EMAIL.into(),
                    plan: Some("plus".into()),
                    organization: Some(globex.clone()),
                },
            ],
        );

        let http = Arc::new(CountingHttp {
            calls: AtomicUsize::new(0),
        });
        let http_client: Arc<dyn HttpClient> = http_override.unwrap_or_else(|| http.clone());
        let procs = Arc::new(FakeProcs::new().answer(PS, ""));
        let store = Arc::new(CodexStore::new(
            CodexDeps {
                keychain: keychain.clone(),
                http: http_client,
                procs: procs.clone(),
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
        let room = NotifyingRoom::new();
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
                launcher.unwrap_or_else(|| Arc::new(FakeLauncher::new())),
                room.clone(),
            )
            .with_resolver(Box::new(move || Some((bin.clone(), "usr-bin".into())))),
        );
        let store_lanes = Arc::new(
            StoreLanes::with_clock(store.clone(), data_dir.clone(), &limits, Arc::new(|| NOW))
                .with_links_supported(links_supported),
        );
        codex.attach_store_lanes(store_lanes.clone());

        let sink = Arc::new(MemorySink::new());
        let events = Events::new(sink.clone(), Arc::new(Salt([7u8; 32]).into()));
        let roots = Roots {
            main_dir: claude_dir.clone(),
            lanes_file: data_dir.join("lanes.json"),
        };
        let acting = Arc::new(
            ActingOps::new(
                switch,
                Arc::new(Mutex::new(json!([]))),
                roots,
                room.clone(),
                Box::new(NoTerminal),
            )
            .with_events(events),
        );
        acting.attach_codex(codex.clone());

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
            events: sink.clone(),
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

        let layout = Layout {
            claude_dir,
            data_dir: data_dir.clone(),
            socket: root.join("d.sock"),
            socket_given: true,
            fixture: true,
        };
        let every = EverySession::new(&layout);
        every.attach_codex_account(store_lanes.session_accounts_lookup());
        let every = Arc::new(every);

        let ids = AccountIds::in_dir(&data_dir.join("daemon"));
        Self {
            _dir: Dir(root),
            home,
            codex_home,
            work,
            state_dir,
            data_dir,
            keychain,
            http,
            procs,
            store,
            limits,
            ids,
            spawner,
            room,
            sink,
            acting,
            accounts,
            codex,
            store_lanes,
            every,
            acme,
            globex,
            _limits_tmp: limits_tmp,
        }
    }

    fn slug(&self, id: &str) -> String {
        self.ids.id(ProviderId::CODEX, id).unwrap()
    }

    fn move_codex(&self, session: &str, account: &str) -> Result<Value, ApiError> {
        self.acting.call(
            &app(),
            ops::SESSION_MOVE,
            &json!({"id": format!("codex:{session}"), "tool": "codex", "account": account}),
        )
    }

    fn wait_idle(&self) {
        let until = Instant::now() + Duration::from_secs(10);
        while self.codex.runs().active() > 0 && Instant::now() < until {
            std::thread::yield_now();
        }
        assert_eq!(self.codex.runs().active(), 0, "turns stayed active");
    }

    fn assert_no_raw_emails(&self, text: &str, context: &str) {
        for email in [ACTIVE_EMAIL, SPARE_EMAIL, OTHER_EMAIL] {
            assert!(
                !text.contains(email),
                "raw email leaked in {context}: {text}"
            );
        }
    }
}

#[test]
fn move_to_spare_runs_next_turn_there_emits_events_and_moves_back_to_active() {
    let r = Rig::new("move-roundtrip", true);
    let spare_dir = lane_home(&r.state_dir, &r.slug(SPARE_ID)).unwrap();

    let reply = r.move_codex(SESSION_A, SPARE_ID).unwrap();
    assert_eq!(reply["id"], format!("codex:{SESSION_A}"));
    assert_eq!(reply["followingActive"], false);
    assert_eq!(reply["account"]["id"], r.slug(SPARE_ID));
    r.assert_no_raw_emails(&reply.to_string(), "move reply");
    assert_eq!(
        session_account(&r.data_dir, SESSION_A).unwrap().as_deref(),
        Some(SPARE_ID)
    );

    let session_events = r.room.inner.named(topics::SESSION_CHANGED);
    assert_eq!(session_events.len(), 1);
    assert_eq!(session_events[0]["id"], format!("codex:{SESSION_A}"));
    assert_eq!(session_events[0]["row"]["account"]["id"], r.slug(SPARE_ID));
    r.assert_no_raw_emails(&session_events[0].to_string(), "session.changed");

    let account_events = r.room.inner.named(topics::ACCOUNTS_CHANGED);
    assert_eq!(account_events.len(), 1);
    r.assert_no_raw_emails(&account_events[0].to_string(), "accounts.changed");

    let logged = r.sink.events();
    let control = logged
        .iter()
        .find(|e| e.spec.name == "session.control")
        .expect("session.control event");
    let control_text = format!("{control:?}");
    assert!(control_text.contains("move"), "{control_text}");
    assert!(control_text.contains("done"), "{control_text}");
    r.assert_no_raw_emails(&control_text, "session.control");

    let rows = r.every.values((NOW * 1000.0) as i64);
    let row_a = rows
        .iter()
        .find(|v| v["id"] == format!("codex:{SESSION_A}"))
        .expect("row A");
    assert_eq!(row_a["account"]["id"], r.slug(SPARE_ID));
    assert!(row_a["account"]["label"].as_str().unwrap().contains('*'));
    r.assert_no_raw_emails(&row_a.to_string(), "sessions.list row A");
    let row_b = rows
        .iter()
        .find(|v| v["id"] == format!("codex:{SESSION_B}"))
        .expect("row B");
    assert!(row_b.get("account").is_none());

    r.spawner.push(FakeRun::ok(&[DONE]));
    r.codex
        .call(
            ops::CODEX_SEND,
            &json!({"id": format!("codex:{SESSION_A}"), "text": "on spare"}),
        )
        .unwrap();
    r.room.wait_turns(2);
    r.wait_idle();
    assert_eq!(
        codex_home_of(&r.spawner.specs()[0]),
        Some(spare_dir.to_string_lossy().as_ref())
    );

    let back = r.move_codex(SESSION_A, "active").unwrap();
    assert_eq!(back["followingActive"], true);
    assert!(back["account"].is_null());
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);

    r.spawner.push(FakeRun::ok(&[DONE]));
    r.codex
        .call(
            ops::CODEX_SEND,
            &json!({"id": format!("codex:{SESSION_A}"), "text": "on active"}),
        )
        .unwrap();
    r.room.wait_turns(4);
    r.wait_idle();
    assert_eq!(
        codex_home_of(&r.spawner.specs()[1]),
        Some(r.codex_home.to_string_lossy().as_ref())
    );
    assert_eq!(r.http.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn move_refuses_during_turn_keeps_queued_turn_and_refuses_writer_lock() {
    let r = Rig::new("busy-writer", true);
    r.procs.set_start(501, 1000);
    let mut held = FakeRun::held(&[TURN_STARTED]);
    held.pid = Some(501);
    r.spawner.push(held);

    r.codex
        .call(
            ops::CODEX_SEND,
            &json!({"id": format!("codex:{SESSION_A}"), "text": "running"}),
        )
        .unwrap();
    r.room.wait_turns(1);

    let err = r.move_codex(SESSION_A, SPARE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_running());
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);
    r.spawner.processes()[0].release();
    r.wait_idle();

    let guard = r.codex.runs().try_begin_move(SESSION_A).unwrap();
    assert_eq!(
        r.codex.start_turn(SESSION_A, "queued", None),
        Err(Delivery::Busy)
    );
    drop(guard);

    let locks = r.codex_home.join("thread-writer-locks");
    fs::create_dir_all(&locks).unwrap();
    let lock = writer::lock(&r.codex_home, SESSION_A).unwrap().unwrap();
    let err = r.move_codex(SESSION_A, SPARE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_open_elsewhere());
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);
    drop(lock);

    r.move_codex(SESSION_A, SPARE_ID).unwrap();
    r.spawner.push(FakeRun::ok(&[TURN_STARTED, DONE]));
    assert_eq!(r.codex.start_turn(SESSION_A, "queued", None), Ok(()));
    r.wait_idle();
    let spare_dir = lane_home(&r.state_dir, &r.slug(SPARE_ID)).unwrap();
    assert_eq!(
        codex_home_of(&r.spawner.specs()[1]),
        Some(spare_dir.to_string_lossy().as_ref())
    );
}

#[test]
fn move_refuses_unknown_removed_signed_out_other_org_and_unsupported() {
    let r = Rig::new("refusals", true);

    let err = r.move_codex(SESSION_A, "u-missing:ws-9").unwrap_err();
    assert_eq!(err.message, chat::codex_move_unknown_account());
    r.assert_no_raw_emails(&err.message, "unknown account");

    let err = r.move_codex(SESSION_A, OTHER_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_other_organization());
    r.assert_no_raw_emails(&err.message, "other org");

    chunked::delete(&Plain(r.keychain.as_ref()), SERVICE, SPARE_ID).unwrap();
    let err = r.move_codex(SESSION_A, SPARE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_account_signed_out());

    r.store.remove(SPARE_ID).unwrap();
    let err = r.move_codex(SESSION_A, SPARE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_unknown_account());
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);

    let u = Rig::new("unsupported", false);
    let err = u.move_codex(SESSION_A, SPARE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_unsupported());
    assert!(
        err.message.contains("isn't possible here"),
        "{}",
        err.message
    );
    assert_eq!(session_account(&u.data_dir, SESSION_A).unwrap(), None);
}

#[test]
fn move_refuses_when_record_is_full_and_when_files_cannot_come_home() {
    let r = Rig::new("full-and-files", true);
    for i in 0..MAX_SESSIONS {
        let id = format!("019a5c3e-e2e0-7bbb-8ccc-{i:012x}");
        write_rollout(&r.codex_home, &r.work, &id);
        set_session_account(&r.data_dir, &id, ACTIVE_ID).unwrap();
    }
    let fresh = "019a5c3e-e2e0-7bbb-8ccc-ffffffffffff";
    write_rollout(&r.codex_home, &r.work, fresh);
    let err = r.move_codex(fresh, SPARE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_move_record_full());
    assert_eq!(session_account(&r.data_dir, fresh).unwrap(), None);

    let c = Rig::new("files-home", true);
    let lane_dir = lane_home(&c.state_dir, &c.slug(SPARE_ID)).unwrap();
    write_rollout(&lane_dir, &c.work, SESSION_A);
    let lane_locks = lane_dir.join("thread-writer-locks");
    fs::create_dir_all(&lane_locks).unwrap();
    let lock = writer::lock(&lane_dir, SESSION_A).unwrap().unwrap();
    let err = c.move_codex(SESSION_A, SPARE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_open_elsewhere());
    assert_eq!(session_account(&c.data_dir, SESSION_A).unwrap(), None);
    drop(lock);

    let lane_file = lane_dir.join(format!(
        "sessions/2026/11/08/rollout-2026-11-08T09-00-00-{SESSION_A}.jsonl"
    ));
    let mut text = fs::read_to_string(&lane_file).unwrap();
    text.push_str("{\"type\":\"conflict-lane\"}\n");
    fs::write(&lane_file, text).unwrap();
    let shared_file = c.codex_home.join(format!(
        "sessions/2026/11/08/rollout-2026-11-08T09-00-00-{SESSION_A}.jsonl"
    ));
    let mut stext = fs::read_to_string(&shared_file).unwrap();
    stext.push_str("{\"type\":\"conflict-shared\"}\n");
    fs::write(&shared_file, stext).unwrap();
    let err = c.move_codex(SESSION_A, SPARE_ID).unwrap_err();
    assert_eq!(err.message, chat::codex_history_conflict());
    assert_eq!(session_account(&c.data_dir, SESSION_A).unwrap(), None);
}

#[test]
fn lanes_list_reports_codex_accounts_counts_limits_and_no_emails() {
    let r = Rig::new("lanes-list", true);
    r.move_codex(SESSION_A, SPARE_ID).unwrap();
    r.move_codex(SESSION_B, SPARE_ID).unwrap();
    chunked::delete(&Plain(r.keychain.as_ref()), SERVICE, OTHER_ID).unwrap();
    r.store.sync(false);
    r.keychain.reset();
    r.http.calls.store(0, Ordering::SeqCst);

    let reply = r
        .accounts
        .call(&app(), ops::LANES_LIST, &json!({}))
        .unwrap();
    assert_eq!(r.keychain.calls(), 0);
    assert_eq!(reply["codexLanesSupported"], true);
    let list = reply["codexAccounts"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    let active = list.iter().find(|a| a["id"] == ACTIVE_ID).unwrap();
    assert_eq!(active["active"], true);
    assert!(active["signedIn"].is_null());
    assert!(active["organization"].is_string());
    assert_eq!(active["sessions"], 0);
    let spare = list.iter().find(|a| a["id"] == SPARE_ID).unwrap();
    assert_eq!(spare["active"], false);
    assert!(spare["signedIn"].is_null());
    assert_eq!(spare["organization"], active["organization"]);
    assert_eq!(spare["sessions"], 2);
    assert!(spare["label"].as_str().unwrap().contains('*'));
    let other = list.iter().find(|a| a["id"] == OTHER_ID).unwrap();
    assert_eq!(other["signedIn"], false);
    assert_ne!(other["organization"], active["organization"]);
    assert_eq!(other["sessions"], 0);
    r.assert_no_raw_emails(&reply.to_string(), "lanes.list");
    assert_eq!(r.http.calls.load(Ordering::SeqCst), 0);
    assert_eq!(read_record(&r.data_dir).sessions.len(), 2);
}

#[test]
fn agent_is_refused_direct_session_move() {
    let r = Rig::new("agent-refused", true);
    let err = r
        .acting
        .call(
            &agent_caller(),
            ops::SESSION_MOVE,
            &json!({"id": format!("codex:{SESSION_A}"), "tool": "codex", "account": SPARE_ID}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert_eq!(session_account(&r.data_dir, SESSION_A).unwrap(), None);
}

#[test]
fn switching_active_account_keeps_records_and_routes_each_session() {
    let r = Rig::new("active-switch", true);
    r.move_codex(SESSION_A, SPARE_ID).unwrap();
    r.move_codex(SESSION_B, ACTIVE_ID).unwrap();
    let old_active_dir = lane_home(&r.state_dir, &r.slug(ACTIVE_ID)).unwrap();

    r.store.switch_to(SPARE_ID).unwrap();
    assert_eq!(
        session_account(&r.data_dir, SESSION_A).unwrap().as_deref(),
        Some(SPARE_ID)
    );
    assert_eq!(
        session_account(&r.data_dir, SESSION_B).unwrap().as_deref(),
        Some(ACTIVE_ID)
    );

    r.spawner.push(FakeRun::ok(&[DONE]));
    r.codex
        .call(
            ops::CODEX_SEND,
            &json!({"id": format!("codex:{SESSION_A}"), "text": "now active"}),
        )
        .unwrap();
    r.room.wait_turns(2);
    r.wait_idle();
    assert_eq!(
        codex_home_of(&r.spawner.specs()[0]),
        Some(r.codex_home.to_string_lossy().as_ref())
    );

    r.spawner.push(FakeRun::ok(&[DONE]));
    r.codex
        .call(
            ops::CODEX_SEND,
            &json!({"id": format!("codex:{SESSION_B}"), "text": "now lane"}),
        )
        .unwrap();
    r.room.wait_turns(4);
    r.wait_idle();
    assert_eq!(
        codex_home_of(&r.spawner.specs()[1]),
        Some(old_active_dir.to_string_lossy().as_ref())
    );
    let _ = Tool::Codex;
    let _ = r.home.clone();
    let _ = r.limits.clone();
}

#[path = "move_round2_tests.rs"]
mod round2;

#[path = "move_review_tests.rs"]
mod review;

#[path = "move_repair_tests.rs"]
mod repair;
