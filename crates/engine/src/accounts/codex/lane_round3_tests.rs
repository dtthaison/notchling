use super::store::delegate;
use super::store::lane::{
    drop_account_sessions, drop_session_account, record_turn, remove_shared_links, session_account,
    set_session_account, LaneEnded, LaneError, LaneStart, DAMAGED_DOC, RECORD_DOC,
};
use super::store::{CodexDeps, CodexPaths, CodexStore, SERVICE};
use super::store_tests::{FUTURE, NOW};
use crate::accounts::chunked::{self, Plain};
use crate::accounts::generic_password::{FakeKeychain, Keychain, KeychainError};
use crate::accounts::jwt;
use crate::accounts::procs::{FakeApps, FakeProcs, ProcCall};
use crate::organizations::{Kind, Organizations};
use crate::providers::{AccountProvider, AddProgress, FakeHttp};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type WriteHook = Box<dyn Fn() + Send>;

struct HookKeychain {
    inner: Arc<FakeKeychain>,
    on_write: Mutex<Option<WriteHook>>,
}

impl HookKeychain {
    fn new(inner: Arc<FakeKeychain>) -> Self {
        Self {
            inner,
            on_write: Mutex::new(None),
        }
    }

    fn on_next_write(&self, f: impl Fn() + Send + 'static) {
        *self.on_write.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    }
}

impl Keychain for HookKeychain {
    fn read(&self, service: &str, account: &str) -> Option<String> {
        self.inner.read(service, account)
    }

    fn read_checked(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
        self.inner.read_checked(service, account)
    }

    fn write(&self, service: &str, account: &str, value: &str) -> Result<(), KeychainError> {
        let res = self.inner.write(service, account, value);
        let hook = self
            .on_write
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(f) = hook {
            f();
        }
        res
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError> {
        self.inner.delete(service, account)
    }
}

struct Rig {
    root: PathBuf,
    raw_keychain: Arc<FakeKeychain>,
    keychain: Arc<HookKeychain>,
    procs: Arc<FakeProcs>,
    store: CodexStore,
}

impl Rig {
    fn new(tag: &str) -> Self {
        Self::with_procs(
            tag,
            FakeProcs::new().answer(super::store_long_tests::PS, ""),
        )
    }

