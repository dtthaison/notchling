use super::store::delegate;
use super::store::lane::LaneEnded;
use super::store::lane::{
    bound_record, drop_session_account, force_file_auth_store, read_record, record_turn,
    session_account, set_session_account, LaneError, LaneFallback, LaneRecord, LaneStart,
    SessionLane, MAX_SESSIONS, MAX_TURNS, RECORD_DOC,
};
use super::store::SERVICE;
use super::store_tests::{Rig, FUTURE};
use crate::accounts::chunked::{self, Plain};
use crate::accounts::jwt;
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::delegate::options::Tool;
use crate::delegate::quota_switch::try_gate;
use crate::organizations::{Kind, Organizations};
use crate::providers::AccountProvider;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::json;
use std::fs;
use std::path::Path;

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
        b"cli_auth_credentials_store = \"keyring\"\n[mcp_servers.demo]\ncommand = \"node\"\n",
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

#[test]
fn active_account_uses_shared_home_without_copying() {
    let (rig, _, _) = setup("lane-active");
    let start = rig.store.begin_turn("u-active:ws-1", "acct-a").unwrap();
    match start {
        LaneStart::Shared { home } => assert_eq!(home, rig.root.join("codex")),
        other => panic!("expected shared home, got {other:?}"),
    }
    assert!(!rig.root.join("state/codex-delegates/acct-a").exists());
}

#[cfg(unix)]
#[test]
fn two_turns_on_one_account_share_home_and_last_turn_cleans_up() {
    let (rig, _, spare) = setup("lane-two-turns");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane for first turn");
    };
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane for second turn");
    };
    assert_eq!(t1.home(), t2.home());
    assert!(t1.shared_sessions());
    assert!(t1.blocked_links().is_empty());
    let home = t1.home().to_path_buf();
    assert_eq!(fs::read(home.join("auth.json")).unwrap(), spare);
    assert!(!fs::symlink_metadata(home.join("auth.json"))
        .unwrap()
        .file_type()
        .is_symlink());
    let cfg = fs::read_to_string(home.join("config.toml")).unwrap();
    assert!(cfg.contains("cli_auth_credentials_store = \"file\""));
    assert!(cfg.contains("[mcp_servers.demo]"));
    assert_eq!(
        fs::read(home.join("models_cache.json")).unwrap(),
        b"{\"models\":[]}"
    );
    let shared = rig.root.join("codex");
    for name in ["sessions", "prompts", "skills", "AGENTS.md"] {
        let link = home.join(name);
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "{name} should be a link"
        );
        assert_eq!(fs::read_link(&link).unwrap(), shared.join(name));
    }

    assert_eq!(
        rig.store.end_turn(t1).unwrap(),
        LaneEnded::StillInUse { remaining: 1 }
    );
    assert!(home.join("auth.json").exists());
    assert_eq!(
        rig.store.end_turn(t2).unwrap(),
        LaneEnded::Cleaned { renewed: false }
    );
    assert!(!home.join("auth.json").exists());
    let gate = try_gate(&home, Tool::Codex, true);
    assert!(gate.is_ok());
}

#[cfg(unix)]
#[test]
fn two_accounts_can_work_at_the_same_time() {
    let (rig, _, spare_b) = setup("lane-two-accounts");
    let spare_c = fake_login("u-third", "ws-3", "rt-c1", 4000);
    save_login(&rig, "u-third:ws-3", &spare_c);
    let LaneStart::Private(tb) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane for b");
    };
    let LaneStart::Private(tc) = rig.store.begin_turn("u-third:ws-3", "acct-c").unwrap() else {
        panic!("expected private lane for c");
    };
    assert_ne!(tb.home(), tc.home());
    assert_eq!(fs::read(tb.home().join("auth.json")).unwrap(), spare_b);
    assert_eq!(fs::read(tc.home().join("auth.json")).unwrap(), spare_c);
    let home_b = tb.home().to_path_buf();
    let home_c = tc.home().to_path_buf();
    assert_eq!(
        rig.store.end_turn(tb).unwrap(),
        LaneEnded::Cleaned { renewed: false }
    );
    assert!(!home_b.join("auth.json").exists());
    assert!(home_c.join("auth.json").exists());
    assert_eq!(
        rig.store.end_turn(tc).unwrap(),
        LaneEnded::Cleaned { renewed: false }
    );
    assert!(!home_c.join("auth.json").exists());
}

