use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::limits_ops::LimitsOps;
use crate::limits_ops_tests::{rig as limits_rig, TempDir};
use crate::limits_sources::ProviderLimits;
use notchling_engine::accounts::chunked::{self, Plain};
use notchling_engine::accounts::codex::store::lane::{home as lane_home, set_session_account};
use notchling_engine::accounts::codex::store::{
    delegate, CodexDeps, CodexPaths, CodexStore, SERVICE,
};
use notchling_engine::accounts::generic_password::FakeKeychain;
use notchling_engine::accounts::ids::AccountIds;
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::bridge::net::crypto::{base64, base64_decode};
use notchling_engine::control::FakeLauncher;
use notchling_engine::delegate::options::Tool;
use notchling_engine::providers::{AccountProvider, FakeHttp, ProviderId};
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner};
use notchling_locale::chat;
use std::fs;
use std::sync::{Arc, Condvar, Mutex};

const SESSION_A: &str = "019a5c3e-e2e0-7bbb-8ccc-000000000001";
const SESSION_B: &str = "019a5c3e-e2e0-7bbb-8ccc-000000000002";
const SESSION_C: &str = "019a5c3e-e2e0-7bbb-8ccc-000000000003";
const ACTIVE_ID: &str = "u-active:ws-1";
const SPARE_ID: &str = "u-spare:ws-2";
const THIRD_ID: &str = "u-third:ws-3";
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

    fn can_answer(&self) -> bool {
        self.inner.can_answer()
    }

    fn can_follow(&self, topic: &str) -> bool {
        self.inner.can_follow(topic)
    }
}