    fn with_procs(tag: &str, procs: FakeProcs) -> Self {
        let root = std::env::temp_dir().join(format!("nl-codex-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let shared = root.join("codex");
        for name in ["sessions", "prompts", "skills"] {
            fs::create_dir_all(shared.join(name)).unwrap();
        }
        fs::write(shared.join("AGENTS.md"), b"shared instructions").unwrap();
        fs::write(
            shared.join("config.toml"),
            b"cli_auth_credentials_store = \"keyring\"\n",
        )
        .unwrap();
        fs::write(shared.join("models_cache.json"), b"{\"models\":[]}").unwrap();
        let raw_keychain = Arc::new(FakeKeychain::new());
        let keychain = Arc::new(HookKeychain::new(raw_keychain.clone()));
        let procs = Arc::new(procs);
        let store = CodexStore::new(
            CodexDeps {
                keychain: keychain.clone(),
                http: Arc::new(FakeHttp::new()),
                procs: procs.clone(),
                apps: Arc::new(FakeApps::new()),
                clock: Arc::new(|| NOW),
            },
            CodexPaths {
                home: shared,
                state_dir: root.join("state"),
                data_dir: root.clone(),
            },
        );
        let rig = Self {
            root,
            raw_keychain,
            keychain,
            procs,
            store,
        };
        let active = fake_login("u-active", "ws-1", "rt-a1", 4000);
        let spare = fake_login("u-spare", "ws-2", "rt-b1", 4000);
        rig.live(&active);
        rig.save("u-active:ws-1", &active);
        rig.save("u-spare:ws-2", &spare);
        rig.store.sync(false);
        rig
    }

    fn auth(&self) -> PathBuf {
        self.root.join("codex/auth.json")
    }

    fn live(&self, login: &[u8]) {
        fs::write(self.auth(), login).unwrap();
    }

    fn save(&self, id: &str, login: &[u8]) {
        chunked::write(
            &Plain(self.raw_keychain.as_ref()),
            SERVICE,
            id,
            &STANDARD.encode(login),
        )
        .unwrap();
    }

    fn saved(&self, id: &str) -> Option<Vec<u8>> {
        chunked::read(&Plain(self.raw_keychain.as_ref()), SERVICE, id)
            .ok()
            .flatten()
            .and_then(|v| STANDARD.decode(v).ok())
    }
}

fn fake_login(user: &str, workspace: &str, refresh: &str, size: usize) -> Vec<u8> {
    let filler: String = "FAKE-pad-".chars().cycle().take(size).collect();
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

fn set_org_members(data_dir: &Path, entries: &[(&str, &str)]) {
    let orgs = Organizations::new(data_dir);
    orgs.edit(|doc| {
        if !doc.organizations.iter().any(|o| o.id == "work") {
            doc.organizations.push(crate::organizations::Organization {
                id: "work".into(),
                name: "Work".into(),
                github_owner: None,
                color: "blue".into(),
                folders: Vec::new(),
                order: None,
                machines: None,
                github_app: None,
                extra: serde_json::Map::new(),
            });
        }
        for (id, org) in entries {
            doc.shadow
                .accounts
                .insert(Kind::Codex.shadow_key(id), (*org).into());
        }
        Ok(())
    })
    .unwrap();
}

#[cfg(unix)]
fn is_root() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[test]
fn end_turn_reads_login_after_checking_seat_used() {
    let rig = Rig::new("r3-read-after-used");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-raced", 4000);
    let auth = home.join("auth.json");
    let renewed_copy = renewed.clone();
    rig.procs.after_env_seen(move || {
        fs::write(&auth, &renewed_copy).unwrap();
    });

    assert_eq!(
        rig.store.end_turn(t1).unwrap(),
        LaneEnded::Cleaned { renewed: true }
    );
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[test]
fn end_turn_keeps_login_changed_between_read_and_remove() {
    let rig = Rig::new("r3-end-changed");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let renewed1 = fake_login("u-spare", "ws-2", "rt-b-1", 4000);
    let renewed2 = fake_login("u-spare", "ws-2", "rt-b-2", 4000);
    let auth = home.join("auth.json");
    fs::write(&auth, &renewed1).unwrap();
    let renewed2_copy = renewed2.clone();
    rig.keychain.on_next_write(move || {
        fs::write(&auth, &renewed2_copy).unwrap();
    });

    assert_eq!(rig.store.end_turn(t1).unwrap(), LaneEnded::Deferred);
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), renewed2);
    assert!(home.join("delegate.run").exists());

    rig.store.sync(true);
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed2.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[test]
fn recover_seat_keeps_login_changed_between_read_and_remove() {
    let rig = Rig::new("r3-recover-changed");
    rig.store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .unwrap();
    let home = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    let renewed1 = fake_login("u-spare", "ws-2", "rt-b-r1", 4000);
    let renewed2 = fake_login("u-spare", "ws-2", "rt-b-r2", 4000);
    let auth = home.join("auth.json");
    fs::write(&auth, &renewed1).unwrap();
    let renewed2_copy = renewed2.clone();
    rig.keychain.on_next_write(move || {
        fs::write(&auth, &renewed2_copy).unwrap();
    });

    rig.store.sync(true);
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), renewed2);

    rig.store.sync(true);
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed2.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[test]
fn finish_delegate_keeps_login_changed_between_read_and_remove() {
    let rig = Rig::new("r3-finish-changed");
    rig.store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .unwrap();
    let home = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    let renewed1 = fake_login("u-spare", "ws-2", "rt-b-f1", 4000);
    let renewed2 = fake_login("u-spare", "ws-2", "rt-b-f2", 4000);
    let auth = home.join("auth.json");
    fs::write(&auth, &renewed1).unwrap();
    let renewed2_copy = renewed2.clone();
    rig.keychain.on_next_write(move || {
        fs::write(&auth, &renewed2_copy).unwrap();
    });

    rig.store.finish_delegate("u-spare:ws-2", "acct-b").unwrap();
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), renewed2);

