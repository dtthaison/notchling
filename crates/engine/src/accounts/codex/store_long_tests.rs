use super::store::{APP_BUNDLE_ID, SERVICE};
use super::store_tests::{Rig, FUTURE};
use super::testkit::{big_login_for, login_for};
use crate::accounts::chunked::{self, part_name, Plain};
use crate::accounts::generic_password::{FakeKeychain, Keychain};
use crate::accounts::procs::{FakeApps, FakeProcs, ProcCall};
use crate::providers::{AccountProvider, AddProgress};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use std::path::PathBuf;
use std::sync::Arc;

fn rig(tag: &str) -> Rig {
    Rig::new(
        tag,
        FakeProcs::new(),
        FakeApps::new().running(APP_BUNDLE_ID),
    )
}

fn saved_copy(rig: &Rig, id: &str) -> Option<Vec<u8>> {
    chunked::read(&Plain(rig.keychain.as_ref()), SERVICE, id)
        .ok()
        .flatten()
        .and_then(|v| STANDARD.decode(v).ok())
}

fn save_split(rig: &Rig, id: &str, login: &[u8]) {
    chunked::write(
        &Plain(rig.keychain.as_ref()),
        SERVICE,
        id,
        &STANDARD.encode(login),
    )
    .unwrap();
}

#[test]
fn a_real_sized_live_login_is_saved_before_the_switch_and_comes_back_whole() {
    for size in [3_000, 4_500, 6_000] {
        let rig = rig(&format!("long-big-{size}"));
        let a = big_login_for("user-1", "ws-1", "rt-a", size);
        let b = big_login_for("user-2", "ws-2", "rt-b", size);
        assert!(a.len() > 4_000, "{} bytes", a.len());
        save_split(&rig, "user-2:ws-2", &b);
        rig.live(&a);

        rig.store.switch_to("user-2:ws-2").unwrap();

        assert_eq!(std::fs::read(rig.auth()).unwrap(), b);
        assert_eq!(
            saved_copy(&rig, "user-1:ws-1").as_deref(),
            Some(a.as_slice())
        );
        assert!(rig
            .keychain
            .get(SERVICE, &part_name("user-1:ws-1", 0))
            .is_some());
        rig.store.switch_to("user-1:ws-1").unwrap();
        assert_eq!(std::fs::read(rig.auth()).unwrap(), a);
    }
}

#[test]
fn a_live_login_that_cannot_be_saved_is_never_overwritten() {
    let rig = rig("long-unsaved");
    let a = big_login_for("user-1", "ws-1", "rt-a", 4_500);
    let b = big_login_for("user-2", "ws-2", "rt-b", 4_500);
    save_split(&rig, "user-2:ws-2", &b);
    rig.live(&a);
    rig.keychain.fail_writes();

    let err = rig.store.switch_to("user-2:ws-2").unwrap_err();

    assert!(
        err.message().contains("couldn't be saved"),
        "{}",
        err.message()
    );
    assert_eq!(std::fs::read(rig.auth()).unwrap(), a, "auth.json untouched");
    assert!(!rig.apps.events().iter().any(|e| e.starts_with("quit")));
    assert!(!rig.store.state().busy);
}

#[test]
fn a_live_login_naming_no_account_is_never_overwritten() {
    let rig = rig("long-anon");
    let b = big_login_for("user-2", "ws-2", "rt-b", 4_500);
    save_split(&rig, "user-2:ws-2", &b);
    let api_key_login = br#"{"OPENAI_API_KEY": "sk-FAKE-not-a-key", "tokens": null}"#;
    rig.live(api_key_login);

    let err = rig.store.switch_to("user-2:ws-2").unwrap_err();

    assert!(
        err.message().contains("couldn't be saved"),
        "{}",
        err.message()
    );
    assert_eq!(std::fs::read(rig.auth()).unwrap(), api_key_login);
    assert!(!rig.apps.events().iter().any(|e| e.starts_with("quit")));
}

