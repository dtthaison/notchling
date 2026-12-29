use super::store::delegate;
use super::store::lane::{
    record_turn, session_account, set_session_account, LaneEnded, LaneError, LaneStart, RECORD_DOC,
};
use super::store::SERVICE;
use super::store_tests::{Rig, FUTURE};
use crate::accounts::chunked::{self, Plain};
use crate::accounts::jwt;
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::organizations::{Kind, Organizations};
use crate::providers::AccountProvider;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

const SHARED_LINKS: [&str; 4] = ["sessions", "prompts", "skills", "AGENTS.md"];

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

fn save_login(rig: &Rig, id: &str, login: &[u8]) {
    chunked::write(
        &Plain(rig.keychain.as_ref()),
        SERVICE,
        id,
        &STANDARD.encode(login),
    )
    .unwrap();
}

fn read_saved(rig: &Rig, id: &str) -> Option<Vec<u8>> {
    chunked::read(&Plain(rig.keychain.as_ref()), SERVICE, id)
        .ok()
        .flatten()
        .and_then(|v| STANDARD.decode(v).ok())
}

fn setup(tag: &str) -> (Rig, Vec<u8>, Vec<u8>) {
    let rig = Rig::new(
        tag,
        FakeProcs::new().answer(super::store_long_tests::PS, ""),
        FakeApps::new(),
    );
    let shared = rig.root.join("codex");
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
    let active = fake_login("u-active", "ws-1", "rt-a1", 4000);
    let spare = fake_login("u-spare", "ws-2", "rt-b1", 4000);
    rig.live(&active);
    save_login(&rig, "u-active:ws-1", &active);
    save_login(&rig, "u-spare:ws-2", &spare);
    rig.store.sync(false);
    (rig, active, spare)
}

fn set_org_shadow(data_dir: &Path, active_id: &str, spare_id: &str, same: bool) {
    let orgs = Organizations::new(data_dir);
    let spare_org = if same { "personal" } else { "work" };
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
        doc.shadow
            .accounts
            .insert(Kind::Codex.shadow_key(active_id), "personal".into());
        doc.shadow
            .accounts
            .insert(Kind::Codex.shadow_key(spare_id), spare_org.into());
        Ok(())
    })
    .unwrap();
}

