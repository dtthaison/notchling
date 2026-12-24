use super::*;
use crate::accounts::antigravity::login::{fake_email_login, fake_login};
use crate::accounts::antigravity::store::{BUNDLE_IDS, SERVICE};
use crate::accounts::antigravity::store_tests::Rig;
use crate::accounts::antigravity::{AgyOutput, AgyRunner};
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::providers::AccountProvider;
use serde_json::json;

const PS: &str = "/bin/ps -axo pid=,etime=,command=";

struct Versions;

impl AgyRunner for Versions {
    fn run(&self, _job: &AgyJob, _cancel: &AtomicBool) -> AgyOutput {
        AgyOutput {
            exit: Some(0),
            stdout: b"1.5.22\n".to_vec(),
            ..AgyOutput::default()
        }
    }
}

fn with_refresh_token(login: &str, refresh: &str) -> String {
    let mut value: Value = serde_json::from_str(login).unwrap();
    value["token"]["refresh_token"] = json!(refresh);
    value.to_string()
}

fn a_login() -> String {
    with_refresh_token(&fake_login("1", "a@example.com", "ta"), "ra")
}

fn b_login() -> String {
    with_refresh_token(&fake_login("2", "b@example.com", "tb"), "rb-old")
}

fn bin() -> PathBuf {
    std::env::temp_dir().join("agy-bin-for-delegate-tests")
}

fn setup(tag: &str, verified: bool) -> Rig {
    setup_with(tag, verified, FakeProcs::new().answer(PS, ""))
}

fn setup_with(tag: &str, verified: bool, procs: FakeProcs) -> Rig {
    setup_apps(tag, verified, procs, FakeApps::new())
}

fn setup_apps(tag: &str, verified: bool, procs: FakeProcs, apps: FakeApps) -> Rig {
    let mut rig = Rig::with_procs(
        tag,
        procs.binary("agy", &bin()).answer(
            "/usr/sbin/lsof -nP -a -p 5151 -iTCP -sTCP:LISTEN",
            "TCP 127.0.0.1:5000 (LISTEN)",
        ),
        apps,
    );
    rig.store
        .set_refresh(Arc::new(Versions), Arc::new(|_| None::<String>));
    rig.set_live(&b_login());
    rig.store.sync(false);
    rig.set_live(&a_login());
    rig.store.sync(false);
    rig.at(300.0);
    if verified {
        assert!(isolation::record(
            &rig.root,
            &isolation::key(&bin(), "1.5.22")
        ));
    }
    rig
}

#[test]
fn an_inactive_login_is_staged_in_a_private_home_and_held_until_released() {
    let rig = setup("claim", true);
    let staged = rig.store.delegate_claim("2").unwrap();
    assert_eq!(staged.email, "b@example.com");
    assert!(staged.root.starts_with(rig.root.join(DELEGATE_FOLDER)));
    let token = staged
        .home
        .join(".gemini/antigravity-cli/antigravity-oauth-token");
    assert_eq!(std::fs::read_to_string(&token).unwrap(), b_login());
    assert_eq!(rig.live().as_deref(), Some(a_login().as_str()));
    assert_eq!(rig.store.delegated(), vec!["2".to_string()]);
    assert_eq!(rig.store.delegate_claim("2"), Err(RefreshError::Busy));
    assert_eq!(rig.store.refresh_refusal("2"), Err(RefreshError::Busy));
    assert!(rig.store.switch_to("2").is_err());
    assert!(rig.store.switch_in_background("2").unwrap_err().is_busy());
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    std::fs::write(&token, &rotated).unwrap();
    assert_eq!(staged.claim.len(), 32);
    assert_eq!(
        rig.store.delegate_release("2", "not-the-claim"),
        Err(RefreshError::InUse)
    );
    assert_eq!(rig.store.delegated(), vec!["2".to_string()]);
    let report = rig.store.delegate_release("2", &staged.claim).unwrap();
    assert_eq!(report["refresh_token_changed"], true);
    assert_eq!(report["rotation_saved"], true);
    assert_eq!(report["live_unchanged"], true);
    assert!(!report.to_string().contains("rb-new"));
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(rotated.as_str())
    );
    assert!(!staged.root.exists());
    assert!(rig.store.delegated().is_empty());
    assert_eq!(
        rig.store.delegate_release("2", &staged.claim),
        Err(RefreshError::NoAccount)
    );
}

