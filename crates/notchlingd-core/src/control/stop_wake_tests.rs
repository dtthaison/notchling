use super::*;
use crate::control_stops::NotingLauncher;
use crate::outbox_respawn::Respawned;
use notchling_local_api::ApiError;

const HOWS: [&str; 3] = [ops::SESSION_MOVE, "account", "model"];

fn stop(ops: &ActingOps) -> Result<Value, ApiError> {
    ops.call(&app(), ops::SESSION_STOP, &json!({"id": "job-a"}))
}

fn moved(b: &Both, how: &str) -> Result<Value, ApiError> {
    let dir = &b.claude;
    match how {
        "account" => {
            let args = json!({"id": "job-a", "config_dir": dir});
            b.ops.resume_session(&args)
        }
        "model" => {
            let args = json!({"id": "job-a", "model": "opus"});
            b.ops.resume_session(&args)
        }
        op => {
            let args = json!({"id": "job-a", "to_config_dir": dir});
            b.ops.call(&app(), op, &args)
        }
    }
}

impl Both {
    fn right_now(&self) -> i64 {
        self.clock.store(now_ms(), Ordering::SeqCst);
        self.now()
    }

    fn stops(&self) -> usize {
        self.launcher.stops.load(Ordering::SeqCst)
    }

    fn state(&self, row: &Row) -> Option<State> {
        self.row(row).map(|row| row.state)
    }
}

#[test]
fn a_session_resumed_right_after_its_stop_takes_a_message_without_asking() {
    let (b, _asks) = both("stop-resume", "done");
    stop(&b.ops).unwrap();
    assert!(b.ops.stop_noted(JOB).is_some());
    b.go.send(()).unwrap();
    assert_eq!(b.resume(), started());
    ends(&b.claude);
    assert_eq!(b.ops.stop_noted(JOB), None, "it was started again");
    let (row, mut p) = b.send();
    p.pass(b.right_now());
    assert_eq!((b.done().1, b.state(&row)), (1, None));
}

#[test]
fn a_stop_right_after_a_resume_is_a_new_stop() {
    let (b, _asks) = both("resume-stop", "done");
    for starts in 1..=2 {
        b.go.send(()).unwrap();
        assert_eq!(b.resume(), started(), "{starts}");
        assert_eq!(b.done().0, starts, "it is started each time");
        stop(&b.ops).unwrap();
        let (row, mut p) = b.send();
        p.pass(b.right_now());
        assert_eq!(b.state(&row), Some(State::Stopped), "{starts}");
        let gone = json!({"id": row.id});
        b.outbox.call(&app(), ops::OUTBOX_REMOVE, &gone).unwrap();
    }
}

#[test]
fn a_stop_pressed_while_a_message_wakes_the_session_wins() {
    let (b, asks) = both("stop-wake", "done");
    let (row, mut p) = b.send();
    let (now, ops, postman) = (b.now(), &b.ops, &mut p);
    std::thread::scope(|scope| {
        let sent = scope.spawn(move || postman.pass(now));
        asks.recv_timeout(HELD).unwrap();
        let pressed = scope.spawn(move || stop(ops));
        std::thread::sleep(LOOK);
        let early = b.stops();
        b.go.send(()).unwrap();
        pressed.join().unwrap().unwrap();
        sent.join().unwrap();
        assert_eq!(early, 0, "it waits for the start");
    });
    p.pass(b.right_now());
    p.pass(b.right_now() + 2 * WAKE_AFTER_MS);
    assert_eq!((b.stops(), b.done()), (1, (1, 0)), "nothing typed");
    assert_eq!(b.state(&row), Some(State::Stopped));
}

fn says_it_starts(b: &Both, when: &str) {
    for how in HOWS {
        let e = moved(b, how).expect_err(when);
        let said = (e.code, e.message.as_str());
        assert_eq!(said, (ErrorCode::Failed, SLOW), "{when}: {how}");
        assert_eq!(e.data.unwrap()["reason"], "moving", "{when}: {how}");
    }
}

#[test]
fn a_move_while_a_message_wakes_the_session_says_that_it_is_being_started() {
    let (b, asks) = both("move-wake", "done");
    let (row, mut p) = b.send();
    let now = b.right_now();
    std::thread::scope(|scope| {
        let sent = scope.spawn(move || p.pass(now));
        asks.recv_timeout(HELD).unwrap();
        let held = std::panic::AssertUnwindSafe(|| says_it_starts(&b, "during"));
        let said = std::panic::catch_unwind(held);
        b.go.send(()).unwrap();
        sent.join().unwrap();
        assert!(said.is_ok());
    });
    says_it_starts(&b, "right after");
    assert_eq!((b.stops(), b.done()), (0, (1, 1)));
    assert_eq!(b.state(&row), None);
}