#[test]
fn a_damaged_saved_copy_is_refused_and_nothing_changes() {
    let rig = rig("long-damaged");
    let a = big_login_for("user-1", "ws-1", "rt-a", 4_500);
    let b = big_login_for("user-2", "ws-2", "rt-b", 4_500);
    save_split(&rig, "user-2:ws-2", &b);
    let part = rig
        .keychain
        .get(SERVICE, &part_name("user-2:ws-2", 1))
        .unwrap();
    rig.keychain
        .write(
            SERVICE,
            &part_name("user-2:ws-2", 1),
            &format!("QUFB{}", &part[4..]),
        )
        .unwrap();
    rig.live(&a);

    assert!(rig.store.switch_to("user-2:ws-2").is_err());

    assert_eq!(std::fs::read(rig.auth()).unwrap(), a);
    assert!(!rig.apps.events().iter().any(|e| e.starts_with("quit")));
}

#[test]
fn a_long_one_item_copy_the_swift_app_saved_still_switches() {
    let a = big_login_for("user-1", "ws-1", "rt-a", 4_500);
    let b = big_login_for("user-2", "ws-2", "rt-b", 4_500);
    let keychain = FakeKeychain::new().with(SERVICE, "user-2:ws-2", &STANDARD.encode(&b));
    let root = std::env::temp_dir().join(format!("nl-codex-swift-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("codex")).unwrap();
    let rig = Rig::at(
        root,
        Arc::new(keychain),
        FakeProcs::new(),
        FakeApps::new().running(APP_BUNDLE_ID),
    );
    rig.live(&a);

    rig.store.switch_to("user-2:ws-2").unwrap();

    assert_eq!(std::fs::read(rig.auth()).unwrap(), b);
    assert_eq!(
        saved_copy(&rig, "user-1:ws-1").as_deref(),
        Some(a.as_slice())
    );
}

#[test]
fn an_add_names_the_account_its_own_sign_in_ended_on_not_the_login_in_use() {
    let procs = FakeProcs::new().binary("codex", &PathBuf::from("/usr/local/bin/codex"));
    let rig = Rig::new("long-named", procs, FakeApps::new());
    assert_eq!(rig.store.added_account(), Some(None));
    rig.store.begin_add().unwrap();
    let scratch = rig
        .procs
        .calls()
        .into_iter()
        .find_map(|c| match c {
            ProcCall::SpawnLogin(s) => Some(PathBuf::from(&s.env[0].1)),
            _ => None,
        })
        .unwrap();
    rig.live(&login_for(
        "t@example.com",
        "user-8",
        "ws-8",
        FUTURE,
        "rt-t",
    ));
    let c = login_for("c@example.com", "user-3", "ws-3", FUTURE, "rt-c");
    std::fs::write(scratch.join("auth.json"), &c).unwrap();
    let script = rig.procs.login_state();
    script.lock().unwrap().exit = Some(0);
    assert_eq!(rig.store.poll_add(), AddProgress::Done);
    assert_eq!(
        rig.store.added_account().flatten().as_deref(),
        Some("user-3:ws-3")
    );
    let state = rig.store.state();
    assert_eq!(state.active_id.as_deref(), Some("user-8:ws-8"));
    assert_eq!(state.accounts.len(), 2, "the terminal login is listed too");

    script.lock().unwrap().exit = None;
    rig.store.begin_add().unwrap();
    assert_eq!(
        rig.store.added_account(),
        Some(None),
        "a new add has ended on nothing yet"
    );
    rig.store.cancel_add();
    assert_eq!(rig.store.poll_add(), AddProgress::Cancelled);
    assert_eq!(rig.store.added_account(), Some(None));
}

#[test]
fn delegate_recovers_a_last_refresh_change_and_does_not_overwrite_a_newer_login() {
    let rig = rig("delegate-recover");
    let id = "other:ws";
    let old = big_login_for("other", "ws", "initial", 5000);
    rig.live(&super::testkit::login(FUTURE));
    save_split(&rig, id, &old);
    let prepare = || rig.store.prepare_delegate(id, "second").unwrap();
    prepare();
    let path = rig.root.join("state/codex-delegates/second/auth.json");
    let mut after: serde_json::Value = serde_json::from_slice(&old).unwrap();
    after["last_refresh"] = "2026-12-12T01:02:03Z".into();
    let after = serde_json::to_vec(&after).unwrap();
    std::fs::write(&path, &after).unwrap();
    prepare();
    assert!(saved_copy(&rig, id).as_deref() == Some(&after));
    assert!(std::fs::read(&path).unwrap() == after);
    let newer = big_login_for("other", "ws", "replaced", 5000);
    save_split(&rig, id, &newer);
    assert!(rig.store.finish_delegate(id, "second").is_none());
    assert!(saved_copy(&rig, id).as_deref() == Some(&newer));
    prepare();
    assert!(std::fs::read(&path).unwrap() == newer);
    rig.store.finish_delegate(id, "second").unwrap();
    assert!(!path.exists());
}

#[test]
fn delegate_never_stages_the_live_login_or_saves_another_identity() {
    let rig = rig("delegate-identity");
    let id = "other:ws";
    let old = big_login_for("other", "ws", "initial", 4000);
    rig.live(&old);
    save_split(&rig, id, &old);
    assert!(rig.store.prepare_delegate(id, "second").is_none());
    let active = super::testkit::login(FUTURE);
    rig.live(&active);
    rig.store.prepare_delegate(id, "second").unwrap();
    let path = rig.root.join("state/codex-delegates/second/auth.json");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    std::fs::write(&path, &active).unwrap();
    assert!(rig.store.finish_delegate(id, "second").is_none());
    assert!(saved_copy(&rig, id).as_deref() == Some(&old));
    assert!(std::fs::read(rig.auth()).unwrap() == active);
}

#[test]
fn move_updates_the_private_codex_seats_usage_even_without_rotation() {
    let rig = rig("delegate-usage");
    let id = "other:ws";
    rig.live(&super::testkit::login(FUTURE));
    save_split(&rig, id, &big_login_for("other", "ws", "initial", 4000));
    rig.store.prepare_delegate(id, "second").unwrap();
    rig.http.ok(
        200,
        r#"{"rate_limit":{"primary_window":{"used_percent":27,"limit_window_seconds":18000}}}"#,
    );
    rig.store.finish_delegate(id, "second").unwrap();
    assert_eq!(rig.http.calls(), 1);
    assert_eq!(rig.store.usage_report(id).unwrap().bars()[0].percent, 27.0);
    assert!(rig.store.usage_report("user-1:ws-1").is_none());
}

#[test]
fn a_codex_started_while_the_shared_home_held_the_login_keeps_its_seat_closed() {
    for (ps, open) in [
        ("  71 10:00 /usr/local/bin/codex exec x\n", false),
        ("  71 10:00 /bin/zsh\n", true),
    ] {
        let rig = Rig::new(
            &format!("delegate-old-codex-{open}"),
            FakeProcs::new().answer(PS, ps),
            FakeApps::new().running(APP_BUNDLE_ID),
        );
        let id = "other:ws";
        let login = big_login_for("other", "ws", "rt-old", 4000);
        save_split(&rig, id, &login);
        rig.live(&login);
        rig.store.sync(true);
        rig.live(&big_login_for("user-1", "ws-1", "rt-a", 4000));
        rig.store.sync(true);
        assert_eq!(rig.store.prepare_delegate(id, "second").is_some(), open);
    }
}

const PS: &str = "/bin/ps -axo pid=,etime=,command=";

fn seated(tag: &str) -> (Rig, &'static str, Vec<u8>, PathBuf) {
    let rig = rig(tag);
    let id = "other:ws";
    let old = big_login_for("other", "ws", "rt-old", 4000);
    rig.live(&big_login_for("user-1", "ws-1", "rt-a", 4000));
    save_split(&rig, id, &old);
    rig.store.prepare_delegate(id, "second").unwrap();
    let dir = super::store::delegate::home(&rig.root.join("state"), "second").unwrap();
    (rig, id, old, dir)
}

#[test]
fn a_late_request_from_another_run_never_touches_the_seat() {
    use super::store::delegate::request;
    use crate::delegate::options::Tool;
    use crate::delegate::quota_switch::try_gate;
    let (rig, id, old, dir) = seated("delegate-nonce");
    rig.store.finish_delegate(id, "second").unwrap();
    let _gate = try_gate(&dir, Tool::Codex, true).unwrap();
    assert!(request(&dir, false, "b"));
    assert!(rig
        .store
        .delegate_request(id, "second", "prepare", "a")
        .is_none());
    rig.store
        .delegate_request(id, "second", "prepare", "b")
        .unwrap();
    assert!(request(&dir, true, "a"));
    assert!(rig
        .store
        .delegate_request(id, "second", "finish", "a")
        .is_none());
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == old);
    assert!(request(&dir, true, "b"));
    rig.store
        .delegate_request(id, "second", "finish", "b")
        .unwrap();
    assert!(!dir.join("delegate.run").exists());
    assert!(
        dir.join("auth.json").is_file(),
        "the run still holds the seat"
    );
    drop(_gate);
    rig.store.sync(true);
    assert!(!dir.join("auth.json").exists());
}

#[test]
fn prepare_replaces_an_unusable_private_login() {
    let (rig, id, old, dir) = seated("delegate-heal");
    let other = big_login_for("user-1", "ws-1", "rt-x", 4000);
    for broken in [b"not json".as_slice(), other.as_slice()] {
        std::fs::write(dir.join("auth.json"), broken).unwrap();
        rig.store.prepare_delegate(id, "second").unwrap();
        assert!(std::fs::read(dir.join("auth.json")).unwrap() == old);
        assert!(saved_copy(&rig, id).as_deref() == Some(old.as_slice()));
    }
    std::fs::remove_file(dir.join("auth.json")).unwrap();
    rig.store.prepare_delegate(id, "second").unwrap();
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == old);
}