struct Rig {
    _dir: Dir,
    state_dir: PathBuf,
    data_dir: PathBuf,
    keychain: Arc<FakeKeychain>,
    procs: Arc<FakeProcs>,
    store: Arc<CodexStore>,
    limits: Arc<LimitsOps>,
    ids: AccountIds,
    spawner: Arc<FakeSpawner>,
    room: Arc<NotifyingRoom>,
    ops: CodexOps,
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

fn save_login(keychain: &FakeKeychain, id: &str, bytes: &[u8]) {
    chunked::write(&Plain(keychain), SERVICE, id, &base64(bytes)).unwrap();
}

fn read_saved(keychain: &FakeKeychain, id: &str) -> Option<Vec<u8>> {
    chunked::read(&Plain(keychain), SERVICE, id)
        .ok()
        .flatten()
        .and_then(|v| base64_decode(&v))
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

impl Rig {
    fn new(tag: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("nl-codex-lanes-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let work = home.join("work");
        let codex_home = home.join("codex");
        let state_dir = root.join("state");
        let data_dir = root.join("data");
        for dir in [
            &work,
            &codex_home.join("sessions"),
            &codex_home.join("prompts"),
            &codex_home.join("skills"),
            &state_dir,
            &data_dir,
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        let home = fs::canonicalize(&home).unwrap();
        let codex_home = home.join("codex");
        let work = home.join("work");
        for session in [SESSION_A, SESSION_B, SESSION_C] {
            write_rollout(&codex_home, &work, session);
        }
        fs::write(codex_home.join("AGENTS.md"), b"shared").unwrap();
        fs::write(codex_home.join("config.toml"), b"").unwrap();
        fs::write(codex_home.join("models_cache.json"), b"{\"models\":[]}").unwrap();

        let active = fake_login("u-active", "ws-1", "rt-a1");
        let spare = fake_login("u-spare", "ws-2", "rt-b1");
        let third = fake_login("u-third", "ws-3", "rt-c1");
        fs::write(codex_home.join("auth.json"), &active).unwrap();

        let keychain = Arc::new(FakeKeychain::new());
        save_login(&keychain, ACTIVE_ID, &active);
        save_login(&keychain, SPARE_ID, &spare);
        save_login(&keychain, THIRD_ID, &third);
        let book = notchling_engine::docfile::DocFile::new(
            &data_dir,
            notchling_engine::accounts::book::CODEX_DOC,
            state_dir.join("codex.json"),
        );
        notchling_engine::accounts::book::write_accounts(
            &book,
            &[
                notchling_engine::accounts::book::Saved {
                    id: ACTIVE_ID.into(),
                    email: "a@example.invalid".into(),
                    plan: Some("plus".into()),
                    organization: None,
                },
                notchling_engine::accounts::book::Saved {
                    id: SPARE_ID.into(),
                    email: "b@example.invalid".into(),
                    plan: Some("plus".into()),
                    organization: None,
                },
                notchling_engine::accounts::book::Saved {
                    id: THIRD_ID.into(),
                    email: "c@example.invalid".into(),
                    plan: Some("plus".into()),
                    organization: None,
                },
            ],
        );
        let procs = Arc::new(FakeProcs::new().answer(PS, ""));
        let store = Arc::new(CodexStore::new(
            CodexDeps {
                keychain: keychain.clone(),
                http: Arc::new(FakeHttp::default()),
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

        let (limits_tmp, accounts_flag, _, limits_raw) = limits_rig();
        accounts_flag.set(true);
        let limits = Arc::new(limits_raw);
        limits.set_codex_store(store.clone());
        limits.set_codex(
            Arc::new(ProviderLimits::new(accounts_flag, store.clone())),
            Box::new(|| false),
        );

        let spawner = Arc::new(FakeSpawner::new());
        let room = NotifyingRoom::new();
        let acting = Arc::new(Acting::in_memory(true));
        let bin = home.join("bin").join("codex");
        let ops = CodexOps::new(
            acting,
            CodexSetup {
                codex_home,
                home: home.clone(),
                data_dir: data_dir.clone(),
                fixture: false,
            },
            spawner.clone(),
            Arc::new(FakeLauncher::new()),
            room.clone(),
        )
        .with_resolver(Box::new(move || Some((bin.clone(), "usr-bin".into()))));
        ops.attach_lanes(Arc::new(StoreLanes::with_clock(
            store.clone(),
            data_dir.clone(),
            limits.clone(),
            Arc::new(|| NOW),
        )));
        let ids = AccountIds::in_dir(&data_dir.join("daemon"));
        Self {
            _dir: Dir(root),
            state_dir,
            data_dir,
            keychain,
            procs,
            store,
            limits,
            ids,
            spawner,
            room,
            ops,
            _limits_tmp: limits_tmp,
        }
    }

    fn slug(&self, id: &str) -> String {
        self.ids.id(ProviderId::CODEX, id).unwrap()
    }

    fn send(&self, session: &str, text: &str) -> Result<Value, ApiError> {
        self.ops.call(
            ops::CODEX_SEND,
            &json!({"id": format!("codex:{session}"), "text": text}),
        )
    }

    fn wait_idle(&self) {
        let until = Instant::now() + Duration::from_secs(10);
        while self.ops.runs().active() > 0 && Instant::now() < until {
            std::thread::yield_now();
        }
        assert_eq!(self.ops.runs().active(), 0, "turns stayed active");
    }
}

fn codex_home_of(spec: &notchling_engine::tools::codex::plan::TurnSpec) -> Option<&str> {
    spec.env
        .iter()
        .find(|(k, _)| k == "CODEX_HOME")
        .and_then(|(_, v)| v.as_deref())
}

#[test]
fn two_sessions_on_two_accounts_run_in_separate_lane_homes_and_renew_saves() {
    let r = Rig::new("two-accts");
    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    set_session_account(&r.data_dir, SESSION_B, THIRD_ID).unwrap();
    let spare_dir = lane_home(&r.state_dir, &r.slug(SPARE_ID)).unwrap();
    let third_dir = lane_home(&r.state_dir, &r.slug(THIRD_ID)).unwrap();
    r.procs.set_start(501, 1000);
    r.procs.set_start(502, 2000);

    let mut run_a = FakeRun::held(&[TURN_STARTED]);
    run_a.pid = Some(501);
    let mut run_b = FakeRun::held(&[TURN_STARTED]);
    run_b.pid = Some(502);
    r.spawner.push(run_a);
    r.spawner.push(run_b);

    r.send(SESSION_A, "hi a").unwrap();
    r.send(SESSION_B, "hi b").unwrap();
    let specs = r.spawner.specs();
    assert_eq!(
        codex_home_of(&specs[0]),
        Some(spare_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        codex_home_of(&specs[1]),
        Some(third_dir.to_string_lossy().as_ref())
    );

    let renewed = fake_login("u-spare", "ws-2", "rt-b-renewed");
    fs::write(spare_dir.join("auth.json"), &renewed).unwrap();
    r.spawner.processes()[0].release();
    r.spawner.processes()[1].release();
    r.room.wait_turns(4);
    r.wait_idle();

    assert_eq!(
        read_saved(&r.keychain, SPARE_ID).as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!spare_dir.join("auth.json").exists());
    assert!(!third_dir.join("auth.json").exists());
}

#[test]
fn two_turns_on_one_account_and_delegate_in_between() {
    let r = Rig::new("one-acct-delegate");
    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    set_session_account(&r.data_dir, SESSION_B, SPARE_ID).unwrap();
    let slug = r.slug(SPARE_ID);
    let spare_lane = lane_home(&r.state_dir, &slug).unwrap();

    r.spawner.push(FakeRun::held(&[TURN_STARTED]));
    r.spawner.push(FakeRun::held(&[TURN_STARTED]));
    r.send(SESSION_A, "one").unwrap();
    r.send(SESSION_B, "two").unwrap();
    let specs = r.spawner.specs();
    assert_eq!(
        codex_home_of(&specs[0]),
        Some(spare_lane.to_string_lossy().as_ref())
    );
    assert_eq!(
        codex_home_of(&specs[1]),
        Some(spare_lane.to_string_lossy().as_ref())
    );
    let delegate_dir = delegate::home(&r.state_dir, &slug).unwrap();
    assert!(delegate::request(&delegate_dir, false, "n1"));
    assert!(r
        .store
        .delegate_request(SPARE_ID, &slug, "prepare", "n1")
        .is_none());

    r.spawner.processes()[0].release();
    r.room.wait_turns(3);
    assert!(spare_lane.join("auth.json").exists());
    r.spawner.processes()[1].release();
    r.room.wait_turns(4);
    r.wait_idle();
    assert!(!spare_lane.join("auth.json").exists());

    let gate = notchling_engine::delegate::quota_switch::try_gate(&delegate_dir, Tool::Codex, true)
        .unwrap();
    assert!(delegate::request(&delegate_dir, false, "n2"));
    assert!(r
        .store
        .delegate_request(SPARE_ID, &slug, "prepare", "n2")
        .is_some());
    let err = r.send(SESSION_A, "blocked").unwrap_err();
    assert_eq!(err.message, chat::codex_account_busy());
    assert_eq!(r.spawner.specs().len(), 2);

    assert!(delegate::request(&delegate_dir, true, "n2"));
    assert!(r
        .store
        .delegate_request(SPARE_ID, &slug, "finish", "n2")
        .is_some());
    drop(gate);
    r.spawner.push(FakeRun::ok(&[DONE]));
    r.send(SESSION_A, "after").unwrap();
    r.room.wait_turns(6);
    r.wait_idle();
    assert_eq!(r.spawner.specs().len(), 3);
}

#[test]
fn signed_out_removed_and_unsupported_refuse_without_fallback() {
    let r = Rig::new("refusals");
    set_session_account(&r.data_dir, SESSION_A, THIRD_ID).unwrap();
    let _ = chunked::delete(&Plain(r.keychain.as_ref()), SERVICE, THIRD_ID);
    let err = r.send(SESSION_A, "signed out").unwrap_err();
    assert_eq!(err.message, chat::codex_account_signed_out());

    r.store.remove(THIRD_ID).unwrap();
    set_session_account(&r.data_dir, SESSION_A, THIRD_ID).unwrap();
    let err = r.send(SESSION_A, "removed").unwrap_err();
    assert_eq!(err.message, chat::codex_account_removed());

    set_session_account(&r.data_dir, SESSION_B, SPARE_ID).unwrap();
    r.procs.set_env_unsupported();
    let err = r.send(SESSION_B, "unsupported").unwrap_err();
    assert_eq!(err.message, chat::codex_account_unsupported());
    assert!(r.spawner.specs().is_empty());
}

#[test]
fn limit_hit_records_on_spare_account_not_active() {
    let r = Rig::new("limit");
    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    let line = json!({"type": "turn.failed", "error": {"message": "You've hit your usage limit."}})
        .to_string();
    r.spawner.push(FakeRun::ok(&[&line]).exiting(1));
    r.send(SESSION_A, "hit limit").unwrap();
    r.room.wait_turns(2);
    r.wait_idle();

    let hits = r.limits.delegate_hits(Tool::Codex, NOW);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].account, SPARE_ID);
    assert_ne!(hits[0].account, ACTIVE_ID);
}

#[test]
fn writer_lock_in_lane_blocks_shared_turn_and_close_releases_lane() {
    let r = Rig::new("lock-and-close");
    let spare_lane = lane_home(&r.state_dir, &r.slug(SPARE_ID)).unwrap();
    let locks = spare_lane.join("thread-writer-locks");
    fs::create_dir_all(&locks).unwrap();
    let lock_file = fs::File::create(locks.join(format!("{SESSION_C}.lock"))).unwrap();
    lock_file.try_lock().unwrap();
    let err = r.send(SESSION_C, "shared blocked").unwrap_err();
    assert_eq!(err.message, chat::codex_open_elsewhere());
    assert!(r.spawner.specs().is_empty());
    drop(lock_file);

    set_session_account(&r.data_dir, SESSION_A, SPARE_ID).unwrap();
    r.spawner.push(FakeRun::held(&[TURN_STARTED]));
    r.send(SESSION_A, "stay").unwrap();
    assert!(spare_lane.join("auth.json").exists());
    r.ops.close();
    assert_eq!(r.ops.runs().active(), 0);
    assert!(!spare_lane.join("auth.json").exists());
}
