use super::store_long_tests::{save_split, saved_copy, seated};
use super::testkit::big_login_for;
use crate::providers::AccountProvider;
use sha2::{Digest, Sha256};

#[test]
fn a_process_whose_codex_home_is_the_seat_keeps_it_though_the_lock_is_free() {
    let (rig, id, _, dir) = seated("delegate-env-home");
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    let auth = dir.join("auth.json");
    std::fs::write(&auth, &renewed).unwrap();
    let real = dir.canonicalize().unwrap();
    rig.procs
        .set_env_values(&["/elsewhere", real.to_str().unwrap()]);
    rig.store.sync(true);
    assert!(
        std::fs::read(&auth).unwrap() == renewed,
        "in use: the sweep touches nothing"
    );
    let busy = rig.store.switch_to(id).unwrap_err();
    assert!(busy.is_busy());
    assert!(busy.message().contains("is using this account's login"));
    assert!(std::fs::read(&auth).unwrap() == renewed);

    rig.procs.set_env_values(&[]);
    rig.procs.set_env_unread(true);
    rig.store.sync(true);
    assert!(
        std::fs::read(&auth).unwrap() == renewed,
        "processes that can't be read count as using the seat"
    );
    assert!(rig.store.switch_to(id).unwrap_err().is_busy());

    rig.procs.set_env_unread(false);
    rig.procs.set_env_values(&[dir.to_str().unwrap()]);
    rig.store.remove(id);
    assert!(
        std::fs::read(&auth).unwrap() == renewed,
        "removing the account leaves a seat in use alone"
    );
}

#[test]
fn a_seat_no_process_has_as_its_home_is_saved_back_and_removed() {
    let (rig, id, _, dir) = seated("delegate-env-free");
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    rig.procs.set_env_values(&["/elsewhere"]);
    rig.store.sync(true);
    assert!(!dir.join("auth.json").exists());
    assert!(saved_copy(&rig, id).as_deref() == Some(renewed.as_slice()));
}

#[test]
fn a_login_saved_just_before_a_crash_is_known_by_its_journal_and_the_newer_one_is_not_lost() {
    let (rig, id, old, dir) = seated("delegate-journal-crash");
    let first = big_login_for("other", "ws", "rt-new", 4000);
    let second = big_login_for("other", "ws", "rt-newer", 4000);
    save_split(&rig, id, &first);
    std::fs::write(dir.join("login.next"), Sha256::digest(&first)).unwrap();
    assert!(
        std::fs::read(dir.join("login.sha256")).unwrap() == Sha256::digest(&old).as_slice(),
        "the crash came before the digest was published"
    );
    std::fs::write(dir.join("auth.json"), &second).unwrap();
    rig.store.sync(true);
    assert!(
        saved_copy(&rig, id).as_deref() == Some(second.as_slice()),
        "the only current login is saved before the files go"
    );
    assert!(!dir.join("auth.json").exists());
    assert!(!dir.join("login.next").exists());
}

#[test]
fn the_digest_of_the_login_to_save_is_journaled_before_the_keychain_changes() {
    let (rig, id, old, dir) = seated("delegate-journal-first");
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    rig.keychain.fail_writes();
    rig.store.sync(true);
    assert!(
        std::fs::read(dir.join("login.next")).unwrap() == Sha256::digest(&renewed).as_slice(),
        "the journal names the login before the save is tried"
    );
    assert!(std::fs::read(dir.join("login.sha256")).unwrap() == Sha256::digest(&old).as_slice());
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == renewed);
    assert!(saved_copy(&rig, id).as_deref() == Some(old.as_slice()));
}

#[test]
fn a_journal_that_cannot_be_written_stops_the_save_and_keeps_the_login() {
    let (rig, id, old, dir) = seated("delegate-journal-unwritable");
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    std::fs::create_dir(dir.join("login.next")).unwrap();
    rig.store.sync(true);
    assert!(
        saved_copy(&rig, id).as_deref() == Some(old.as_slice()),
        "no journal, no change in the Keychain"
    );
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == renewed);
    let refused = rig.store.switch_to(id).unwrap_err();
    assert!(refused.message().contains("couldn't be read or removed"));
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == renewed);
}

#[test]
fn a_failed_save_after_a_crash_still_leaves_the_newest_login_matched() {
    let (rig, id, old, dir) = seated("delegate-journal-abc");
    let saved = big_login_for("other", "ws", "rt-new", 4000);
    let newest = big_login_for("other", "ws", "rt-newer", 4000);
    save_split(&rig, id, &saved);
    std::fs::write(dir.join("login.next"), Sha256::digest(&saved)).unwrap();
    assert!(std::fs::read(dir.join("login.sha256")).unwrap() == Sha256::digest(&old).as_slice());
    std::fs::write(dir.join("auth.json"), &newest).unwrap();
    rig.keychain.fail_writes();
    rig.store.sync(true);
    assert!(
        std::fs::read(dir.join("login.sha256")).unwrap() == Sha256::digest(&saved).as_slice(),
        "the saved copy's digest is published before its journal entry is replaced"
    );
    rig.store.sync(true);
    assert!(
        std::fs::read(dir.join("auth.json")).unwrap() == newest,
        "the next sweep still knows the saved copy and keeps the newest login"
    );
    assert!(saved_copy(&rig, id).as_deref() == Some(saved.as_slice()));
    rig.keychain.writes_work_again();
    rig.store.sync(true);
    assert!(saved_copy(&rig, id).as_deref() == Some(newest.as_slice()));
    assert!(!dir.join("auth.json").exists());
}

#[test]
fn prepare_is_refused_while_a_process_has_the_seat_as_its_home() {
    let (rig, id, old, dir) = seated("delegate-env-prepare");
    let renewed = big_login_for("other", "ws", "rt-new", 4000);
    std::fs::write(dir.join("auth.json"), &renewed).unwrap();
    rig.procs.set_env_values(&[dir.to_str().unwrap()]);
    assert!(rig.store.prepare_delegate(id, "second").is_none());
    rig.procs.set_env_values(&[]);
    rig.procs.set_env_unread(true);
    assert!(
        rig.store.prepare_delegate(id, "second").is_none(),
        "processes that can't be read count as using the seat"
    );
    assert!(std::fs::read(dir.join("auth.json")).unwrap() == renewed);
    assert!(saved_copy(&rig, id).as_deref() == Some(old.as_slice()));
    rig.procs.set_env_unread(false);
    rig.store.prepare_delegate(id, "second").unwrap();
    assert!(saved_copy(&rig, id).as_deref() == Some(renewed.as_slice()));
}

#[test]
fn each_seat_is_checked_against_the_processes_of_that_moment() {
    let (rig, _, _, second) = seated("delegate-env-fresh");
    let more = "more:ws";
    save_split(&rig, more, &big_login_for("more", "ws", "rt-m", 4000));
    rig.store.prepare_delegate(more, "third").unwrap();
    let third = super::store::delegate::home(&rig.root.join("state"), "third").unwrap();
    rig.procs
        .set_env_values(&[second.to_str().unwrap(), third.to_str().unwrap()]);
    rig.procs.push_env_values(&[]);
    rig.store.sync(true);
    let kept = [&second, &third]
        .iter()
        .filter(|dir| dir.join("auth.json").exists())
        .count();
    assert_eq!(
        kept, 1,
        "a Codex that started after the first seat was checked keeps its seat"
    );
}