#[cfg(unix)]
#[test]
fn last_turn_removes_shared_symlinks() {
    let (rig, _, _) = setup("r2-end-unlinks");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    assert_eq!(
        rig.store.end_turn(t1).unwrap(),
        LaneEnded::StillInUse { remaining: 1 }
    );
    assert!(fs::symlink_metadata(home.join("sessions"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        rig.store.end_turn(t2).unwrap(),
        LaneEnded::Cleaned { renewed: false }
    );
    for name in SHARED_LINKS {
        assert!(
            fs::symlink_metadata(home.join(name)).is_err(),
            "{name} symlink should be removed after last turn"
        );
    }
    assert!(rig.root.join("codex/AGENTS.md").exists());
    assert!(rig.root.join("codex/sessions").is_dir());
}

#[cfg(unix)]
#[test]
fn prepare_delegate_removes_stale_symlinks_without_touching_real_dirs() {
    let (rig, _, _) = setup("r2-delegate-unlinks");
    let shared = rig.root.join("codex");
    fs::write(shared.join("sessions/keep.jsonl"), b"shared").unwrap();
    let home = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    fs::create_dir_all(&home).unwrap();
    for name in ["sessions", "prompts", "AGENTS.md"] {
        std::os::unix::fs::symlink(shared.join(name), home.join(name)).unwrap();
    }
    fs::create_dir_all(home.join("skills")).unwrap();
    fs::write(home.join("skills/local.md"), b"keep").unwrap();

    rig.store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .unwrap();

    for name in ["sessions", "prompts", "AGENTS.md"] {
        assert!(
            fs::symlink_metadata(home.join(name)).is_err(),
            "{name} symlink should be removed before delegate run"
        );
    }
    assert_eq!(
        fs::read(shared.join("sessions/keep.jsonl")).unwrap(),
        b"shared"
    );
    assert_eq!(
        fs::read(shared.join("AGENTS.md")).unwrap(),
        b"shared instructions"
    );
    assert_eq!(fs::read(home.join("skills/local.md")).unwrap(), b"keep");
    rig.store.finish_delegate("u-spare:ws-2", "acct-b").unwrap();
}

#[cfg(unix)]
#[test]
fn missing_shared_sessions_is_created_before_linking() {
    let (rig, _, _) = setup("r2-create-shared-sessions");
    let shared_sessions = rig.root.join("codex/sessions");
    fs::remove_dir_all(&shared_sessions).unwrap();
    assert!(!shared_sessions.exists());

    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert!(t1.shared_sessions());
    assert!(t1.blocked_links().is_empty());
    assert!(shared_sessions.is_dir());
    let link = t1.home().join("sessions");
    assert!(fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), shared_sessions);
    fs::create_dir_all(link.join("2026/12/29")).unwrap();
    assert!(shared_sessions.join("2026/12/29").is_dir());
    rig.store.end_turn(t1).unwrap();
}

#[test]
fn dropped_lease_is_finished_by_sweep_once_unused() {
    let (rig, _, _) = setup("r2-drop-sweep");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-dropped", 4000);
    fs::write(home.join("auth.json"), &renewed).unwrap();
    drop(t1);

    rig.procs.set_env_values(&[home.to_str().unwrap()]);
    rig.store.sync(true);
    assert!(
        home.join("auth.json").exists(),
        "still in use so sweep keeps seat"
    );

    rig.procs.set_env_values(&[]);
    rig.store.sync(true);
    assert!(
        !home.join("auth.json").exists(),
        "unused abandoned lane should be cleaned by sweep"
    );
    assert_eq!(
        read_saved(&rig, "u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    rig.store.switch_to("u-spare:ws-2").unwrap();
}

#[test]
fn dropped_first_lease_lets_second_end_turn_clean_up() {
    let (rig, _, _) = setup("r2-drop-first");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    drop(t1);
    assert_eq!(
        rig.store.end_turn(t2).unwrap(),
        LaneEnded::Cleaned { renewed: false }
    );
    assert!(!home.join("auth.json").exists());
}

#[test]
fn begin_turn_checks_live_auth_before_returning_shared() {
    let (rig, _, spare) = setup("r2-live-auth");
    rig.live(&spare);
    assert_eq!(
        rig.store.begin_turn("u-active:ws-1", "acct-a").unwrap_err(),
        LaneError::Busy
    );
    fs::remove_file(rig.auth()).unwrap();
    assert_eq!(
        rig.store.begin_turn("u-active:ws-1", "acct-a").unwrap_err(),
        LaneError::Busy
    );
}

#[cfg(unix)]
#[test]
fn unlink_failure_for_other_org_returns_files() {
    use std::os::unix::fs::PermissionsExt;
    struct RestoreMode<'a>(&'a Path);
    impl Drop for RestoreMode<'_> {
        fn drop(&mut self) {
            let _ = fs::set_permissions(self.0, fs::Permissions::from_mode(0o700));
        }
    }

    // SAFETY: geteuid has no preconditions.
    if unsafe { libc::geteuid() == 0 } {
        return;
    }
    let (rig, _, _) = setup("r2-unlink-fail");
    set_org_shadow(&rig.root, "u-active:ws-1", "u-spare:ws-2", false);
    let gate_home = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    fs::write(gate_home.join("delegate-codex.lock"), b"").unwrap();
    let home = super::store::lane::home(&rig.root.join("state"), "acct-b").unwrap();
    fs::create_dir_all(&home).unwrap();
    let link = home.join("sessions");
    std::os::unix::fs::symlink(rig.root.join("codex/sessions"), &link).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();
    let _restore = RestoreMode(&home);

    let err = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap_err();
    assert_eq!(err, LaneError::Files);
    assert!(fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(!home.join("auth.json").exists());
}

#[test]
fn begin_turn_times_out_with_busy_when_op_lock_is_held() {
    let (rig, _, _) = setup("r2-begin-timeout");
    let guard = rig.store.lock_op();
    let started = Instant::now();
    let err = rig
        .store
        .begin_turn_with_wait("u-spare:ws-2", "acct-b", true, Duration::from_millis(50))
        .unwrap_err();
    assert_eq!(err, LaneError::StoreBusy);
    assert!(started.elapsed() < Duration::from_secs(10));
    drop(guard);
}

#[test]
fn end_turn_defers_to_sweep_when_op_lock_is_held_and_keeps_renewed_login() {
    let (rig, _, _) = setup("r2-end-defer");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-deferred", 4000);
    fs::write(home.join("auth.json"), &renewed).unwrap();

    let guard = rig.store.lock_op();
    let ended = rig
        .store
        .end_turn_with_wait(t1, Duration::from_millis(50))
        .unwrap();
    assert_eq!(ended, LaneEnded::Deferred);
    assert!(home.join("auth.json").exists());
    drop(guard);

    rig.store.sync(true);
    assert!(!home.join("auth.json").exists());
    assert_eq!(
        read_saved(&rig, "u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
}

#[test]
fn end_turn_with_another_live_lease_does_not_wait_for_op_lock() {
    let (rig, _, _) = setup("r2-end-still-in-use-fast");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let guard = rig.store.lock_op();
    let ended = rig.store.end_turn_with_wait(t1, Duration::ZERO).unwrap();
    assert_eq!(ended, LaneEnded::StillInUse { remaining: 1 });
    drop(guard);
    assert_eq!(
        rig.store.end_turn(t2).unwrap(),
        LaneEnded::Cleaned { renewed: false }
    );
}

#[test]
fn end_turn_returns_deferred_when_seat_is_still_used() {
    let (rig, _, _) = setup("r2-left-for-sweep");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = t1.home().to_path_buf();
    let original = read_saved(&rig, "u-spare:ws-2").unwrap();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-mcp", 4000);
    fs::write(home.join("auth.json"), &renewed).unwrap();
    rig.procs.set_env_values(&[home.to_str().unwrap()]);

    assert_eq!(rig.store.end_turn(t1).unwrap(), LaneEnded::Deferred);
    assert_eq!(
        read_saved(&rig, "u-spare:ws-2").as_deref(),
        Some(original.as_slice())
    );
    assert!(home.join("auth.json").exists());

    rig.procs.set_env_values(&[]);
    rig.store.sync(true);
    assert_eq!(
        read_saved(&rig, "u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[test]
fn lane_processes_are_excluded_from_switch_move_checks() {
    let (rig, _, _) = setup("r2-lane-procs");
    let spare_c = fake_login("u-third", "ws-3", "rt-c1", 4000);
    save_login(&rig, "u-third:ws-3", &spare_c);
    let ps =
        "  101 05:00 /usr/local/bin/codex exec one\n  102 05:00 /usr/local/bin/codex exec two\n";
    rig.procs.set_answer(super::store_long_tests::PS, ps);
    rig.procs.set_start(101, 1001);
    rig.procs.set_start(102, 1002);

    let LaneStart::Private(tb1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane for b1");
    };
    let LaneStart::Private(tb2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane for b2");
    };
    assert!(rig.store.note_lane_child(&tb1, 101, 1001));
    assert!(rig.store.note_lane_child(&tb2, 102, 1002));

    rig.store.switch_to("u-third:ws-3").unwrap();
    let LaneStart::Private(ta) = rig.store.begin_turn("u-active:ws-1", "acct-a").unwrap() else {
        panic!("expected private lane for a while only b's lane procs run");
    };
    rig.store.end_turn(ta).unwrap();
    rig.store.end_turn(tb1).unwrap();
    rig.store.end_turn(tb2).unwrap();

    rig.procs.set_answer(
        super::store_long_tests::PS,
        "  103 05:00 /usr/local/bin/codex exec stray\n",
    );
    rig.procs.set_start(103, 1003);
    rig.store.switch_to("u-active:ws-1").unwrap();
    let LaneStart::Private(tb3) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane for b");
    };
    assert!(rig.store.note_lane_child(&tb3, 104, 1004));
    rig.procs.set_answer(
        super::store_long_tests::PS,
        "  103 05:00 /usr/local/bin/codex exec stray\n  104 05:00 /usr/local/bin/codex exec lane\n",
    );
    rig.procs.set_start(104, 1004);
    rig.store.switch_to("u-third:ws-3").unwrap();
    assert_eq!(
        rig.store.begin_turn("u-active:ws-1", "acct-a").unwrap_err(),
        LaneError::Busy
    );
    rig.store.end_turn(tb3).unwrap();
}

#[test]
fn lane_record_concurrent_writers_do_not_drop_entries() {
    let rig = Rig::new("r2-record-concurrent", FakeProcs::new(), FakeApps::new());
    let data = rig.root.join("data");
    let count = 16usize;
    std::thread::scope(|scope| {
        for i in 0..count {
            let dir = &data;
            scope.spawn(move || {
                let session = format!("s-{i}");
                set_session_account(dir, &session, "acct-b").unwrap();
                record_turn(dir, &session, "acct-b").unwrap();
            });
        }
    });
    for i in 0..count {
        assert_eq!(
            session_account(&data, &format!("s-{i}"))
                .unwrap()
                .as_deref(),
            Some("acct-b"),
            "missing s-{i}"
        );
    }
    assert!(crate::store::doc(&data, RECORD_DOC).unwrap().is_some());
}

#[test]
fn removing_account_keeps_its_lane_record_entries() {
    let (rig, _, _) = setup("r2-remove-keeps-record");
    set_session_account(&rig.root, "s-b", "u-spare:ws-2").unwrap();
    set_session_account(&rig.root, "s-c", "u-third:ws-3").unwrap();
    rig.store.remove("u-spare:ws-2").unwrap();
    assert_eq!(
        session_account(&rig.root, "s-b").unwrap().as_deref(),
        Some("u-spare:ws-2")
    );
    assert_eq!(
        session_account(&rig.root, "s-c").unwrap().as_deref(),
        Some("u-third:ws-3")
    );
}