#[test]
fn an_account_a_delegated_job_runs_on_is_not_removed_until_the_job_ends() {
    let rig = setup("remove-claimed", true);
    let staged = rig.store.delegate_claim("2").unwrap();
    let error = rig.store.remove("2").unwrap_err();
    assert!(error.is_busy(), "{}", error.message());
    assert!(error.message().contains("delegated"), "{}", error.message());
    assert!(rig.store.state().accounts.iter().any(|a| a.id == "2"));
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(b_login().as_str())
    );
    assert!(staged.root.exists());
    rig.store.delegate_release("2", &staged.claim).unwrap();
    assert_eq!(rig.store.remove("2"), Ok(()));
    assert!(rig.store.state().accounts.iter().all(|a| a.id != "2"));
    assert_eq!(rig.keychain.get(SERVICE, "2"), None);
}

#[test]
fn the_active_login_is_never_staged() {
    let rig = setup("active", true);
    assert_eq!(rig.store.delegate_claim("1"), Err(RefreshError::Active));
    assert!(rig.store.delegated().is_empty());
}

#[test]
fn an_agy_not_proven_isolated_is_refused() {
    let rig = setup("unproven", false);
    assert_eq!(
        rig.store.delegate_claim("2"),
        Err(RefreshError::NotIsolated)
    );
    assert_eq!(scoped_home::sweep_in(&rig.root, DELEGATE_FOLDER), 0);
}

fn write_token(staged: &Staged, login: &str) {
    std::fs::write(
        staged
            .home
            .join(".gemini/antigravity-cli/antigravity-oauth-token"),
        login,
    )
    .unwrap();
}

#[test]
fn the_users_own_login_changing_during_the_job_is_normal_and_the_rotation_goes_to_the_saved_item() {
    let rig = setup("own-change", true);
    let staged = rig.store.delegate_claim("2").unwrap();
    let users = with_refresh_token(&a_login(), "ra-rotated-by-user");
    rig.set_live(&users);
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    write_token(&staged, &rotated);
    let report = rig.store.delegate_release("2", &staged.claim).unwrap();
    assert_eq!(report["live_unchanged"], false);
    assert_eq!(report["rotation_saved"], true);
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(rotated.as_str())
    );
    assert_eq!(rig.live().as_deref(), Some(users.as_str()));
    assert!(lock(&rig.store.inner).refresh_off.is_none());
    assert!(!staged.root.exists());
}

#[test]
fn the_jobs_login_showing_up_live_is_refused_but_its_rotation_goes_to_the_saved_item_only() {
    let rig = setup("leaked", true);
    let staged = rig.store.delegate_claim("2").unwrap();
    let live = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-live");
    rig.set_live(&live);
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    write_token(&staged, &rotated);
    assert_eq!(
        rig.store.delegate_release("2", &staged.claim),
        Err(RefreshError::LiveChanged)
    );
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(rotated.as_str())
    );
    assert_eq!(rig.live().as_deref(), Some(live.as_str()));
    assert_eq!(
        lock(&rig.store.inner).refresh_off,
        Some(RefreshError::LiveChanged)
    );
    assert!(!staged.root.exists());
}

#[test]
fn a_recent_limits_check_does_not_hold_back_a_claim() {
    let rig = setup("cooldown", true);
    lock(&rig.store.inner)
        .last_refresh
        .insert("2".to_string(), 299.0);
    assert_eq!(rig.store.refresh_refusal("2"), Err(RefreshError::Cooldown));
    let staged = rig.store.delegate_claim("2").unwrap();
    rig.store.delegate_release("2", &staged.claim).unwrap();
}

#[test]
fn a_live_process_keeps_its_claim_past_the_lease_after_a_sleep_or_clock_jump() {
    let rig = setup("live-past-lease", true);
    let holder = Holder {
        pid: Some(4242),
        start: None,
        until: Some(500.0),
    };
    let staged = rig.store.delegate_claim_held("2", holder).unwrap();
    assert!(rig.store.delegate_sweep(&|_: &Proc| true, 1e12).is_empty());
    assert_eq!(rig.store.delegated(), vec!["2".to_string()]);
    assert!(staged.root.exists());
}

