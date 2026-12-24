use super::*;
use crate::accounts::antigravity::isolation;
use crate::accounts::antigravity::login::encode_keyring;
use crate::accounts::antigravity::scoped_home::TOKEN_FILES;
use crate::accounts::generic_password::{FakeKeychain, Keychain};
use std::path::Path;
use std::sync::atomic::AtomicBool as Flag;

type SharedKeychain = Arc<StdMutex<Option<Arc<FakeKeychain>>>>;

fn write_live(kc: &SharedKeychain, login: &str) {
    let kc = kc.lock().unwrap().clone().unwrap();
    Keychain::write(
        kc.as_ref(),
        LIVE_SERVICE,
        LIVE_ACCOUNT,
        &encode_keyring(login),
    )
    .unwrap();
}

fn keychain_cell() -> SharedKeychain {
    Arc::new(StdMutex::new(None))
}

fn key_of(version: &str) -> String {
    isolation::key(&std::env::temp_dir().join("agy-bin-for-tests"), version)
}

fn rotated_b() -> String {
    with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new")
}

fn wait_for_runs(agy: &FakeAgy, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while agy.runs() < count && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_for(flag: &Flag) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !flag.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn hold_until_cancelled(cancel: &AtomicBool) -> AgyOutput {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    AgyOutput {
        cancelled: cancel.load(Ordering::SeqCst),
        ..AgyOutput::default()
    }
}

#[test]
fn the_first_refresh_of_a_version_probes_isolation_once() {
    let agy = working("1.5.13");
    let rig = setup("iso-once", &agy);
    let first = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(first.trace["isolation"], "probed");
    assert_eq!(agy.runs(), 3);
    assert!(isolation::is_verified(&rig.root, &key_of("1.5.13")));
    {
        let seen = agy.seen.lock().unwrap();
        assert_eq!(seen[1].args[..8], seen[2].args[..8]);
        assert_ne!(seen[1].cwd, seen[2].cwd);
        assert!(!home_of_seen(&seen[1]).join(TOKEN_FILES[0]).exists());
    }
    rig.at(361.0);
    let second = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(second.trace["isolation"], "verified");
    assert_eq!(agy.runs(), 5);
    assert_eq!(private_folders(&rig), 0);
}

fn home_of_seen(seen: &Seen) -> PathBuf {
    PathBuf::from(&seen.env.iter().find(|(k, _)| k == "HOME").unwrap().1)
}

#[test]
fn a_version_that_answers_without_a_login_is_refused_and_not_remembered() {
    let agy = working("1.5.13");
    *agy.bare.lock().unwrap() = Box::new(|_, _| ok(USAGE));
    let rig = setup("iso-leak", &agy);
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.code, "agy_not_isolated");
    assert_eq!(failure.trace["isolation"], "failed");
    assert_eq!(agy.runs(), 2);
    assert!(rig.store.usage_report("2").is_none());
    assert!(!isolation::is_verified(&rig.root, &key_of("1.5.13")));
    assert_eq!(saved(&rig, "2").as_deref(), Some(b_login().as_str()));
    assert_eq!(live(&rig).as_deref(), Some(a_login().as_str()));
    assert_eq!(private_folders(&rig), 0);
    assert!(isolation::is_refused(&rig.root, &key_of("1.5.13")));
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Err("agy_not_isolated"));
    assert_eq!(code(rig.store.refresh_inactive("2")), "agy_not_isolated");
    assert_eq!(agy.runs(), 2);
    *agy.bare.lock().unwrap() = Box::new(|_, _| signed_out());
    rig.at(2000.0);
    assert_eq!(code(rig.store.refresh_inactive("2")), "agy_not_isolated");
    assert_eq!(agy.runs(), 2);
    assert!(!isolation::is_verified(&rig.root, &key_of("1.5.13")));
}

#[test]
fn a_recorded_failure_is_refused_without_a_probe() {
    let agy = working("1.5.13");
    let rig = setup("iso-recorded", &agy);
    assert!(isolation::record_failed(&rig.root, &key_of("1.5.13")));
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.code, "agy_not_isolated");
    assert_eq!(failure.trace["isolation"], "failed");
    assert_eq!(agy.runs(), 1);
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn another_version_or_path_is_probed_on_its_own() {
    let agy = working("1.5.13");
    let rig = setup("iso-other", &agy);
    assert!(isolation::record_failed(&rig.root, &key_of("1.5.12")));
    assert!(isolation::record_failed(
        &rig.root,
        &isolation::key(Path::new("/elsewhere/agy"), "1.5.13")
    ));
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["isolation"], "probed");
    assert!(isolation::is_verified(&rig.root, &key_of("1.5.13")));
}

