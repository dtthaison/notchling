use super::lifecycle_tests::{check_stream, failed, gated, rig_built, settled, LONG};
use super::race_tests::{ignoring, long_close, position};
use super::tests::{
    end_turn, methods, permission, pick, responder, responses, rig, rig_timed, say, started, until,
    Events, Rig,
};
use super::*;
use crate::tools::acp::fake::{FakeHandle, FakeSpawner};
use crate::tools::notchling_agent::Change;
use serde_json::json;
use std::sync::mpsc::channel;

#[test]
fn the_reply_to_a_replaced_permission_can_break_the_pipe() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    host.break_pipe();
    permission(&host, 8);
    rig.events.wait("Closed", |c| *c == Change::Closed);
    let all = settled(&rig);
    check_stream(&all);
    let shown = |rpc: &str| {
        let rpc = rpc.to_string();
        position(
            &rig.events,
            move |c| matches!(c, Change::Permission(p) if p.rpc_text() == rpc),
        )
    };
    assert!(shown("7") < shown("8"), "{all:?}");
    assert_eq!(
        all.iter()
            .filter(|c| matches!(c, Change::PermissionGone { .. }))
            .count(),
        2
    );
    assert!(!rig.runner.is_open(&id));
}

#[test]
fn a_permission_asked_before_the_session_loaded_is_cancelled_and_not_shown() {
    let rig = rig_timed(ignoring("session/load"), long_close());
    rig.runner.open("old", "/w").unwrap();
    let host = rig.spawner.spawned().remove(0);
    until("session/load", || !host.requests("session/load").is_empty());
    permission(&host, 7);
    until("the reply", || !responses(&host, 7).is_empty());
    assert_eq!(
        responses(&host, 7)[0]["result"],
        json!({"outcome": {"outcome": "cancelled"}})
    );
    assert!(rig.runner.permission("old").is_none());
    assert_eq!(settled(&rig), []);
    rig.runner.close("old");
    host.die(None);
}

#[test]
fn a_load_answered_after_close_announces_nothing() {
    let rig = rig_timed(ignoring("session/load"), long_close());
    std::thread::scope(|s| {
        let prompting = s.spawn(|| rig.runner.prompt("old", "/w", "x", "o", Delivery::Queue));
        until("a host", || !rig.spawner.spawned().is_empty());
        let host = rig.spawner.spawned().remove(0);
        until("session/load", || !host.requests("session/load").is_empty());
        rig.runner.close("old");
        let load = host.requests("session/load").remove(0);
        host.push(&json!({"jsonrpc": "2.0", "id": load["id"], "result": {}}));
        host.die(None);
        rig.events.wait("Closed", |c| *c == Change::Closed);
        assert!(prompting.join().unwrap().is_err());
        assert_eq!(settled(&rig), [Change::Closed]);
        assert!(host.requests("session/prompt").is_empty());
    });
}

#[test]
fn a_turn_ends_exactly_once_however_its_host_ends() {
    type End = fn(&Rig, &str, &FakeHandle);
    let ends: [(End, &str); 4] = [
        (|_, _, host| host.die(Some("boom")), "boom"),
        (|_, _, host| host.die(None), "Notchling Agent stopped."),
        (
            |rig, id, _| {
                let live = rig.runner.inner.host(id).unwrap();
                rig.runner.inner.finish(&live, Some("why".into()));
            },
            "why",
        ),
        (
            |rig, id, _| rig.runner.close(id),
            "Notchling Agent stopped.",
        ),
    ];
    for (end, why) in ends {
        let rig = rig();
        let (id, host) = started(&rig);
        say(&rig, &id, "go", "o1", Delivery::Queue);
        end(&rig, &id, &host);
        rig.events.wait("Closed", |c| *c == Change::Closed);
        assert!(host.killed());
        assert_eq!(
            settled(&rig),
            [
                Change::Started,
                Change::Working,
                failed(why),
                Change::Closed
            ]
        );
        assert!(!rig.runner.is_open(&id) && rig.runner.inner.lock_live().is_empty());
    }
}

#[test]
fn a_turn_that_ends_while_closing_ends_once_and_is_not_ended_again() {
    let rig = rig_timed(FakeSpawner::with_responder(responder()), long_close());
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    rig.runner.close(&id);
    assert!(rig.runner.is_working(&id));
    end_turn(&host);
    until("the turn to end", || !rig.runner.is_working(&id));
    host.die(None);
    rig.events.wait("Closed", |c| *c == Change::Closed);
    let ended = Change::TurnEnded {
        stop: Some("end_turn".into()),
        error: None,
    };
    assert_eq!(
        settled(&rig),
        [Change::Started, Change::Working, ended, Change::Closed]
    );
}