#[test]
fn a_claim_whose_agy_child_still_runs_keeps_its_home_until_the_child_is_gone() {
    let rig = setup("child-alive", true);
    let holder = Holder {
        pid: Some(4242),
        start: None,
        until: None,
    };
    let staged = rig.store.delegate_claim_held("2", holder).unwrap();
    scoped_home::note_child(&staged.home, 5151, 7).unwrap();
    assert_eq!(
        scoped_home::children(&staged.root),
        vec![Proc {
            pid: 5151,
            start: Some(7),
            group: true
        }]
    );
    assert!(rig
        .store
        .delegate_sweep(&|p: &Proc| p.pid == 5151, 400.0)
        .is_empty());
    assert!(staged.root.exists());
    assert_eq!(
        rig.store
            .delegate_release_with("2", &staged.claim, &|p: &Proc| p.pid == 5151),
        Err(RefreshError::Busy)
    );
    assert!(staged.root.exists());
    assert_eq!(
        rig.store.delegate_sweep(&|_: &Proc| false, 400.0),
        vec!["2"]
    );
    assert!(!staged.root.exists());
}

#[test]
fn a_saved_item_replaced_by_a_new_sign_in_wins_once_the_job_is_gone() {
    let rig = setup("rotation-stale", true);
    let holder = Holder {
        pid: Some(4242),
        start: None,
        until: None,
    };
    let staged = rig.store.delegate_claim_held("2", holder).unwrap();
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    write_token(&staged, &rotated);
    let other = with_refresh_token(&b_login(), "rb-elsewhere");
    assert_eq!(rig.keychain.write(SERVICE, "2", &other), Ok(()));
    assert_eq!(
        rig.store.delegate_release("2", &staged.claim),
        Err(RefreshError::Failed)
    );
    assert_eq!(rig.store.delegated(), vec!["2".to_string()]);
    assert!(staged.root.exists());
    assert!(rig.store.delegate_sweep(&|_: &Proc| true, 400.0).is_empty());
    assert_eq!(
        rig.store.delegate_sweep(&|_: &Proc| false, 400.0),
        vec!["2"]
    );
    assert!(rig.store.delegated().is_empty());
    assert!(!staged.root.exists());
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(other.as_str())
    );
}

#[test]
fn a_settle_that_keeps_failing_is_kept_for_half_an_hour_then_freed() {
    let rig = setup("settle-cap", true);
    let holder = Holder {
        pid: Some(4242),
        start: None,
        until: None,
    };
    let staged = rig.store.delegate_claim_held("2", holder).unwrap();
    write_token(&staged, &a_login());
    for _ in 0..10 {
        assert!(rig
            .store
            .delegate_sweep(&|_: &Proc| false, 400.0)
            .is_empty());
        assert!(staged.root.exists());
    }
    rig.at(300.0 + SETTLE_GIVE_UP_SECS - 1.0);
    assert!(rig
        .store
        .delegate_sweep(&|_: &Proc| false, 400.0)
        .is_empty());
    assert!(staged.root.exists());
    rig.at(300.0 + SETTLE_GIVE_UP_SECS);
    assert_eq!(
        rig.store.delegate_sweep(&|_: &Proc| false, 400.0),
        vec!["2"]
    );
    assert!(!staged.root.exists());
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(b_login().as_str())
    );
}

#[test]
fn a_rotated_token_is_never_dropped_while_keychain_writes_fail() {
    let rig = setup("settle-keychain", true);
    let holder = Holder {
        pid: Some(4242),
        start: None,
        until: None,
    };
    let staged = rig.store.delegate_claim_held("2", holder).unwrap();
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    write_token(&staged, &rotated);
    rig.keychain.fail_writes();
    for step in 0..10 {
        rig.at(300.0 + f64::from(step) * SETTLE_GIVE_UP_SECS);
        assert!(rig
            .store
            .delegate_sweep(&|_: &Proc| false, 400.0)
            .is_empty());
        assert!(staged.root.exists());
        assert_eq!(rig.store.delegated(), vec!["2".to_string()]);
    }
}

#[test]
fn a_kept_home_survives_until_the_sweep() {
    let rig = setup("keep", false);
    let root = ScopedHome::create_in(&rig.root, DELEGATE_FOLDER)
        .unwrap()
        .keep();
    assert!(root.exists());
    let refresh = ScopedHome::create(&rig.root).unwrap().keep();
    assert_eq!(scoped_home::sweep(&rig.root), 2);
    assert!(!root.exists());
    assert!(!refresh.exists());
}