#[test]
fn without_a_login_in_use_nothing_is_probed_or_recorded() {
    let agy = working("1.5.13");
    let rig = setup("iso-no-live", &agy);
    rig.keychain.delete(LIVE_SERVICE, LIVE_ACCOUNT).unwrap();
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.code, "no_live_login");
    assert_eq!(failure.trace["isolation"], "no_live_login");
    assert_eq!(agy.runs(), 1);
    assert!(!isolation::is_verified(&rig.root, &key_of("1.5.13")));
    assert!(!isolation::is_refused(&rig.root, &key_of("1.5.13")));
    assert_eq!(private_folders(&rig), 0);
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Ok(()));
    rig.set_live(&a_login());
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["isolation"], "probed");
    assert!(isolation::is_verified(&rig.root, &key_of("1.5.13")));
}

#[test]
fn an_unauthenticated_answer_without_the_browser_stub_is_not_proof() {
    let agy = working("1.5.13");
    *agy.bare.lock().unwrap() = Box::new(|_, _| AgyOutput {
        exit: Some(1),
        stderr: b"AGY_ERROR: {\"status\":\"UNAUTHENTICATED\",\"code\":\"token expired\"}\n"
            .to_vec(),
        ..AgyOutput::default()
    });
    let rig = setup("iso-expired", &agy);
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.code, "agy_not_isolated");
    assert!(!isolation::is_verified(&rig.root, &key_of("1.5.13")));
}

#[test]
fn an_expired_login_message_is_not_proof_of_a_missing_login() {
    let agy = working("1.5.13");
    *agy.bare.lock().unwrap() = Box::new(|_, _| AgyOutput {
        exit: Some(1),
        stderr: b"your login has expired".to_vec(),
        ..AgyOutput::default()
    });
    let rig = setup("iso-expired-text", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "agy_not_isolated");
    assert!(!isolation::is_verified(&rig.root, &key_of("1.5.13")));
}

#[test]
fn an_unauthenticated_answer_with_the_browser_stub_called_is_proof() {
    let agy = working("1.5.13");
    *agy.bare.lock().unwrap() = Box::new(|job, _| {
        std::fs::write(job.cwd.parent().unwrap().join("browser-called"), "called").unwrap();
        AgyOutput {
            exit: Some(1),
            stderr: b"AGY_ERROR: {\"status\":\"UNAUTHENTICATED\",\"code\":\"token expired\"}\n"
                .to_vec(),
            ..AgyOutput::default()
        }
    });
    let rig = setup("iso-stub-unauth", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["isolation"], "probed");
}

#[test]
fn a_probe_that_only_called_the_browser_stub_counts_as_signed_out() {
    let agy = working("1.5.22");
    *agy.bare.lock().unwrap() = Box::new(|job, _| {
        std::fs::write(job.cwd.parent().unwrap().join("browser-called"), "called").unwrap();
        AgyOutput {
            exit: Some(1),
            stderr: b"opening a browser".to_vec(),
            ..AgyOutput::default()
        }
    });
    let rig = setup("iso-browser", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["isolation"], "probed");
}

#[test]
fn a_probe_that_changes_the_login_in_use_fails() {
    let kc = keychain_cell();
    let handle = kc.clone();
    let agy = working("1.5.13");
    *agy.bare.lock().unwrap() = Box::new(move |_, _| {
        write_live(
            &handle,
            &with_refresh_token(&fake_login("1", "a@example.com", "ta"), "ra-rotated"),
        );
        signed_out()
    });
    let rig = setup("iso-live", &agy);
    *kc.lock().unwrap() = Some(rig.keychain.clone());
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.trace["isolation"], "failed");
    assert!(!isolation::is_verified(&rig.root, &key_of("1.5.13")));
    assert_eq!(agy.runs(), 2);
}

#[test]
fn a_normal_token_renewal_of_the_login_in_use_does_not_stop_refresh() {
    let kc = keychain_cell();
    let handle = kc.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |_, _| {
            write_live(
                &handle,
                &with_refresh_token(&fake_login("1", "a@example.com", "renewed"), "ra"),
            );
            ok(USAGE)
        }),
    );
    let rig = setup("live-renewed", &agy);
    *kc.lock().unwrap() = Some(rig.keychain.clone());
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["live_unchanged"], true);
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Ok(()));
    assert!(rig.store.refresh_inactive("2").is_ok());
}

