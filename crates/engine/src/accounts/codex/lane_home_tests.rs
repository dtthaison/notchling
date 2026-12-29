use super::store::delegate;
use super::store::lane::{LaneError, LaneStart};
use super::store::{CodexDeps, CodexPaths, CodexStore, SERVICE};
use super::store_tests::FUTURE;
use crate::accounts::chunked::{self, Plain};
use crate::accounts::generic_password::FakeKeychain;
use crate::accounts::jwt;
use crate::accounts::proc_env::{EnvSeen, Holder};
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::delegate::options::Tool;
use crate::delegate::quota_switch::try_gate;
use crate::providers::{AccountProvider, FakeHttp};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

struct Rig {
    root: PathBuf,
    keychain: Arc<FakeKeychain>,
    procs: Arc<FakeProcs>,
    store: CodexStore,
}

impl Rig {
    fn new(tag: &str, procs: FakeProcs) -> Self {
        let root = std::env::temp_dir().join(format!("nl-codex-lh-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let shared = root.join("codex");
        for name in ["sessions", "prompts", "skills"] {
            fs::create_dir_all(shared.join(name)).unwrap();
        }
        fs::write(shared.join("AGENTS.md"), b"shared").unwrap();
        fs::write(
            shared.join("config.toml"),
            b"cli_auth_credentials_store = \"keyring\"\n",
        )
        .unwrap();
        fs::write(shared.join("models_cache.json"), b"{\"models\":[]}").unwrap();
        let keychain = Arc::new(FakeKeychain::new());
        let procs = Arc::new(procs);
        let store = CodexStore::new(
            CodexDeps {
                keychain: keychain.clone(),
                http: Arc::new(FakeHttp::default()),
                procs: procs.clone(),
                apps: Arc::new(FakeApps::new()),
                clock: Arc::new(|| 1_794_000_000.0),
            },
            CodexPaths {
                home: shared,
                state_dir: root.join("state"),
                data_dir: root.clone(),
            },
        );
        let active = fake_login("u-active", "ws-1", "rt-a1");
        let spare = fake_login("u-spare", "ws-2", "rt-b1");
        let third = fake_login("u-third", "ws-3", "rt-c1");
        fs::write(root.join("codex/auth.json"), &active).unwrap();
        save(&keychain, "u-active:ws-1", &active);
        save(&keychain, "u-spare:ws-2", &spare);
        save(&keychain, "u-third:ws-3", &third);
        store.sync(false);
        Self {
            root,
            keychain,
            procs,
            store,
        }
    }

    fn saved(&self, id: &str) -> Option<Vec<u8>> {
        chunked::read(&Plain(self.keychain.as_ref()), SERVICE, id)
            .ok()
            .flatten()
            .and_then(|v| STANDARD.decode(v).ok())
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn fake_login(user: &str, workspace: &str, refresh: &str) -> Vec<u8> {
    let filler: String = "FAKE-pad-".chars().cycle().take(4000).collect();
    let id = jwt::fake(&json!({
        "sub": user,
        "fake_padding": filler,
        "https://api.openai.com/auth": {
            "chatgpt_account_id": workspace,
            "chatgpt_user_id": user,
            "chatgpt_plan_type": "plus"
        }
    }));
    let access = jwt::fake(&json!({"exp": FUTURE}));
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

fn save(keychain: &FakeKeychain, id: &str, bytes: &[u8]) {
    chunked::write(&Plain(keychain), SERVICE, id, &STANDARD.encode(bytes)).unwrap();
}

#[test]
fn lanes_use_sibling_home_under_delegate_lock() {
    let rig = Rig::new(
        "sibling",
        FakeProcs::new().answer(super::store_long_tests::PS, ""),
    );
    let delegate_dir = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    let expected_lane = rig.root.join("state/codex-lanes/acct-b");

    let LaneStart::Private(lease) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert_eq!(lease.home(), expected_lane.as_path());
    assert_ne!(lease.home(), delegate_dir.as_path());
    assert!(expected_lane.join("auth.json").is_file());
    assert!(!delegate_dir.join("auth.json").exists());
    assert!(matches!(
        try_gate(&delegate_dir, Tool::Codex, true),
        Err(fs::TryLockError::WouldBlock)
    ));
    assert!(rig
        .store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .is_none());
    rig.store.end_turn(lease).unwrap();
    assert!(try_gate(&delegate_dir, Tool::Codex, true).is_ok());
}

#[test]
fn delegate_process_blocks_lane_and_lane_process_blocks_delegate() {
    let rig = Rig::new(
        "both-checked",
        FakeProcs::new().answer(super::store_long_tests::PS, ""),
    );
    let delegate_dir = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    let lane_dir = rig.root.join("state/codex-lanes/acct-b");
    fs::create_dir_all(&lane_dir).unwrap();

    rig.procs.set_env_seen(EnvSeen {
        held: vec![Holder {
            pid: 101,
            command: "codex exec hi".into(),
            value: delegate_dir.to_string_lossy().into_owned(),
        }],
        unread: Vec::new(),
    });
    assert_eq!(
        rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap_err(),
        LaneError::Busy
    );

    rig.procs.set_env_seen(EnvSeen {
        held: vec![Holder {
            pid: 102,
            command: "codex exec resume s1 hi".into(),
            value: lane_dir.to_string_lossy().into_owned(),
        }],
        unread: Vec::new(),
    });
    assert!(rig
        .store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .is_none());
}

#[test]
fn leftover_in_delegate_is_saved_and_removed_before_lane_starts() {
    let rig = Rig::new(
        "leftover-del",
        FakeProcs::new().answer(super::store_long_tests::PS, ""),
    );
    let delegate_dir = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    rig.store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .unwrap();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-del-renewed");
    fs::write(delegate_dir.join("auth.json"), &renewed).unwrap();

    let LaneStart::Private(lease) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!delegate_dir.join("auth.json").exists());
    assert_eq!(fs::read(lease.home().join("auth.json")).unwrap(), renewed);
    rig.store.end_turn(lease).unwrap();
}

#[test]
fn leftover_in_lane_is_saved_and_removed_before_delegate_starts() {
    let rig = Rig::new(
        "leftover-lane",
        FakeProcs::new().answer(super::store_long_tests::PS, ""),
    );
    let delegate_dir = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    let lane_dir = rig.root.join("state/codex-lanes/acct-b");
    let LaneStart::Private(lease) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert_eq!(lease.home(), lane_dir.as_path());
    let renewed = fake_login("u-spare", "ws-2", "rt-b-lane-renewed");
    fs::write(lane_dir.join("auth.json"), &renewed).unwrap();
    drop(lease);

    rig.store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .unwrap();
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!lane_dir.join("auth.json").exists());
    assert_eq!(fs::read(delegate_dir.join("auth.json")).unwrap(), renewed);
    rig.store.finish_delegate("u-spare:ws-2", "acct-b").unwrap();
}

#[test]
fn sweep_switch_and_forget_cover_both_homes_without_double_locking() {
    let rig = Rig::new(
        "both-sweep",
        FakeProcs::new().answer(super::store_long_tests::PS, ""),
    );
    let delegate_dir = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    let lane_dir = rig.root.join("state/codex-lanes/acct-b");

    let LaneStart::Private(lease) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let lane_renewed = fake_login("u-spare", "ws-2", "rt-b-s1");
    fs::write(lease.home().join("auth.json"), &lane_renewed).unwrap();
    drop(lease);
    rig.store.sync(true);
    assert!(!lane_dir.join("auth.json").exists());
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(lane_renewed.as_slice())
    );

    fs::create_dir_all(&delegate_dir).unwrap();
    fs::create_dir_all(&lane_dir).unwrap();
    fs::write(delegate_dir.join("login.id"), b"u-spare:ws-2").unwrap();
    fs::write(delegate_dir.join("auth.json"), &lane_renewed).unwrap();
    fs::write(lane_dir.join("login.id"), b"u-spare:ws-2").unwrap();
    fs::write(lane_dir.join("auth.json"), &lane_renewed).unwrap();
    rig.store
        .switch_for("u-spare:ws-2", &crate::providers::SwitchWhy::USER)
        .unwrap();
    assert!(!delegate_dir.join("auth.json").exists());
    assert!(!lane_dir.join("auth.json").exists());

    fs::write(delegate_dir.join("login.id"), b"u-third:ws-3").unwrap();
    fs::write(delegate_dir.join("auth.json"), b"old-del").unwrap();
    fs::write(lane_dir.join("login.id"), b"u-third:ws-3").unwrap();
    fs::write(lane_dir.join("auth.json"), b"old-lane").unwrap();
    rig.store.remove("u-third:ws-3").unwrap();
    assert!(!delegate_dir.join("auth.json").exists());
    assert!(!lane_dir.join("auth.json").exists());
}