    rig.store.sync(true);
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed2.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[test]
fn end_turn_while_used_defers_and_allows_next_turn_to_join() {
    let rig = Rig::new("r3-defer-rejoin");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let original = rig.saved("u-spare:ws-2").unwrap();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-rejoin", 4000);
    fs::write(home.join("auth.json"), &renewed).unwrap();
    rig.procs.set_env_values(&[home.to_str().unwrap()]);

    assert_eq!(rig.store.end_turn(t1).unwrap(), LaneEnded::Deferred);
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(original.as_slice())
    );
    assert!(home.join("auth.json").exists());

    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("next turn should join deferred lane instead of returning Busy");
    };
    assert_eq!(t2.home(), home);

    rig.procs.set_env_values(&[]);
    assert_eq!(
        rig.store.end_turn(t2).unwrap(),
        LaneEnded::Cleaned { renewed: true }
    );
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[test]
fn sessions_stay_private_when_any_saved_account_is_in_another_org() {
    let rig = Rig::new("r3-all-orgs");
    let third = fake_login("u-third", "ws-3", "rt-c1", 4000);
    rig.save("u-third:ws-3", &third);
    rig.store.switch_to("u-third:ws-3").unwrap();
    rig.store.switch_to("u-active:ws-1").unwrap();

    set_org_members(
        &rig.root,
        &[
            ("u-active:ws-1", "personal"),
            ("u-spare:ws-2", "personal"),
            ("u-third:ws-3", "work"),
        ],
    );
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert!(!t1.shared_sessions());
    let home = t1.home().to_path_buf();
    assert!(home.join("sessions").is_dir());
    assert!(!fs::symlink_metadata(home.join("sessions"))
        .unwrap()
        .file_type()
        .is_symlink());
    for name in ["prompts", "skills", "AGENTS.md"] {
        assert!(fs::symlink_metadata(home.join(name)).is_err());
    }
    rig.store.end_turn(t1).unwrap();

    set_org_members(&rig.root, &[("u-third:ws-3", "personal")]);
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert!(t2.shared_sessions());
    rig.store.end_turn(t2).unwrap();
}

#[test]
fn switch_sweeps_abandoned_lane_before_holding_seat() {
    let rig = Rig::new("r3-switch-sweeps");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-switch", 4000);
    fs::write(home.join("auth.json"), &renewed).unwrap();
    let guard = rig.store.lock_op();
    assert_eq!(
        rig.store
            .end_turn_with_wait(t1, Duration::from_millis(20))
            .unwrap(),
        LaneEnded::Deferred
    );
    drop(guard);

    rig.procs.set_env_values(&[home.to_str().unwrap()]);
    assert!(rig.store.switch_to("u-spare:ws-2").unwrap_err().is_busy());

    rig.procs.set_env_values(&[]);
    rig.store.switch_to("u-spare:ws-2").unwrap();
    assert_eq!(fs::read(rig.auth()).unwrap(), renewed);
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[test]
fn damaged_lane_record_moves_aside_and_newer_version_stays_refused() {
    let rig = Rig::new("r3-record-recover");
    let data = rig.root.join("data");

    crate::store::put_doc(&data, RECORD_DOC, "{broken-write").unwrap();
    assert_eq!(session_account(&data, "s1").unwrap_err(), LaneError::Files);
    set_session_account(&data, "s1", "acct-b").unwrap();
    assert_eq!(
        session_account(&data, "s1").unwrap().as_deref(),
        Some("acct-b")
    );
    assert_eq!(
        crate::store::doc(&data, DAMAGED_DOC).unwrap().as_deref(),
        Some("{broken-write")
    );
    let parsed: serde_json::Value =
        serde_json::from_str(&crate::store::doc(&data, RECORD_DOC).unwrap().unwrap()).unwrap();
    assert_eq!(parsed["sessions"][0]["session"], "s1");

    crate::store::put_doc(&data, RECORD_DOC, "{broken-drop-session").unwrap();
    assert_eq!(session_account(&data, "s1").unwrap_err(), LaneError::Files);
    drop_session_account(&data, "s1").unwrap();
    assert_eq!(session_account(&data, "s1").unwrap(), None);
    assert_eq!(
        crate::store::doc(&data, DAMAGED_DOC).unwrap().as_deref(),
        Some("{broken-drop-session")
    );
    let empty1: serde_json::Value =
        serde_json::from_str(&crate::store::doc(&data, RECORD_DOC).unwrap().unwrap()).unwrap();
    assert_eq!(empty1["sessions"], json!([]));

    crate::store::put_doc(&data, RECORD_DOC, "{broken-drop-account").unwrap();
    drop_account_sessions(&data, "acct-b").unwrap();
    assert_eq!(session_account(&data, "s1").unwrap(), None);
    assert_eq!(
        crate::store::doc(&data, DAMAGED_DOC).unwrap().as_deref(),
        Some("{broken-drop-account")
    );
    let empty2: serde_json::Value =
        serde_json::from_str(&crate::store::doc(&data, RECORD_DOC).unwrap().unwrap()).unwrap();
    assert_eq!(empty2["sessions"], json!([]));

    let newer = r#"{"version":2,"sessions":[{"session":"s9","account":"acct-b","turns":[]}]}"#;
    crate::store::put_doc(&data, RECORD_DOC, newer).unwrap();
    assert_eq!(session_account(&data, "s9").unwrap_err(), LaneError::Files);
    assert_eq!(
        set_session_account(&data, "s2", "acct-b").unwrap_err(),
        LaneError::Files
    );
    assert_eq!(
        record_turn(&data, "s2", "acct-b").unwrap_err(),
        LaneError::Files
    );
    assert_eq!(
        drop_session_account(&data, "s9").unwrap_err(),
        LaneError::Files
    );
    assert_eq!(
        drop_account_sessions(&data, "acct-b").unwrap_err(),
        LaneError::Files
    );
    assert_eq!(
        crate::store::doc(&data, RECORD_DOC).unwrap().as_deref(),
        Some(newer)
    );
    assert_eq!(
        crate::store::doc(&data, DAMAGED_DOC).unwrap().as_deref(),
        Some("{broken-drop-account")
    );
}

#[cfg(unix)]
#[test]
fn remove_shared_links_removes_only_links_into_shared_home() {
    use std::os::unix::fs::PermissionsExt;
    struct RestoreMode<'a>(&'a Path);
    impl Drop for RestoreMode<'_> {
        fn drop(&mut self) {
            let _ = fs::set_permissions(self.0, fs::Permissions::from_mode(0o700));
        }
    }