#[test]
fn a_real_live_change_refuses_the_run_but_keeps_the_rotation_and_refresh_on() {
    let kc = keychain_cell();
    let handle = kc.clone();
    let rotated = rotated_b();
    let text = rotated.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(token_path(job), &text).unwrap();
            write_live(
                &handle,
                &with_refresh_token(&fake_login("1", "a@example.com", "ta"), "ra-new"),
            );
            ok(USAGE)
        }),
    );
    let rig = setup("live-real", &agy);
    *kc.lock().unwrap() = Some(rig.keychain.clone());
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.code, "live_changed");
    assert_eq!(failure.trace["live_unchanged"], false);
    assert_eq!(failure.trace["rotation_saved"], true);
    assert_eq!(saved(&rig, "2").as_deref(), Some(rotated.as_str()));
    assert!(rig.store.usage_report("2").is_none());
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Ok(()));
    assert!(rig.store.refresh_inactive("2").is_ok());
}

#[test]
fn a_switch_waits_for_the_kill_and_uses_the_rotated_token() {
    let rotated = rotated_b();
    let text = rotated.clone();
    let wrote = Arc::new(Flag::new(false));
    let signal = wrote.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, cancel| {
            std::fs::write(token_path(job), &text).unwrap();
            signal.store(true, Ordering::SeqCst);
            hold_until_cancelled(cancel)
        }),
    );
    let rig = Arc::new(setup("switch-rotated", &agy));
    let refresher = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2"))
    };
    wait_for(&wrote);
    rig.store.switch_to("2").unwrap();
    assert!(rig.store.gate.try_lock().is_ok());
    let failure = refresher.join().unwrap().unwrap_err();
    assert_eq!(failure.code, "cancelled");
    assert_eq!(failure.trace["rotation_saved"], true);
    assert_eq!(saved(&rig, "2").as_deref(), Some(rotated.as_str()));
    assert_eq!(live(&rig).as_deref(), Some(rotated.as_str()));
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn a_removal_waits_for_the_kill_and_the_folder_to_go() {
    let agy = FakeAgy::new("1.5.13", Box::new(|_, cancel| hold_until_cancelled(cancel)));
    let rig = Arc::new(setup("remove-waits", &agy));
    let refresher = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2"))
    };
    wait_for_runs(&agy, 3);
    rig.store.remove("2").unwrap();
    assert!(rig.store.gate.try_lock().is_ok());
    assert_eq!(private_folders(&rig), 0);
    assert_eq!(refresher.join().unwrap().unwrap_err().code, "cancelled");
}

#[test]
fn closing_stops_a_running_refresh_and_removes_its_folder() {
    let agy = FakeAgy::new("1.5.13", Box::new(|_, cancel| hold_until_cancelled(cancel)));
    let rig = Arc::new(setup("close", &agy));
    let refresher = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2"))
    };
    wait_for_runs(&agy, 3);
    AccountProvider::stop_refresh(&rig.store);
    assert!(rig.store.gate.try_lock().is_ok());
    assert_eq!(private_folders(&rig), 0);
    assert_eq!(refresher.join().unwrap().unwrap_err().code, "cancelled");
}

#[test]
fn the_whole_run_shares_one_budget() {
    let agy = working("1.5.13");
    let mut rig = setup("budget", &agy);
    rig.store.refresh.budget = Duration::from_secs(5);
    rig.store.refresh_inactive("2").unwrap();
    let seen = agy.seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen.iter().all(|s| s.limit <= Duration::from_secs(5)));
    assert!(seen[2].limit <= seen[1].limit.max(Duration::from_secs(5)));
    drop(seen);
    assert_eq!(RUN_LIMIT, Duration::from_secs(90));
}

#[test]
fn a_spent_budget_stops_before_the_next_run_and_cleans_up() {
    let agy = working("1.5.13");
    let mut rig = setup("budget-spent", &agy);
    rig.store.refresh.budget = Duration::ZERO;
    let failure = rig.store.refresh_inactive("2").unwrap_err();
    assert_eq!(failure.code, "timeout");
    assert_eq!(agy.runs(), 0);
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn a_text_reply_from_the_old_form_counts_as_a_started_turn() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|_, _| ok("Here are your limits: plenty left.")),
    );
    let rig = setup("print-text", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "turn_started");
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Err("turn_started"));
}

#[test]
fn text_from_the_subcommand_form_is_only_unreadable() {
    let agy = FakeAgy::new("1.5.22", Box::new(|_, _| ok("not json")));
    let rig = setup("usage-text", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "bad_output");
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Ok(()));
}

#[test]
fn a_rotation_in_the_second_token_file_counts() {
    let rotated = rotated_b();
    let text = rotated.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(home_of(job).join(TOKEN_FILES[1]), &text).unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("second-file", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["refresh_token_changed"], true);
    assert_eq!(done.trace["rotation_saved"], true);
    assert_eq!(saved(&rig, "2").as_deref(), Some(rotated.as_str()));
}