#[test]
fn a_host_finished_from_many_threads_closes_once() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    let inner = &rig.runner.inner;
    let live = inner.host(&id).unwrap();
    let won: usize = std::thread::scope(|s| {
        let dying = s.spawn(|| host.die(None));
        let finishing: Vec<_> = (0..8)
            .map(|_| s.spawn(|| usize::from(inner.finish(&live, None))))
            .collect();
        let closing = s.spawn(|| rig.runner.close(&id));
        dying.join().unwrap();
        closing.join().unwrap();
        finishing.into_iter().map(|t| t.join().unwrap()).sum()
    });
    assert!(won <= 1);
    rig.events.wait("Closed", |c| *c == Change::Closed);
    check_stream(&settled(&rig));
    assert!(host.killed() && inner.lock_live().is_empty());
}

#[test]
fn permissions_that_race_a_close_are_each_gone_once_before_closed() {
    for round in 0..12 {
        let rig = rig_timed(FakeSpawner::with_responder(responder()), long_close());
        let (id, host) = started(&rig);
        say(&rig, &id, "go", "o1", Delivery::Queue);
        std::thread::scope(|s| {
            s.spawn(|| {
                for rpc in 0..12 {
                    permission(&host, rpc);
                }
                host.die(None);
            });
            s.spawn(|| {
                for rpc in 0..12 {
                    let _ = rig
                        .runner
                        .answer_permission(&id, &rpc.to_string(), Some("yes"));
                    if rpc == round {
                        rig.runner.close(&id);
                    }
                    if rpc % 3 == 0 {
                        rig.runner.cancel(&id);
                        rig.runner.reap();
                    }
                }
            });
        });
        rig.events.wait("Closed", |c| *c == Change::Closed);
        check_stream(&settled(&rig));
        assert!(rig.runner.inner.lock_live().is_empty());
    }
}

#[test]
fn a_session_reopened_while_its_host_dies_starts_only_after_closed() {
    for _ in 0..12 {
        let rig = rig();
        say_loaded(&rig);
        let host = rig.spawner.spawned().remove(0);
        std::thread::scope(|s| {
            s.spawn(|| host.die(None));
            s.spawn(|| {
                until("a new host", || {
                    let _ = rig.runner.open("old", "/w");
                    rig.spawner.spawned().len() == 2
                });
            });
        });
        until("two starts", || {
            rig.events.count(|c| *c == Change::Started) == 2
        });
        let all = settled(&rig);
        let closed = all.iter().position(|c| *c == Change::Closed).unwrap();
        let again = all.iter().rposition(|c| *c == Change::Started).unwrap();
        assert!(host.killed() && closed < again, "{all:?}");
        assert_eq!(rig.runner.hosts(), ["old"]);
    }
}

fn say_loaded(rig: &Rig) {
    rig.runner.open("old", "/w").unwrap();
    rig.events.wait("Started", |c| *c == Change::Started);
}

#[test]
fn stdin_is_not_closed_under_a_prompt_that_is_still_being_written() {
    let (spawner, open) = gated("session/prompt");
    let rig = rig_timed(spawner, long_close());
    let (id, host) = started(&rig);
    std::thread::scope(|s| {
        let prompting = s.spawn(|| rig.runner.prompt(&id, "/work", "go", "o1", Delivery::Queue));
        until("the prompt", || !host.requests("session/prompt").is_empty());
        let closing = s.spawn(|| rig.runner.close(&id));
        std::thread::sleep(Duration::from_millis(60));
        assert!(!host.input_closed() && !host.killed());
        assert_eq!(rig.runner.open(&id, "/work"), Ok(()));
        open.send(()).unwrap();
        assert_eq!(prompting.join().unwrap(), Ok(Route::Prompt));
        closing.join().unwrap();
    });
    assert!(host.input_closed() && !host.killed());
    assert_eq!(
        rig.runner
            .prompt(&id, "/work", "more", "o2", Delivery::Queue),
        Err(RunError::Closing)
    );
    assert_eq!(host.requests("_notchling/queue").len(), 0);
    host.die(None);
}

#[test]
fn an_op_decides_only_once_the_write_before_it_is_on_the_pipe() {
    let (spawner, open) = gated("_notchling/take_back");
    let rig = rig_timed(spawner, long_close());
    let (id, host) = started(&rig);
    std::thread::scope(|s| {
        let taking = s.spawn(|| rig.runner.take_back(&id, "queued"));
        until("the take back", || {
            !host.requests("_notchling/take_back").is_empty()
        });
        let prompting = s.spawn(|| rig.runner.prompt(&id, "/work", "go", "o1", Delivery::Queue));
        std::thread::sleep(Duration::from_millis(60));
        assert!(!rig.runner.is_working(&id));
        assert!(host.requests("session/prompt").is_empty());
        open.send(()).unwrap();
        assert_eq!(prompting.join().unwrap(), Ok(Route::Prompt));
        assert_eq!(taking.join().unwrap(), Ok(true));
    });
    let methods = methods(&host);
    assert_eq!(
        methods[methods.len() - 2..],
        ["_notchling/take_back", "session/prompt"]
    );
    assert!(rig.runner.is_working(&id));
    host.die(None);
}