#[test]
fn a_claim_whose_process_is_gone_is_freed_and_its_rotated_token_written_back() {
    let rig = setup("sweep-pid", true);
    let holder = Holder {
        pid: Some(4242),
        start: None,
        until: Some(10_000.0),
    };
    let staged = rig.store.delegate_claim_held("2", holder).unwrap();
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    write_token(&staged, &rotated);
    assert!(rig.store.delegate_sweep(&|_: &Proc| true, 400.0).is_empty());
    assert_eq!(rig.store.delegated(), vec!["2".to_string()]);
    assert_eq!(
        rig.store.delegate_sweep(&|p: &Proc| p.pid != 4242, 400.0),
        vec!["2"]
    );
    assert!(rig.store.delegated().is_empty());
    assert!(!staged.root.exists());
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(rotated.as_str())
    );
}

#[test]
fn a_claim_whose_lease_ran_out_is_freed_and_one_without_a_holder_is_kept() {
    let rig = setup("sweep-lease", true);
    let holder = Holder {
        pid: None,
        start: None,
        until: Some(500.0),
    };
    let staged = rig.store.delegate_claim_held("2", holder).unwrap();
    assert!(rig
        .store
        .delegate_sweep(&|_: &Proc| false, 499.0)
        .is_empty());
    assert_eq!(
        rig.store.delegate_sweep(&|_: &Proc| false, 501.0),
        vec!["2"]
    );
    assert!(!staged.root.exists());
    rig.store.delegate_claim("2").unwrap();
    assert!(rig.store.delegate_sweep(&|_: &Proc| false, 1e12).is_empty());
    assert_eq!(rig.store.delegated(), vec!["2".to_string()]);
}

#[test]
fn a_claim_token_fails_closed_when_the_random_source_fails() {
    assert_eq!(claim_token(|_| false), Err(RefreshError::Failed));
    let token = claim_token(|bytes| {
        bytes.fill(0xab);
        true
    })
    .unwrap();
    assert_eq!(token, "ab".repeat(16));
}

#[test]
fn a_reused_pid_with_another_start_time_is_not_the_job() {
    let own = std::process::id();
    let start = crate::tools::codex::process::start_of(own);
    let me = |start| Proc {
        pid: own,
        start,
        group: false,
    };
    assert!(scoped_home::running(&me(start)));
    assert!(!scoped_home::running(&me(start.map(|s| s + 1))));
}

#[test]
fn a_group_whose_leader_exited_still_counts_as_running() {
    use std::os::unix::process::CommandExt;
    let mut child = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg("/bin/sleep 30 & exit 0")
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = child.id();
    let start = crate::tools::codex::process::start_of(pid);
    child.wait().unwrap();
    let leader = Proc {
        pid,
        start,
        group: false,
    };
    let group = Proc {
        group: true,
        ..leader
    };
    let found = scoped_home::running(&group);
    unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
    assert!(!scoped_home::running(&leader));
    assert!(found);
}

#[test]
fn a_child_that_cannot_be_noted_fails_closed() {
    let root = std::env::temp_dir().join(format!("nl-note-child-{}", std::process::id()));
    assert!(scoped_home::note_child(Path::new("/"), 1, 1).is_err());
    let missing = root.join("not-made/home");
    assert!(scoped_home::note_child(&missing, 1, 1).is_err());
}