    let rig = Rig::new("r3-remove-links");
    let shared = rig.root.join("codex");
    let home = rig.root.join("seat");
    let elsewhere = rig.root.join("elsewhere");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(elsewhere.join("sessions")).unwrap();
    fs::remove_file(shared.join("AGENTS.md")).unwrap();

    std::os::unix::fs::symlink(shared.join("sessions"), home.join("sessions")).unwrap();
    std::os::unix::fs::symlink(shared.join("AGENTS.md"), home.join("AGENTS.md")).unwrap();
    std::os::unix::fs::symlink(elsewhere.join("sessions"), home.join("prompts")).unwrap();
    std::os::unix::fs::symlink(shared.join("../elsewhere/sessions"), home.join("skills")).unwrap();

    remove_shared_links(&home, &shared).unwrap();
    assert!(fs::symlink_metadata(home.join("sessions")).is_err());
    assert!(fs::symlink_metadata(home.join("AGENTS.md")).is_err());
    assert!(fs::symlink_metadata(home.join("prompts"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_link(home.join("prompts")).unwrap(),
        elsewhere.join("sessions")
    );
    assert!(fs::symlink_metadata(home.join("skills"))
        .unwrap()
        .file_type()
        .is_symlink());

    let relative_shared = PathBuf::from("../codex/sessions");
    std::os::unix::fs::symlink(&relative_shared, home.join("sessions")).unwrap();
    remove_shared_links(&home, &shared).unwrap();
    assert!(fs::symlink_metadata(home.join("sessions")).is_err());

    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let lane_home = t1.home().to_path_buf();
    rig.store.end_turn(t1).unwrap();
    std::os::unix::fs::symlink(elsewhere.join("sessions"), lane_home.join("prompts")).unwrap();
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert!(t2.blocked_links().contains(&"prompts".to_owned()));
    assert_eq!(
        fs::read_link(lane_home.join("prompts")).unwrap(),
        elsewhere.join("sessions")
    );
    rig.store.end_turn(t2).unwrap();
    assert!(fs::symlink_metadata(lane_home.join("prompts"))
        .unwrap()
        .file_type()
        .is_symlink());

    if !is_root() {
        let locked = rig.root.join("locked-seat");
        fs::create_dir_all(&locked).unwrap();
        let link = locked.join("sessions");
        std::os::unix::fs::symlink(shared.join("sessions"), &link).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
        let _restore = RestoreMode(&locked);
        assert_eq!(
            remove_shared_links(&locked, &shared).unwrap_err(),
            LaneError::Files
        );
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
    }
}

#[test]
fn lane_process_is_excluded_from_noted_procs_after_lane_ends() {
    let rig = Rig::new("r3-noted-procs");
    let third = fake_login("u-third", "ws-3", "rt-c1", 4000);
    rig.save("u-third:ws-3", &third);
    rig.procs.set_answer(
        super::store_long_tests::PS,
        "  101 05:00 /usr/local/bin/codex exec lane\n",
    );
    rig.procs.set_start(101, 1001);

    let LaneStart::Private(tb) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane for b");
    };
    assert!(rig.store.note_lane_child(&tb, 101, 1001));
    rig.store.switch_to("u-third:ws-3").unwrap();
    rig.store.end_turn(tb).unwrap();

    let LaneStart::Private(ta) = rig.store.begin_turn("u-active:ws-1", "acct-a").unwrap() else {
        panic!("expected private lane for a once noted_procs excluded lane child");
    };
    rig.store.end_turn(ta).unwrap();
}

#[test]
fn lane_process_is_excluded_during_prepare_before_child_was_noted_at_switch() {
    let rig = Rig::new("r3-prepare-exclude");
    let third = fake_login("u-third", "ws-3", "rt-c1", 4000);
    rig.save("u-third:ws-3", &third);
    rig.procs.set_answer(
        super::store_long_tests::PS,
        "  101 05:00 /usr/local/bin/codex exec lane\n",
    );
    rig.procs.set_start(101, 1001);

    rig.store.switch_to("u-third:ws-3").unwrap();
    let LaneStart::Private(tb) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane for b");
    };
    assert!(rig.store.note_lane_child(&tb, 101, 1001));

