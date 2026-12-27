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

type Early = (Both, Receiver<()>, Row, Postman);

fn moved_early(tag: &str, how: &str, left: &'static str) -> Early {
    let (b, asks) = both(tag, "done");
    *b.launcher.moves_to.lock().unwrap() = JOB.into();
    *b.launcher.ends_as.lock().unwrap() = left;
    let (row, p) = b.send();
    b.go.send(()).unwrap();
    assert_eq!(moved(&b, how).unwrap(), json!({"jobId": JOB}), "{how}");
    (b, asks, row, p)
}

fn comes_up(b: &Both) {
    process_of_the_job(&b.claude);
    job_file(&b.claude, "working");
}

#[test]
fn a_message_right_after_a_move_waits_for_the_session_the_move_started() {
    for how in HOWS {
        for left in ["done", "stopped"] {
            let tag = format!("moved-{left}-{}", how.len());
            let (b, _asks, row, mut p) = moved_early(&tag, how, left);
            p.pass(b.right_now());
            assert_eq!(
                b.done(),
                (0, 0),
                "{how}, {left}: nothing starts or attaches"
            );
            let shown = (b.state(&row), b.why());
            let waits = (Some(State::Waiting), json!("waking"));
            assert_eq!(shown, waits, "{how}, {left}");
            comes_up(&b);
            p.pass(b.right_now() + 2_000);
            assert_eq!((b.done(), b.state(&row)), ((0, 1), None), "{how}, {left}");
        }
    }
}

#[test]
fn a_wake_past_its_gate_does_not_attach_to_a_session_that_was_just_moved() {
    let (b, _asks) = both("moved-late", "done");
    *b.launcher.moves_to.lock().unwrap() = JOB.into();
    let (row, mut p) = b.send();
    let typing = b.ops.typing_locks().for_job(JOB);
    let held = typing.lock().unwrap();
    let mut p = std::thread::scope(|scope| {
        let now = b.right_now();
        let passed = scope.spawn(move || {
            p.pass(now);
            p
        });
        while b.state(&row) != Some(State::Sending) {
            std::thread::sleep(Duration::from_millis(2));
        }
        b.go.send(()).unwrap();
        moved(&b, "model").unwrap();
        b.right_now();
        drop(held);
        passed.join().unwrap()
    });
    assert_eq!((b.done(), b.state(&row)), ((0, 0), Some(State::Waiting)));
    comes_up(&b);
    p.pass(b.right_now() + 60_000);
    assert_eq!((b.done(), b.state(&row)), ((0, 1), None));
}

#[test]
fn a_moved_session_that_never_comes_up_is_one_that_ended() {
    for (left, respawns) in [("done", 1), ("stopped", 0)] {
        let tag = format!("moved-gone-{left}");
        let (b, _asks, row, mut p) = moved_early(&tag, "model", left);
        p.pass(b.right_now());
        b.go.send(()).unwrap();
        b.clock.fetch_add(20_000, Ordering::SeqCst);
        p.pass(b.now());
        let shown = (respawns == 0).then_some(State::Stopped);
        assert_eq!((b.done(), b.state(&row)), ((respawns, respawns), shown));
    }
}

#[test]
fn a_moved_session_can_be_moved_again_once_it_is_up() {
    let (b, _asks, _row, _p) = moved_early("moved-twice", "model", "stopped");
    says_it_starts(&b, "before it is up");
    comes_up(&b);
    for how in HOWS {
        b.go.send(()).unwrap();
        assert_eq!(moved(&b, how).unwrap(), json!({"jobId": JOB}), "{how}");
        comes_up(&b);
    }
}