#[test]
fn move_updates_only_the_verified_agy_childs_usage() {
    let rig = setup("reading", true);
    let staged = rig.store.delegate_claim("2").unwrap();
    scoped_home::note_child(&staged.home, 5151, 22).unwrap();
    let alive = |child: &Proc| child.pid == 5151 && child.start == Some(22) && !child.group;
    assert!(!rig.store.delegate_reading("2", "other", &alive));
    assert!(!rig.store.delegate_reading("2", &staged.claim, &|_| false));
    assert_eq!(rig.http.calls(), 0);
    rig.http
        .ok(200, r#"{"userStatus":{"email":"other@example.invalid"}}"#);
    assert!(!rig.store.delegate_reading("2", &staged.claim, &alive));
    rig.http.ok(
        200,
        &json!({"userStatus":{"email":staged.email}}).to_string(),
    );
    rig.http.ok(200,r#"{"response":{"groups":[{"displayName":"Gemini Models","buckets":[{"window":"fiveHour","remainingFraction":0.75}]}]}}"#);
    assert!(rig.store.delegate_reading("2", &staged.claim, &alive));
    rig.store
        .delegate_release_with("2", &staged.claim, &|_| false)
        .unwrap();
    let usage = rig.store.usage_report("2").unwrap();
    assert_eq!(usage.groups[0].bars[0].percent, 25.0);
    assert!(rig.store.usage_report("1").is_none());
    assert!(rig.live().as_deref() == Some(a_login().as_str()));
}

#[test]
fn a_live_agy_on_another_login_does_not_block_a_private_claim() {
    let rig = setup_with(
        "other-live",
        true,
        FakeProcs::new().answer(PS, "5151 01:20:00 /fake/agy acp"),
    );
    let status = |login: &str| {
        json!({"userStatus":{"email":login::account_in(login).unwrap().email}}).to_string()
    };
    rig.http.ok(200, &status(&b_login()));
    assert_eq!(
        rig.store.delegate_claim("2").err(),
        Some(RefreshError::InUse)
    );
    rig.http.ok(200, &status(&a_login()));
    let job = rig.store.delegate_claim("2").unwrap();
    rig.store.delegate_release("2", &job.claim).unwrap();
    assert!(rig.live().as_deref() == Some(a_login().as_str()));
}

#[test]
fn every_pre_leave_pid_and_open_app_or_language_server_must_report_another_login() {
    let ls = "/Applications/Antigravity.app/bin/language_server_macos_arm --csrf_token tok_1";
    let ps_out =
        format!("5151 01:20:00 /fake/agy acp\n5252 01:20:00 /fake/agy acp\n6161 00:05 {ls}\n");
    let procs = FakeProcs::new()
        .answer(PS, &ps_out)
        .answer(
            "/usr/sbin/lsof -nP -a -p 5252 -iTCP -sTCP:LISTEN",
            "TCP 127.0.0.1:5001 (LISTEN)",
        )
        .answer(
            "/usr/sbin/lsof -nP -a -p 6161 -iTCP -sTCP:LISTEN",
            "TCP 127.0.0.1:5002 (LISTEN)",
        )
        .answer("/bin/ps -o command= -p 6161", ls);
    let rig = setup_apps(
        "pid-identity",
        true,
        procs,
        FakeApps::new().running(BUNDLE_IDS[0]),
    );
    let other = r#"{"userStatus":{"email":"a@example.com"}}"#;
    let same = r#"{"userStatus":{"email":"b@example.com"}}"#;
    rig.http.ok(200, other);
    rig.http.ok(200, same);
    assert_eq!(
        rig.store.delegate_claim("2").err(),
        Some(RefreshError::InUse)
    );
    rig.http.ok(200, other);
    rig.http.ok(200, other);
    rig.http.ok(200, same);
    assert_eq!(
        rig.store.delegate_claim("2").err(),
        Some(RefreshError::InUse)
    );
    rig.http.ok(200, other);
    rig.http.ok(200, other);
    rig.http.ok(200, other);
    let job = rig.store.delegate_claim("2").unwrap();
    rig.store.delegate_release("2", &job.claim).unwrap();

    let app_only = setup_apps(
        "app-only",
        true,
        FakeProcs::new().answer(PS, ""),
        FakeApps::new().running(BUNDLE_IDS[0]),
    );
    assert_eq!(
        app_only.store.delegate_claim("2").err(),
        Some(RefreshError::InUse)
    );
}

#[test]
fn keychain_read_failures_preserve_the_active_login_and_keep_rotated_delegate_tokens() {
    let rig = setup("locked-keychain", true);
    let holder = Holder {
        pid: Some(4242),
        start: None,
        until: None,
    };
    let staged = rig.store.delegate_claim_held("2", holder).unwrap();
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    write_token(&staged, &rotated);

    let modern_a = fake_email_login("modern@example.com", "tm");
    rig.set_live(&modern_a);
    rig.store.sync(false);
    assert_eq!(
        rig.store.state().active_id.as_deref(),
        Some("email:modern@example.com")
    );

    rig.keychain.fail_reads(true);
    rig.store.sync(false);
    assert_eq!(
        rig.store.state().active_id.as_deref(),
        Some("email:modern@example.com"),
        "a locked Keychain never clears the active account"
    );
    assert_eq!(
        rig.store.delegate_claim("email:modern@example.com").err(),
        Some(RefreshError::Failed)
    );
    assert!(rig
        .store
        .delegate_sweep(&|_: &Proc| false, 10_000.0)
        .is_empty());
    assert!(staged.root.exists());
    assert_eq!(rig.store.delegated(), vec!["2".to_string()]);

    rig.keychain.fail_reads(false);
    assert_eq!(
        rig.store.delegate_sweep(&|_: &Proc| false, 10_000.0),
        vec!["2".to_string()]
    );
    assert!(!staged.root.exists());
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(rotated.as_str())
    );
}