#[test]
fn a_leftover_seat_is_saved_back_then_removed_and_removing_the_account_clears_it() {
    let (rig, id, _, dir) = seated("delegate-sweep");
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    rig.store.sync(true);
    assert!(saved_copy(&rig, id).as_deref() == Some(renewed.as_slice()));
    assert!(!dir.join("auth.json").exists());
    assert!(!dir.join("login.sha256").exists());
    rig.store.prepare_delegate(id, "second").unwrap();
    rig.store.remove(id);
    assert!(!dir.join("auth.json").exists());
}

#[test]
fn the_shared_login_never_moves_to_a_login_a_seat_holds() {
    use crate::delegate::options::Tool;
    use crate::delegate::quota_switch::try_gate;
    let (rig, id, _, dir) = seated("delegate-switch");
    let live = std::fs::read(rig.auth()).unwrap();
    let gate = try_gate(&dir, Tool::Codex, true).unwrap();
    assert!(rig.store.switch_to(id).is_err());
    assert!(std::fs::read(rig.auth()).unwrap() == live);
    drop(gate);
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    rig.store.switch_to(id).unwrap();
    assert!(std::fs::read(rig.auth()).unwrap() == renewed);
    assert!(saved_copy(&rig, id).as_deref() == Some(renewed.as_slice()));
    assert!(!dir.join("auth.json").exists());
    assert!(rig.store.prepare_delegate(id, "second").is_none());
}