#[test]
fn a_stop_pressed_during_a_move_to_a_lane_stops_the_session_there() {
    for to in [JOB, OTHER_JOB] {
        for (by_bot, written) in [(false, true), (false, false), (true, false)] {
            let what = format!("{to}-{by_bot}-{written}");
            let (b, asks) = both(&format!("stop-lane-{what}"), "done");
            let lane = b._dir.0.join("lane-b");
            let path = lane.to_string_lossy().into_owned();
            let lanes = json!([{"name": "b", "path": path, "accountID": "acc-b",
                                "email": "b@example.com"}]);
            std::fs::write(b._dir.0.join("lanes.json"), lanes.to_string()).unwrap();
            *b.launcher.moves_to.lock().unwrap() = to.into();
            let (both, there) = (&b, json!({"id": "job-a", "to_config_dir": path}));
            std::thread::scope(|scope| {
                let moves = scope.spawn(move || both.ops.call(&app(), ops::SESSION_MOVE, &there));
                asks.recv_timeout(HELD).unwrap();
                let stops = scope.spawn(move || match by_bot {
                    true => as_a_bot_does(both, &["claude", "stop", JOB]),
                    false => drop(stop(&both.ops).unwrap()),
                });
                std::thread::sleep(LOOK);
                let early = both.stops();
                if written {
                    let at = iso8601(now_ms() + 1_000);
                    let up = json!({"state": "working", "sessionId": SESSION, "updatedAt": at});
                    record(&lane, to, &up);
                }
                both.go.send(()).unwrap();
                assert_eq!(moves.join().unwrap().unwrap(), json!({"jobId": to}));
                stops.join().unwrap();
                assert_eq!(early, 1, "{what}: it waits for the move");
            });
            let stopped = b.launcher.stopped.lock().unwrap().clone();
            let there = (to.to_string(), Some(path));
            assert_eq!(stopped, [(JOB.to_string(), None), there], "{what}");
            assert!(b.ops.stop_noted(to).is_some(), "{what}: the stop is kept");
        }
    }
}

#[test]
fn a_message_behind_another_waits_for_a_move_made_while_that_one_was_on_its_way() {
    for left in ["done", "stopped"] {
        let (b, _asks) = both(&format!("behind-{left}"), "working");
        comes_up(&b);
        *b.launcher.moves_to.lock().unwrap() = JOB.into();
        *b.launcher.ends_as.lock().unwrap() = left;
        let (first, mut p) = b.send();
        let behind = b.outbox.send(&SendArgs {
            id: "job-a".into(),
            text: "and then?".into(),
            clear_box: false,
            options: Some(json!({"model": "opus"})),
            via: Via::Chat,
        });
        let behind = behind.unwrap();
        b.go.send(()).unwrap();
        let (ops, clock) = (b.ops.clone(), b.clock.clone());
        let moves = move || {
            let args = json!({"id": "job-a", "model": "opus"});
            assert_eq!(ops.resume_session(&args).unwrap(), json!({"jobId": JOB}));
            clock.store(now_ms(), Ordering::SeqCst);
        };
        *b.script.during_wait.lock().unwrap() = Some(Box::new(moves));
        p.pass(b.now());
        *b.script.during_wait.lock().unwrap() = None;
        assert_eq!((b.done(), b.state(&first)), ((0, 1), None), "{left}");
        let waits = (Some(State::Waiting), json!("waking"));
        assert_eq!((b.state(&behind), b.why()), waits, "{left}");
        comes_up(&b);
        p.pass(b.right_now() + 2_000);
        assert_eq!((b.done().0, b.state(&behind)), (0, None), "{left}");
    }
}

#[test]
fn a_mark_from_a_moment_ahead_holds_and_one_from_far_ahead_does_not() {
    let (b, _asks) = both("ahead", "done");
    let marks = &b.ops.respawns;
    let holds = |at: i64| marks.still_starting(JOB, at, None).is_some();
    let at = 1_000_000;
    marks.moved(JOB, at, None, Some("lane-b".into()));
    marks.renamed("before", at, JOB);
    assert!(holds(at - 1), "read a moment before the move");
    assert!(holds(at - 60_000), "read before a slow delivery");
    assert_eq!(marks.moved_to(JOB, at - 1), Some(Some("lane-b".into())));
    assert_eq!(marks.goes_by("before", at - 1), JOB);
    assert!(holds(at) && holds(at + 14_999), "it is still there");
    assert!(!holds(at + 15_000));
    marks.moved(JOB, at, None, None);
    assert!(!holds(at - 60_001), "the clock was set back");
    assert!(!holds(at), "and it is forgotten");
}