#[test]
fn a_message_while_the_session_moves_starts_nothing() {
    for how in HOWS {
        for (to, typed) in [(OTHER_JOB, 0), (JOB, 1)] {
            let (b, asks) = both(&format!("wake-{}-{to}", how.len()), "done");
            *b.launcher.moves_to.lock().unwrap() = to.into();
            let (row, mut p) = b.send();
            let moving = &b;
            std::thread::scope(|scope| {
                let moves = scope.spawn(move || moved(moving, how));
                asks.recv_timeout(HELD).unwrap();
                p.pass(b.now());
                let seen = (b.done(), b.why());
                if to == JOB {
                    process_of_the_job(&b.claude);
                }
                b.go.send(()).unwrap();
                let id = moves.join().unwrap().unwrap();
                assert_eq!(id, json!({"jobId": to}), "{how}");
                assert_eq!(seen, ((0, 0), json!("waking")), "{how}: it waits");
            });
            p.pass(b.now() + 2_000);
            assert_eq!(b.done(), (0, typed), "{how} to {to}");
            let old = (to == OTHER_JOB).then_some(State::Stopped);
            assert_eq!(b.state(&row), old, "{how} to {to}: the old job's stop");
            assert_eq!(b.ops.stop_noted(JOB).is_some(), old.is_some(), "{how}");
            assert_eq!(b.ops.stop_noted(OTHER_JOB), None, "{how}: a new job");
        }
    }
}

#[test]
fn a_wake_past_its_gate_does_not_begin_while_the_session_moves() {
    let (b, asks) = both("wake-late", "done");
    let (ops, moving) = (&b.ops, &b);
    std::thread::scope(|scope| {
        let moves = scope.spawn(move || moved(moving, ops::SESSION_MOVE));
        asks.recv_timeout(HELD).unwrap();
        let ended = || ops.stop_noted(JOB).is_none();
        let wake = scope.spawn(move || ops.respawn_if(JOB, &now_ms, ended));
        std::thread::sleep(LOOK);
        let early = wake.is_finished();
        b.go.send(()).unwrap();
        b.go.send(()).unwrap();
        moves.join().unwrap().unwrap();
        assert!(!early, "it waits for the move");
        assert_eq!(wake.join().unwrap().unwrap(), Respawned::NotEnded);
    });
    assert_eq!(b.done(), (0, 0));
}

#[test]
fn a_stop_that_fails_is_kept_only_when_nothing_runs() {
    for runs in [true, false] {
        let (b, _asks) = both(&format!("stop-fails-{runs}"), "done");
        if runs {
            process_of_the_job(&b.claude);
        }
        b.launcher.stops_fail.store(true, Ordering::SeqCst);
        stop(&b.ops).unwrap_err();
        assert_eq!(b.ops.stop_noted(JOB).is_none(), runs, "runs: {runs}");
        let (row, mut p) = b.send();
        p.pass(b.right_now());
        let shown = (!runs).then_some(State::Stopped);
        assert_eq!((b.done().0, b.state(&row)), (0, shown), "runs: {runs}");
    }
}

#[test]
fn a_move_whose_stop_fails_leaves_the_session_as_it_was() {
    for pressed in [false, true] {
        let (b, _asks) = both(&format!("move-fails-{pressed}"), "done");
        if pressed {
            stop(&b.ops).unwrap();
        }
        let before = b.ops.stop_noted(JOB);
        assert_eq!(before.is_some(), pressed);
        b.launcher.stops_fail.store(true, Ordering::SeqCst);
        for how in HOWS {
            moved(&b, how).unwrap_err();
            assert_eq!(b.ops.stop_noted(JOB), before, "{how}: no stop of its own");
        }
        let (row, mut p) = b.send();
        b.go.send(()).unwrap();
        p.pass(b.right_now());
        let shown = pressed.then_some(State::Stopped);
        let typed = usize::from(!pressed);
        assert_eq!((b.done(), b.state(&row)), ((typed, typed), shown));
    }
}

fn as_a_bot_does(b: &Both, words: &[&str]) {
    let launcher = NotingLauncher::new(b.ops.clone(), b.launcher.clone());
    let out = launcher.run(&Command::new(words), HELD).unwrap();
    assert_eq!(out.code, 0);
}

#[test]
fn a_stop_that_a_bot_runs_counts_like_the_users_and_ends_with_its_restart() {
    let (b, _asks) = both("bot-stop", "done");
    as_a_bot_does(&b, &["claude", "stop", JOB]);
    let (row, mut p) = b.send();
    p.pass(b.right_now());
    assert_eq!((b.done(), b.state(&row)), ((0, 0), Some(State::Stopped)));
    for (to, forgets) in [(OTHER_JOB, false), (JOB, true)] {
        *b.launcher.moves_to.lock().unwrap() = to.into();
        b.go.send(()).unwrap();
        as_a_bot_does(&b, &["claude", "--bg", "--resume", "a-conversation"]);
        assert_eq!(b.ops.stop_noted(JOB).is_none(), forgets, "to {to}");
    }
}

#[test]
fn a_stop_that_a_bot_runs_waits_for_a_start_and_wins() {
    let (b, asks) = both("bot-waits", "done");
    let (row, mut p) = b.send();
    let (now, both) = (b.now(), &b);
    std::thread::scope(|scope| {
        let sent = scope.spawn(move || p.pass(now));
        asks.recv_timeout(HELD).unwrap();
        let stops = scope.spawn(move || as_a_bot_does(both, &["claude", "stop", JOB]));
        std::thread::sleep(LOOK);
        let early = b.stops();
        b.go.send(()).unwrap();
        stops.join().unwrap();
        sent.join().unwrap();
        assert_eq!(early, 0, "it waits for the start");
    });
    let mut p = b.postmen.postman(JOB);
    p.pass(b.right_now());
    assert_eq!((b.done(), b.state(&row)), ((1, 0), Some(State::Stopped)));
}