#[cfg(unix)]
#[test]
fn renewed_login_during_overlapping_turns_is_saved_by_the_last_turn() {
    let (rig, _, _) = setup("lane-renewed");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let renewed = fake_login("u-spare", "ws-2", "rt-b2", 4000);
    fs::write(t1.home().join("auth.json"), &renewed).unwrap();
    let home = t1.home().to_path_buf();

    assert_eq!(
        rig.store.end_turn(t1).unwrap(),
        LaneEnded::StillInUse { remaining: 1 }
    );
    assert_eq!(
        rig.store.end_turn(t2).unwrap(),
        LaneEnded::Cleaned { renewed: true }
    );
    assert_eq!(
        read_saved(&rig, "u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
    assert!(!home.join("auth.json").exists());
}

#[cfg(unix)]
#[test]
fn crash_between_copy_and_cleanup_is_recovered_by_sweep() {
    use super::store::{CodexDeps, CodexPaths, CodexStore};
    let (rig, _, spare) = setup("lane-crash");
    let home = super::store::lane::home(&rig.root.join("state"), "acct-b").unwrap();
    let renewed = fake_login("u-spare", "ws-2", "rt-b-crash", 4000);
    let make_store = || {
        CodexStore::new(
            CodexDeps {
                keychain: rig.keychain.clone(),
                http: rig.http.clone(),
                procs: rig.procs.clone(),
                apps: rig.apps.clone(),
                clock: std::sync::Arc::new(|| FUTURE),
            },
            CodexPaths {
                home: rig.root.join("codex"),
                state_dir: rig.root.join("state"),
                data_dir: rig.root.clone(),
            },
        )
    };
    let first = make_store();
    let LaneStart::Private(t1) = first.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    fs::write(t1.home().join("auth.json"), &renewed).unwrap();
    first.sync(true);
    assert!(
        home.join("auth.json").exists(),
        "active turn holds lock so sweep leaves it alone"
    );
    drop(t1);
    drop(first);

    let saved_before = read_saved(&rig, "u-spare:ws-2");
    assert_eq!(saved_before.as_deref(), Some(spare.as_slice()));
    let recovered = make_store();
    recovered.sync(true);
    assert!(!home.join("auth.json").exists());
    assert_eq!(
        read_saved(&rig, "u-spare:ws-2").as_deref(),
        Some(renewed.as_slice())
    );
}

#[cfg(unix)]
#[test]
fn switch_during_turn_is_refused_as_busy() {
    let (rig, _, _) = setup("lane-switch-busy");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let err = rig.store.switch_to("u-spare:ws-2").unwrap_err();
    assert!(err.is_busy(), "expected busy error, got {err:?}");
    let _ = rig.store.end_turn(t1).unwrap();
}

#[cfg(unix)]
#[test]
fn delegated_run_and_turn_exclude_each_other() {
    let (rig, _, _) = setup("lane-delegate-busy");
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let home = delegate::home(&rig.root.join("state"), "acct-b").unwrap();
    assert!(matches!(
        try_gate(&home, Tool::Codex, true),
        Err(fs::TryLockError::WouldBlock)
    ));
    assert!(rig
        .store
        .prepare_delegate("u-spare:ws-2", "acct-b")
        .is_none());
    rig.store.end_turn(t1).unwrap();

    let gate = try_gate(&home, Tool::Codex, true).unwrap();
    assert_eq!(
        rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap_err(),
        LaneError::Busy
    );
    drop(gate);
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane after delegate releases gate");
    };
    rig.store.end_turn(t2).unwrap();
}

#[cfg(unix)]
#[test]
fn different_organization_keeps_sessions_private() {
    let (rig, _, _) = setup("lane-other-org");
    set_org_shadow(&rig.root, "u-active:ws-1", "u-spare:ws-2", false);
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
        assert!(
            fs::symlink_metadata(home.join(name)).is_err(),
            "{name} should not be linked across organizations"
        );
    }
    rig.store.end_turn(t1).unwrap();

    set_org_shadow(&rig.root, "u-active:ws-1", "u-spare:ws-2", true);
    let LaneStart::Private(t2) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert!(t2.shared_sessions());
    assert!(fs::symlink_metadata(home.join("sessions"))
        .unwrap()
        .file_type()
        .is_symlink());
    rig.store.end_turn(t2).unwrap();

    set_org_shadow(&rig.root, "u-active:ws-1", "u-spare:ws-2", false);
    let LaneStart::Private(t3) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert!(!t3.shared_sessions());
    assert!(!fs::symlink_metadata(home.join("sessions"))
        .unwrap()
        .file_type()
        .is_symlink());
    rig.store.end_turn(t3).unwrap();
}