    let LaneStart::Private(ta) = rig.store.begin_turn("u-active:ws-1", "acct-a").unwrap() else {
        panic!("expected private lane for a while lane child is registered");
    };
    rig.store.end_turn(ta).unwrap();
    rig.store.end_turn(tb).unwrap();
}

fn rig_with_codex(tag: &str) -> Rig {
    let root = std::env::temp_dir().join(format!("nl-codex-{tag}-{}", std::process::id()));
    let procs = FakeProcs::new()
        .answer(super::store_long_tests::PS, "")
        .binary("codex", &root.join("bin/codex"));
    Rig::with_procs(tag, procs)
}

fn sign_in_again(rig: &Rig, login: &[u8]) {
    rig.store.begin_add().unwrap();
    let spawn = rig
        .procs
        .calls()
        .into_iter()
        .find_map(|c| match c {
            ProcCall::SpawnLogin(s) => Some(s),
            _ => None,
        })
        .unwrap();
    let scratch = PathBuf::from(&spawn.env[0].1);
    fs::write(scratch.join("auth.json"), login).unwrap();
    rig.procs.login_state().lock().unwrap().exit = Some(0);
    assert_eq!(rig.store.poll_add(), AddProgress::Done);
}

#[test]
fn re_sign_in_during_turn_allows_switch_after_end_turn() {
    let rig = rig_with_codex("r3-resignin-end");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let fresh = fake_login("u-spare", "ws-2", "rt-b-new", 4000);
    sign_in_again(&rig, &fresh);

    assert_eq!(rig.store.end_turn(t1).unwrap_err(), LaneError::Files);
    rig.store.switch_to("u-spare:ws-2").unwrap();
    assert_eq!(fs::read(rig.auth()).unwrap(), fresh);
    assert_eq!(rig.saved("u-spare:ws-2").as_deref(), Some(fresh.as_slice()));
    assert!(!home.join("auth.json").exists());
}

