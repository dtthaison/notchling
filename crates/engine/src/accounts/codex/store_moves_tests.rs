use super::store::APP_BUNDLE_ID;
use super::store_long_tests::{save_split, saved_copy, seated, PS};
use super::store_tests::{Rig, NOW};
use super::testkit::big_login_for;
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::providers::AccountProvider;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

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

fn later(first: &Rig, ps: &str, by: u64) -> (Rig, Arc<AtomicU64>) {
    let late = Arc::new(AtomicU64::new(by));
    let clock = late.clone();
    let rig = Rig::timed(
        first.root.clone(),
        first.keychain.clone(),
        FakeProcs::new().answer(PS, ps),
        FakeApps::new(),
        Arc::new(move || NOW + clock.load(Ordering::SeqCst) as f64),
    );
    (rig, late)
}

#[test]
fn a_codex_started_while_the_switch_waited_for_the_login_file_keeps_the_seat_closed() {
    use std::os::fd::AsRawFd;
    let shell = "  40 10:00 /bin/zsh\n";
    let (first, id) = about_to_move("delegate-left-pending", shell);
    let (rig, late) = later(&first, shell, 0);
    rig.store.sync(true);
    let file = rig.root.join("state/codex-left.json");
    let held = std::fs::File::create(rig.root.join("codex/auth.lock")).unwrap();
    // SAFETY: `held` is a valid open descriptor.
    assert_eq!(unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX) }, 0);
    let pending = std::thread::scope(|scope| {
        let switch = scope.spawn(|| rig.store.switch_to("user-1:ws-1"));
        let deadline = Instant::now() + Duration::from_secs(8);
        let pending = loop {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            if text.replace(' ', "").contains("\"pending\":true") {
                break text;
            }
            assert!(
                Instant::now() < deadline,
                "the pending move was not recorded"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        late.store(5, Ordering::SeqCst);
        rig.procs
            .set_answer(PS, "  60 00:01 /usr/local/bin/codex exec x\n");
        drop(held);
        switch.join().unwrap().unwrap();
        pending
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.replace(' ', "").contains("\"pending\":true"));
    assert!(
        rig.store.prepare_delegate(id, "second").is_none(),
        "it started after the switch began and before the login was written"
    );
    rig.procs
        .set_answer(PS, "  61 00:00 /usr/local/bin/codex exec y\n");
    rig.store.prepare_delegate(id, "second").unwrap();

    std::fs::write(&file, pending).unwrap();
    let (again, late) = later(&rig, "  70 03:00 /usr/local/bin/codex exec z\n", 100);
    again.store.sync(true);
    late.store(200, Ordering::SeqCst);
    assert!(
        again.store.prepare_delegate(id, "third").is_none(),
        "a move left pending by a crash counts from this start"
    );
    again
        .procs
        .set_answer(PS, "  71 00:10 /usr/local/bin/codex exec z\n");
    again.store.prepare_delegate(id, "third").unwrap();
}