#[cfg(unix)]
#[test]
fn real_folder_with_files_is_never_replaced_or_deleted() {
    let (rig, _, _) = setup("lane-real-folder");
    let home = super::store::lane::home(&rig.root.join("state"), "acct-b").unwrap();
    let keep_dir = home.join("sessions");
    fs::create_dir_all(&keep_dir).unwrap();
    fs::write(keep_dir.join("rollout.jsonl"), b"keep me").unwrap();
    let keep_file = home.join("AGENTS.md");
    fs::write(&keep_file, b"local instructions").unwrap();

    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert!(t1.blocked_links().contains(&"sessions".to_string()));
    assert!(t1.blocked_links().contains(&"AGENTS.md".to_string()));
    assert!(!t1.shared_sessions());
    assert!(!fs::symlink_metadata(&keep_dir)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read(keep_dir.join("rollout.jsonl")).unwrap(),
        b"keep me"
    );
    assert!(!fs::symlink_metadata(&keep_file)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(fs::read(&keep_file).unwrap(), b"local instructions");
    rig.store.end_turn(t1).unwrap();
}

#[cfg(unix)]
#[test]
fn planted_auth_links_are_refused() {
    let (rig, _, _) = setup("lane-auth-link");
    let home = super::store::lane::home(&rig.root.join("state"), "acct-b").unwrap();
    let decoy = rig.root.join("decoy-lock");
    fs::write(&decoy, b"").unwrap();
    std::os::unix::fs::symlink(&decoy, home.join("auth.lock")).unwrap();
    assert_eq!(
        rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap_err(),
        LaneError::Files
    );
}

#[cfg(unix)]
#[test]
fn unreadable_organizations_keeps_sessions_private() {
    let (rig, _, _) = setup("lane-bad-orgs");
    crate::store::put_doc(&rig.root, "organizations", "{broken").unwrap();
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    assert!(!t1.shared_sessions());
    assert!(!fs::symlink_metadata(t1.home().join("sessions"))
        .unwrap()
        .file_type()
        .is_symlink());
    rig.store.end_turn(t1).unwrap();
}

#[cfg(unix)]
#[test]
fn missing_shared_config_still_forces_file_store_and_drops_stale_cache() {
    let (rig, _, _) = setup("lane-missing-cfg");
    let shared = rig.root.join("codex");
    fs::remove_file(shared.join("config.toml")).unwrap();
    fs::remove_file(shared.join("models_cache.json")).unwrap();
    let home = super::store::lane::home(&rig.root.join("state"), "acct-b").unwrap();
    fs::write(home.join("models_cache.json"), b"stale").unwrap();
    let LaneStart::Private(t1) = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap() else {
        panic!("expected private lane");
    };
    let cfg = fs::read_to_string(t1.home().join("config.toml")).unwrap();
    assert_eq!(cfg.trim(), "cli_auth_credentials_store = \"file\"");
    assert!(!t1.home().join("models_cache.json").exists());
    rig.store.end_turn(t1).unwrap();
}

#[test]
fn config_forces_file_auth_store_even_when_missing() {
    let missing = String::from_utf8(force_file_auth_store(None).unwrap()).unwrap();
    assert_eq!(missing.trim(), "cli_auth_credentials_store = \"file\"");
    let replaced = String::from_utf8(
        force_file_auth_store(Some(
            "cli_auth_credentials_store = \"keyring\"\nmodel = \"m\"\n",
        ))
        .unwrap(),
    )
    .unwrap();
    assert!(replaced.contains("cli_auth_credentials_store = \"file\""));
    assert!(!replaced.contains("keyring"));
    assert!(replaced.contains("model = \"m\""));
    assert!(force_file_auth_store(Some("not = [valid")).is_none());
}

#[cfg(not(unix))]
#[test]
fn another_account_has_no_turns_here_yet() {
    let (rig, _, _) = setup("lane-other-system");
    let start = rig.store.begin_turn("u-spare:ws-2", "acct-b").unwrap();
    assert!(matches!(
        start,
        LaneStart::Fallback {
            reason: LaneFallback::LinksUnsupported,
            ..
        }
    ));
}

#[test]
fn unsupported_links_fall_back_to_shared_home() {
    let (rig, _, _) = setup("lane-fallback");
    let start = rig
        .store
        .begin_turn_mode("u-spare:ws-2", "acct-b", false)
        .unwrap();
    match start {
        LaneStart::Fallback { home, reason } => {
            assert_eq!(home, rig.root.join("codex"));
            assert_eq!(reason, LaneFallback::LinksUnsupported);
        }
        other => panic!("expected fallback, got {other:?}"),
    }
}

#[test]
fn lane_record_handles_missing_damaged_and_bounded_updates() {
    let rig = Rig::new("lane-record", FakeProcs::new(), FakeApps::new());
    let data = rig.root.join("data");
    assert!(read_record(&data).sessions.is_empty());
    assert_eq!(session_account(&data, "s1").unwrap(), None);

    set_session_account(&data, "s1", "acct-b").unwrap();
    assert_eq!(
        session_account(&data, "s1").unwrap().as_deref(),
        Some("acct-b")
    );
    record_turn(&data, "s1", "acct-a").unwrap();
    record_turn(&data, "s1", "acct-b").unwrap();
    let rec = read_record(&data);
    assert_eq!(rec.sessions.len(), 1);
    assert_eq!(rec.sessions[0].turns, vec!["acct-a", "acct-b"]);

    drop_session_account(&data, "s1").unwrap();
    assert_eq!(session_account(&data, "s1").unwrap(), None);

    crate::store::put_doc(&data, RECORD_DOC, "{not valid json").unwrap();
    assert!(read_record(&data).sessions.is_empty());
    assert_eq!(session_account(&data, "s2").unwrap_err(), LaneError::Files);
    set_session_account(&data, "s2", "acct-b").unwrap();
    assert_eq!(
        session_account(&data, "s2").unwrap().as_deref(),
        Some("acct-b")
    );
    assert_eq!(
        crate::store::doc(&data, super::store::lane::DAMAGED_DOC)
            .unwrap()
            .as_deref(),
        Some("{not valid json")
    );

    let many_turns: Vec<String> = (0..(MAX_TURNS + 5))
        .map(|i| {
            if i % 2 == 0 {
                "acct-a".to_owned()
            } else {
                "acct-b".to_owned()
            }
        })
        .collect();
    let mut sessions = vec![SessionLane {
        session: "s-turns".to_owned(),
        account: "acct-b".to_owned(),
        turns: many_turns,
        ..SessionLane::default()
    }];
    for i in 0..(MAX_SESSIONS + 5) {
        sessions.push(SessionLane {
            session: format!("s-{i}"),
            account: "acct-b".to_owned(),
            turns: Vec::new(),
            ..SessionLane::default()
        });
    }
    let bounded = bound_record(LaneRecord {
        version: 0,
        sessions,
        ..LaneRecord::default()
    });
    assert_eq!(bounded.sessions.len(), MAX_SESSIONS + 6);
    assert!(bounded.sessions.iter().all(|e| e.turns.len() <= MAX_TURNS));
    assert_eq!(bounded.sessions[0].session, "s-turns");
    assert_eq!(
        bounded.sessions.last().map(|e| e.session.as_str()),
        Some("s-516")
    );

    let turns_bounded = bound_record(LaneRecord {
        version: 1,
        sessions: vec![SessionLane {
            session: "s-t".to_owned(),
            account: "acct-b".to_owned(),
            turns: (0..(MAX_TURNS + 5)).map(|i| format!("a-{i}")).collect(),
            ..SessionLane::default()
        }],
        ..LaneRecord::default()
    });
    assert_eq!(turns_bounded.sessions[0].turns.len(), MAX_TURNS);
    assert_eq!(
        turns_bounded.sessions[0].turns.last().map(String::as_str),
        Some("a-36")
    );
}