#[test]
fn a_rotation_is_found_when_the_first_file_was_emptied() {
    let rotated = rotated_b();
    let text = rotated.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |job, _| {
            std::fs::write(token_path(job), "").unwrap();
            std::fs::write(home_of(job).join(TOKEN_FILES[1]), &text).unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("first-empty", &agy);
    rig.store.refresh_inactive("2").unwrap();
    assert_eq!(saved(&rig, "2").as_deref(), Some(rotated.as_str()));
}

#[test]
fn a_folder_that_cannot_be_removed_is_retried_and_left_for_the_sweep() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|job, _| {
            let locked = job.cwd.join("locked");
            std::fs::create_dir_all(&locked).unwrap();
            std::fs::write(locked.join("f"), "x").unwrap();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
            ok(USAGE)
        }),
    );
    let rig = setup("left-behind", &agy);
    let done = rig.store.refresh_inactive("2").unwrap();
    assert_eq!(done.trace["left_behind"], true);
    assert_eq!(done.trace["cleanup_retried"], true);
    assert_eq!(private_folders(&rig), 1);
    for entry in std::fs::read_dir(rig.root.join("agy-refresh"))
        .unwrap()
        .flatten()
    {
        let locked = entry.path().join("work/locked");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    assert_eq!(
        crate::accounts::antigravity::scoped_home::sweep(&rig.root),
        1
    );
    assert_eq!(private_folders(&rig), 0);
}

#[test]
fn a_started_turn_turns_refresh_off_even_when_the_live_login_changed() {
    let kc = keychain_cell();
    let handle = kc.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |_, _| {
            write_live(
                &handle,
                &with_refresh_token(&fake_login("1", "a@example.com", "ta"), "ra-new"),
            );
            ok("Here are your limits: plenty left.")
        }),
    );
    let rig = setup("turn-live", &agy);
    *kc.lock().unwrap() = Some(rig.keychain.clone());
    assert_eq!(code(rig.store.refresh_inactive("2")), "live_changed");
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Err("turn_started"));
}

#[test]
fn a_started_turn_turns_refresh_off_even_when_the_run_was_cancelled() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|_, cancel| {
            cancel.store(true, Ordering::SeqCst);
            ok("Here are your limits: plenty left.")
        }),
    );
    let rig = setup("turn-cancelled", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "cancelled");
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Err("turn_started"));
}

#[test]
fn a_started_turn_turns_refresh_off_even_when_the_account_was_wrong() {
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(|job, _| {
            std::fs::write(token_path(job), fake_login("1", "a@example.com", "x")).unwrap();
            ok("Here are your limits: plenty left.")
        }),
    );
    let rig = setup("turn-wrong", &agy);
    assert_eq!(code(rig.store.refresh_inactive("2")), "wrong_account");
    rig.at(1000.0);
    assert_eq!(rig.store.refresh_check("2"), Err("turn_started"));
}

#[test]
fn a_finished_refresh_leaves_no_cancel_handle_behind_when_the_gate_opens() {
    let agy = FakeAgy::new("1.5.13", Box::new(|_, cancel| hold_until_cancelled(cancel)));
    let rig = Arc::new(setup("handle-order", &agy));
    let refresher = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2"))
    };
    wait_for_runs(&agy, 3);
    rig.store.stop_refresh_and_wait();
    assert!(lock(&rig.store.inner).refreshing.is_none());
    assert_eq!(refresher.join().unwrap().unwrap_err().code, "cancelled");
}

#[test]
fn starting_an_add_stops_a_refresh_before_it_keeps_the_login_in_use() {
    let kc = keychain_cell();
    let handle = kc.clone();
    let moved = with_refresh_token(&fake_login("1", "a@example.com", "ta"), "ra-moved");
    let text = moved.clone();
    let agy = FakeAgy::new(
        "1.5.13",
        Box::new(move |_, cancel| {
            let out = hold_until_cancelled(cancel);
            write_live(&handle, &text);
            out
        }),
    );
    let rig = Arc::new(setup("add-order", &agy));
    *kc.lock().unwrap() = Some(rig.keychain.clone());
    let refresher = {
        let rig = rig.clone();
        std::thread::spawn(move || rig.store.refresh_inactive("2"))
    };
    wait_for_runs(&agy, 3);
    rig.store.begin_add().unwrap();
    assert!(rig.store.gate.try_lock().is_ok());
    assert_eq!(saved(&rig, "1").as_deref(), Some(moved.as_str()));
    assert_eq!(refresher.join().unwrap().unwrap_err().code, "cancelled");
}