#[test]
fn a_keychain_that_cannot_be_read_never_costs_the_private_login() {
    let (rig, id, _, dir) = seated("delegate-locked-keychain");
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    rig.keychain.fail_reads(true);
    rig.store.sync(true);
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == renewed);
    let refused = rig.store.switch_to(id).unwrap_err();
    assert!(refused
        .message()
        .contains("couldn't be saved in the Keychain"));
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == renewed);
    assert!(dir.join("login.sha256").exists());
    rig.keychain.fail_reads(false);
    rig.store.sync(true);
    assert!(saved_copy(&rig, id).as_deref() == Some(renewed.as_slice()));
    assert!(!dir.join("auth.json").exists());
}

#[test]
fn a_seat_in_use_and_a_seat_that_cannot_be_saved_refuse_the_switch_in_their_own_words() {
    use crate::delegate::options::Tool;
    use crate::delegate::quota_switch::try_gate;
    let (rig, id, _, dir) = seated("delegate-two-errors");
    let gate = try_gate(&dir, Tool::Codex, true).unwrap();
    let busy = rig.store.switch_to(id).unwrap_err();
    assert!(busy.message().contains("is using this account's login"));
    drop(gate);
    std::fs::write(
        dir.join("auth.json"),
        big_login_for("other", "ws", "rt-new", 4000),
    )
    .unwrap();
    rig.keychain.fail_writes();
    let unsaved = rig.store.switch_to(id).unwrap_err();
    assert!(unsaved
        .message()
        .contains("couldn't be saved in the Keychain"));
    assert!(dir.join("auth.json").exists());
    assert!(!unsaved.is_busy());
    std::fs::remove_file(dir.join("login.sha256")).unwrap();
    std::fs::create_dir(dir.join("login.sha256")).unwrap();
    let unread = rig.store.switch_to(id).unwrap_err();
    assert!(unread.message().contains("couldn't be read or removed"));
    assert!(
        dir.join("auth.json").is_file(),
        "a digest that can't be read never costs the private login"
    );
    std::fs::remove_file(dir.join("auth.json")).unwrap();
    std::fs::create_dir(dir.join("auth.json")).unwrap();
    let files = rig.store.switch_to(id).unwrap_err();
    assert!(files.message().contains("couldn't be read or removed"));
    let lock = dir.join("delegate-codex.lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    let unchecked = rig.store.switch_to(id).unwrap_err();
    assert!(unchecked.message().contains("Couldn't check whether"));
    assert!(!unchecked.is_busy());
}

fn moved_away(tag: &str, ps: &str) -> (Rig, &'static str) {
    let (rig, id) = about_to_move(tag, ps);
    rig.store.switch_to("user-1:ws-1").unwrap();
    (rig, id)
}

fn about_to_move(tag: &str, ps: &str) -> (Rig, &'static str) {
    let procs = FakeProcs::new()
        .answer(PS, ps)
        .answer(
            "/bin/ps -axo command=",
            "/opt/homebrew/bin/codex app-server --managed-daemon\n",
        )
        .binary("codex", std::path::Path::new("/opt/homebrew/bin/codex"));
    let rig = Rig::new(tag, procs, FakeApps::new().running(APP_BUNDLE_ID));
    let id = "other:ws";
    let login = big_login_for("other", "ws", "rt-old", 4000);
    save_split(&rig, id, &login);
    save_split(
        &rig,
        "user-1:ws-1",
        &big_login_for("user-1", "ws-1", "rt-a", 4000),
    );
    rig.live(&login);
    rig.store.sync(true);
    (rig, id)
}

#[test]
fn a_move_that_cannot_be_recorded_is_refused_or_retried_and_an_unreadable_history_closes_the_seats()
{
    let old = "  40 10:00 /usr/local/bin/codex exec x\n";
    let (rig, id) = about_to_move("delegate-left-unsaved", old);
    let file = rig.root.join("state/codex-left.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let live = std::fs::read(rig.auth()).unwrap();
    let refused = rig.store.switch_to("user-1:ws-1").unwrap_err();
    assert!(refused.message().contains("couldn't record"));
    assert!(std::fs::read(rig.auth()).unwrap() == live);
    rig.live(&big_login_for("user-1", "ws-1", "rt-a", 4000));
    rig.store.sync(true);
    let start = |ps: &str| {
        Rig::at(
            rig.root.clone(),
            rig.keychain.clone(),
            FakeProcs::new().answer(PS, ps),
            FakeApps::new(),
        )
    };
    let unknown = start(old);
    assert!(
        unknown.store.prepare_delegate(id, "second").is_none(),
        "no history: an older codex may hold any login"
    );
    assert!(!file.is_file());
    unknown.procs.set_answer(PS, "  50 10:00 /bin/zsh\n");
    unknown.store.prepare_delegate(id, "second").unwrap();

    std::fs::remove_dir(&file).unwrap();
    rig.store.sync(true);
    assert!(file.is_file(), "the next sync writes the move");
    let again = start(old);
    again.store.sync(true);
    assert!(again.store.prepare_delegate(id, "second").is_none());
    again
        .procs
        .set_answer(PS, "  77 00:01 /usr/local/bin/codex exec y\n");
    again.store.prepare_delegate(id, "second").unwrap();
}

#[test]
fn the_server_the_switch_restarted_does_not_keep_the_seat_closed() {
    let old = "  40 10:00 /opt/homebrew/bin/codex app-server --managed-daemon\n";
    let (rig, id) = about_to_move("delegate-restarted", old);
    rig.procs.set_start(40, 111);
    rig.store.switch_to("user-1:ws-1").unwrap();
    assert!(rig.store.prepare_delegate(id, "second").is_none());
    rig.procs.set_answer(
        PS,
        "  40 00:00 /opt/homebrew/bin/codex app-server --managed-daemon\n",
    );
    assert!(
        rig.store.prepare_delegate(id, "second").is_none(),
        "the same pid and the same start: still the old server"
    );
    rig.procs.set_start(40, 222);
    rig.store.prepare_delegate(id, "second").unwrap();
}

#[test]
fn finish_keeps_the_login_files_while_the_seat_is_held_and_the_sweep_clears_them_after() {
    use super::store::delegate::request;
    use crate::delegate::options::Tool;
    use crate::delegate::quota_switch::try_gate;
    let (rig, id, _, dir) = seated("delegate-finish-kept");
    let child = try_gate(&dir, Tool::Codex, true).unwrap();
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    assert!(request(&dir, true, "test"));
    rig.store
        .delegate_request(id, "second", "finish", "test")
        .unwrap();
    assert!(
        saved_copy(&rig, id).as_deref() == Some(renewed.as_slice()),
        "finish saves the renewed login back"
    );
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == renewed);
    assert!(dir.join("login.id").is_file());
    assert!(rig.store.switch_to(id).unwrap_err().is_busy());
    let newer = big_login_for("other", "ws", "rt-newer", 4000);
    std::fs::write(dir.join("auth.json"), &newer).unwrap();
    rig.store.sync(true);
    assert!(
        std::fs::read(dir.join("auth.json")).unwrap() == newer,
        "held: the sweep touches nothing"
    );
    drop(child);
    rig.store.sync(true);
    assert!(!dir.join("auth.json").exists() && !dir.join("login.id").exists());
    assert!(saved_copy(&rig, id).as_deref() == Some(newer.as_slice()));
}

#[test]
fn the_login_the_shared_home_left_is_remembered_across_a_daemon_start() {
    let old = "  40 10:00 /usr/local/bin/codex exec x\n";
    let (rig, id) = moved_away("delegate-left-kept", old);
    let again = Rig::at(
        rig.root.clone(),
        rig.keychain.clone(),
        FakeProcs::new().answer(PS, old),
        FakeApps::new(),
    );
    again.store.sync(true);
    assert!(again.store.prepare_delegate(id, "second").is_none());
    again
        .procs
        .set_answer(PS, "  77 00:01 /usr/local/bin/codex exec y\n");
    again.store.prepare_delegate(id, "second").unwrap();
}

#[test]
fn a_seat_whose_lock_is_held_is_left_alone_and_other_seats_children_close_none() {
    use super::store::delegate::note_child;
    use crate::delegate::options::Tool;
    use crate::delegate::quota_switch::try_gate;
    let (rig, id, _, dir) = seated("delegate-orphan");
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    let child = try_gate(&dir, Tool::Codex, true).unwrap();
    rig.store.sync(true);
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == renewed);
    let busy = rig.store.switch_to(id).unwrap_err();
    assert!(busy.message().contains("is using this account's login"));
    assert!(busy.is_busy());
    drop(child);
    rig.store.sync(true);
    assert!(!dir.join("auth.json").exists());
    assert!(saved_copy(&rig, id).as_deref() == Some(renewed.as_slice()));

    let old = "  40 10:00 /usr/local/bin/codex exec x\n";
    let (rig, id) = about_to_move("delegate-other-seat", old);
    rig.procs.set_start(40, 111);
    rig.store.switch_to("user-1:ws-1").unwrap();
    let other = super::store::delegate::home(&rig.root.join("state"), "third").unwrap();
    assert!(note_child(&other, 40, 999));
    assert!(
        rig.store.prepare_delegate(id, "second").is_none(),
        "the noted pid is another process now"
    );
    assert!(note_child(&other, 40, 111));
    rig.store.prepare_delegate(id, "second").unwrap();
}