#[test]
fn a_cancel_is_written_after_the_prompt_it_cancels() {
    let (spawner, open) = gated("session/prompt");
    let rig = rig_timed(spawner, long_close());
    let (id, host) = started(&rig);
    std::thread::scope(|s| {
        let prompting = s.spawn(|| rig.runner.prompt(&id, "/work", "go", "o1", Delivery::Queue));
        until("the prompt", || !host.requests("session/prompt").is_empty());
        let cancelling = s.spawn(|| rig.runner.cancel(&id));
        std::thread::sleep(Duration::from_millis(30));
        assert!(host.requests("session/cancel").is_empty());
        open.send(()).unwrap();
        prompting.join().unwrap().unwrap();
        cancelling.join().unwrap();
    });
    let methods = methods(&host);
    assert_eq!(
        methods[methods.len() - 2..],
        ["session/prompt", "session/cancel"]
    );
    host.die(None);
}

#[test]
fn a_host_whose_pipe_stays_blocked_is_stopped_by_the_next_writer() {
    let (spawner, open) = gated("session/prompt");
    let rig = rig_built(spawner, long_close(), Duration::from_millis(250));
    let (id, host) = started(&rig);
    std::thread::scope(|s| {
        let prompting = s.spawn(|| rig.runner.prompt(&id, "/work", "go", "o1", Delivery::Queue));
        until("the prompt", || !host.requests("session/prompt").is_empty());
        rig.runner.cancel(&id);
        assert!(host.killed());
        assert!(!rig.runner.is_open(&id));
        open.send(()).unwrap();
        assert!(matches!(
            prompting.join().unwrap(),
            Err(RunError::Refused(_))
        ));
    });
    assert!(host.requests("session/cancel").is_empty());
    assert_eq!(
        settled(&rig),
        [
            Change::Started,
            Change::Working,
            failed("Notchling Agent didn't answer in time."),
            Change::Closed
        ]
    );
}

struct Locking {
    lock: Arc<Mutex<()>>,
    seen: Arc<Events>,
}

impl Sink for Locking {
    fn changed(&self, session: &str, change: Change) {
        drop(self.lock.lock().unwrap());
        assert!(change != Change::Working, "the sink panics on Working");
        self.seen.changed(session, change);
    }
}

#[test]
fn the_sink_runs_off_the_callers_stack_and_a_panic_in_it_loses_only_that_event() {
    let lock = Arc::new(Mutex::new(()));
    let seen = Arc::new(Events::default());
    let spawner = Arc::new(FakeSpawner::with_responder(responder()));
    let runner = Runner::new(
        spawner.clone(),
        Some("/fake/notchling".into()),
        Arc::new(Locking {
            lock: lock.clone(),
            seen: seen.clone(),
        }),
        Arc::new(|| 0.0),
        Timing::default(),
    );
    let (done, finished) = channel();
    std::thread::spawn(move || {
        let held = lock.lock().unwrap();
        let id = runner.start("/work", &pick()).unwrap();
        let route = runner.prompt(&id, "/work", "go", "o1", Delivery::Queue);
        drop(held);
        let _ = done.send((runner, id, route));
    });
    let (runner, id, route) = finished.recv_timeout(LONG).unwrap();
    assert_eq!(route, Ok(Route::Prompt));
    end_turn(&spawner.spawned().remove(0));
    seen.wait("TurnEnded", |c| matches!(c, Change::TurnEnded { .. }));
    assert_eq!(seen.all()[0], Change::Started);
    assert_eq!(seen.count(|c| *c == Change::Working), 0);
    assert!(runner.is_open(&id));
}

#[test]
fn the_sink_is_let_go_once_the_runner_and_its_hosts_are_gone() {
    let seen = Arc::new(Events::default());
    let spawner = Arc::new(FakeSpawner::with_responder(responder()));
    let runner = Runner::new(
        spawner.clone(),
        Some("/fake/notchling".into()),
        seen.clone(),
        Arc::new(|| 0.0),
        Timing::default(),
    );
    let id = runner.start("/work", &pick()).unwrap();
    let live = runner.inner.host(&id).unwrap();
    assert!(runner.inner.finish(&live, None));
    drop((live, runner));
    until("the sink to be let go", || Arc::strong_count(&seen) == 1);
    assert_eq!(seen.all(), [Change::Started, Change::Closed]);
}