#[test]
fn re_sign_in_during_deferred_turn_allows_switch_after_sweep() {
    let rig = rig_with_codex("r3-resignin-sweep");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let guard = rig.store.lock_op();
    assert_eq!(
        rig.store
            .end_turn_with_wait(t1, Duration::from_millis(20))
            .unwrap(),
        LaneEnded::Deferred
    );
    drop(guard);

    let fresh = fake_login("u-spare", "ws-2", "rt-b-sweep-new", 4000);
    sign_in_again(&rig, &fresh);

    rig.store.switch_to("u-spare:ws-2").unwrap();
    assert_eq!(fs::read(rig.auth()).unwrap(), fresh);
    assert_eq!(rig.saved("u-spare:ws-2").as_deref(), Some(fresh.as_slice()));
    assert!(!home.join("auth.json").exists());
}

#[test]
fn remove_during_turn_cleans_login_file_on_next_sweep() {
    let rig = Rig::new("r3-remove-during-turn");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    rig.store.remove("u-spare:ws-2").unwrap();

    assert_eq!(rig.store.end_turn(t1).unwrap_err(), LaneError::Files);
    rig.store.sync(true);
    assert!(!home.join("auth.json").exists());
    assert!(rig.saved("u-spare:ws-2").is_none());
}

#[test]
fn missing_auth_at_end_turn_gives_next_turn_fresh_private_home() {
    let rig = Rig::new("r3-missing-auth-end");
    let spare = rig.saved("u-spare:ws-2").unwrap();
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    fs::remove_file(t1.home().join("auth.json")).unwrap();

    assert_eq!(rig.store.end_turn(t1).unwrap_err(), LaneError::Files);
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected fresh private lane");
    };
    assert_eq!(fs::read(t2.home().join("auth.json")).unwrap(), spare);
    rig.store.end_turn(t2).unwrap();
}

#[test]
fn renewed_login_that_fails_to_save_files_is_kept_across_sweep() {
    let rig = Rig::new("r3-renewed-files-kept");
    let original = rig.saved("u-spare:ws-2").unwrap();
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-files-kept", 4000);
    fs::write(home.join("auth.json"), &renewed).unwrap();
    let blocker = home.join("login.next");
    fs::create_dir(&blocker).unwrap();

    assert_eq!(rig.store.end_turn(t1).unwrap_err(), LaneError::Files);
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), renewed);
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(original.as_slice())
    );

    rig.store.sync(true);
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), renewed);
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(original.as_slice())
    );

    fs::remove_dir(&blocker).unwrap();
    rig.store.sync(true);
    assert_eq!(
        rig.saved("u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[cfg(unix)]
#[test]
fn switch_reports_files_error_when_leftover_seat_is_not_writable() {
    use std::os::unix::fs::PermissionsExt;
    struct RestoreMode<'a>(&'a Path);
    impl Drop for RestoreMode<'_> {
        fn drop(&mut self) {
            let _ = fs::set_permissions(self.0, fs::Permissions::from_mode(0o700));
        }
    }

    if is_root() {
        return;
    }
    let rig = Rig::new("r3-recover-readonly");
    let original = rig.saved("u-spare:ws-2").unwrap();
    rig.store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .unwrap();
    let home = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    fs::write(home.join("delegate-codex.lock"), b"").unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
    let _restore = RestoreMode(&home);

    let err = rig.store.switch_to("u-spare:ws-2").unwrap_err();
    assert!(!err.is_busy(), "unexpected busy error: {}", err.message());
    assert!(
        err.message().contains("couldn't be read or removed"),
        "got: {}",
        err.message()
    );
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), original);
}
