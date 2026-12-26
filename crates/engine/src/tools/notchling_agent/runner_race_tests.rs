use super::tests::{
    asked, permission, pick, responder, responses, rig, rig_timed, say, started, Events, Rig,
};
use super::*;
use crate::tools::acp::fake::{FakeSpawner, Responder};
use crate::tools::acp::{Spawned, Spawner};
use crate::tools::notchling_agent::Change;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

struct Slow {
    inner: Arc<FakeSpawner>,
    slow: Arc<AtomicBool>,
}

impl Spawner for Slow {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        if self.slow.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(150));
        }
        self.inner.spawn(program, args, folder)
    }
}

fn slow_runner(rig: &Rig) -> (Runner, Arc<AtomicBool>) {
    let slow = Arc::new(AtomicBool::new(false));
    let c = rig.clock.clone();
    let runner = Runner::new(
        Arc::new(Slow {
            inner: rig.spawner.clone(),
            slow: slow.clone(),
        }),
        Some("/fake/notchling".into()),
        rig.events.clone(),
        Arc::new(move || c.load(Ordering::SeqCst) as f64),
        Timing::default(),
    );
    (runner, slow)
}

fn live_count(runner: &Runner) -> usize {
    runner
        .inner
        .lock_live()
        .values()
        .filter(|l| l.lock().phase().open())
        .count()
}

pub(super) fn ignoring(method: &'static str) -> FakeSpawner {
    let good = responder();
    let wrapped: Responder = Arc::new(move |m, host| {
        if m["method"] != method {
            good(m, host);
        }
    });
    FakeSpawner::with_responder(wrapped)
}

pub(super) fn long_close() -> Timing {
    Timing {
        kill_after: 30.0,
        ..Timing::default()
    }
}

pub(super) fn until(what: &str, done: impl Fn() -> bool) {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(
            std::time::Instant::now() < end,
            "timed out waiting for {what}"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub(super) fn position(events: &Events, wanted: impl Fn(&Change) -> bool) -> usize {
    events.all().iter().position(wanted).unwrap()
}

fn two_starts(runner: &Runner) -> (Result<String, RunError>, Result<String, RunError>) {
    std::thread::scope(|s| {
        let a = s.spawn(|| runner.start("/work", &pick()));
        let b = s.spawn(|| runner.start("/work", &pick()));
        (a.join().unwrap(), b.join().unwrap())
    })
}

#[test]
fn two_concurrent_starts_at_seven_busy_hosts_leave_one_refused_and_never_nine() {
    let rig = rig();
    let (runner, slow) = slow_runner(&rig);
    for n in 0..7 {
        let id = runner.start("/work", &pick()).unwrap();
        runner
            .prompt(&id, "/work", "go", &format!("o{n}"), Delivery::Queue)
            .unwrap();
    }
    slow.store(true, Ordering::SeqCst);
    let (a, b) = two_starts(&runner);
    let refused = [&a, &b]
        .iter()
        .filter(|r| matches!(r, Err(RunError::Full(8))))
        .count();
    assert_eq!((a.is_ok() as usize + b.is_ok() as usize, refused), (1, 1));
    assert_eq!(live_count(&runner), 8);
    assert_eq!(rig.spawner.calls().len(), 8);
}

#[test]
fn two_concurrent_starts_at_eight_idle_hosts_evict_two_and_stay_at_eight() {
    let rig = rig();
    let (runner, slow) = slow_runner(&rig);
    for _ in 0..8 {
        rig.clock.fetch_add(10, Ordering::SeqCst);
        runner.start("/work", &pick()).unwrap();
    }
    slow.store(true, Ordering::SeqCst);
    let (a, b) = two_starts(&runner);
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(live_count(&runner), 8);
}

#[test]
fn a_duplicate_session_id_from_a_host_is_refused_and_the_first_host_is_kept() {
    let spawner = FakeSpawner::with_responder(Arc::new(|m, host| {
        let result = match m["method"].as_str() {
            Some("initialize") => json!({}),
            Some("session/new") => json!({"sessionId": "dup"}),
            _ => return,
        };
        host.push(&json!({"jsonrpc": "2.0", "id": m["id"], "result": result}));
    }));
    let rig = rig_timed(spawner, long_close());
    assert_eq!(rig.runner.start("/work", &pick()), Ok("dup".into()));
    assert!(rig.runner.start("/work", &pick()).is_err());
    let hosts = rig.spawner.spawned();
    assert!(!hosts[0].killed() && hosts[1].killed());
    assert_eq!(rig.runner.hosts(), ["dup"]);
}

#[test]
fn a_start_that_gets_no_session_times_out_and_never_announces_it() {
    let timing = Timing {
        load: 0.1,
        ..long_close()
    };
    let rig = rig_timed(ignoring("session/new"), timing);
    let refused = rig.runner.start("/work", &pick()).unwrap_err();
    assert!(refused.to_string().contains("in time"));
    let host = rig.spawner.spawned().remove(0);
    assert!(host.killed());
    let new = host.requests("session/new").remove(0);
    host.push(&json!({"jsonrpc": "2.0", "id": new["id"], "result": {"sessionId": "late"}}));
    assert!(rig.runner.hosts().is_empty());
    assert_eq!(rig.events.all(), []);
}

#[test]
fn a_host_that_never_loads_is_reaped_and_its_prompt_fails() {
    let rig = rig_timed(ignoring("session/load"), long_close());
    std::thread::scope(|s| {
        let prompting = s.spawn(|| rig.runner.prompt("old", "/w", "x", "o", Delivery::Queue));
        until("a host", || rig.runner.hosts().len() == 1);
        rig.clock.fetch_add(60, Ordering::SeqCst);
        rig.runner.reap();
        assert_eq!(rig.runner.hosts().len(), 1);
        rig.clock.fetch_add(1, Ordering::SeqCst);
        rig.runner.reap();
        let refused = prompting.join().unwrap().unwrap_err();
        assert!(refused.to_string().contains("in time"));
        rig.events.wait("Closed", |c| *c == Change::Closed);
        assert!(rig.runner.hosts().is_empty());
    });
}

#[test]
fn an_ask_with_no_answer_for_ten_minutes_is_answered_with_none() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    host.push(
        &json!({"jsonrpc": "2.0", "id": "q1", "method": "_notchling/ask",
        "params": {"question": "Which?", "options": []}}),
    );
    let shown = rig.events.wait("Ask", |c| matches!(c, Change::Ask { .. }));
    let Change::Ask { rpc_id: asked, .. } = shown else {
        panic!()
    };
    rig.clock.fetch_add(600, Ordering::SeqCst);
    rig.runner.reap();
    assert_eq!(rig.events.count(|c| matches!(c, Change::AskGone { .. })), 0);
    rig.clock.fetch_add(1, Ordering::SeqCst);
    rig.runner.reap();
    rig.events.wait("AskGone", |c| {
        *c == Change::AskGone {
            rpc_id: asked.clone(),
            answered: false,
        }
    });
    let sent: Vec<_> = host
        .written()
        .into_iter()
        .filter(|m| m["id"] == "q1" && m.get("method").is_none())
        .collect();
    let unanswered = json!({"_meta": {"notchling": {"unanswered": true}}});
    assert_eq!(sent[0]["result"], unanswered);
}

#[test]
fn a_host_that_exits_on_stdin_close_is_closed_without_waiting_for_the_kill() {
    let rig = rig_timed(FakeSpawner::with_responder(responder()), long_close());
    let (id, host) = started(&rig);
    rig.runner.close(&id);
    assert!(host.input_closed());
    assert_eq!(
        rig.runner.prompt(&id, "/work", "x", "o", Delivery::Queue),
        Err(RunError::Closing)
    );
    host.die(None);
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert!(rig.runner.hosts().is_empty());
}

#[test]
fn close_all_closes_every_host() {
    let rig = rig();
    let (_, a) = started(&rig);
    let (_, b) = started(&rig);
    rig.runner.close_all();
    assert!(a.input_closed() && b.input_closed());
    rig.events.wait("two Closed", |_| {
        rig.events.count(|c| *c == Change::Closed) == 2
    });
    assert!(rig.runner.hosts().is_empty());
}

#[test]
fn answering_none_cancels_the_permission() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    assert_eq!(
        rig.runner.answer_permission(&id, &asked(&rig, &id), None),
        Ok("cancelled".into())
    );
    assert_eq!(
        responses(&host, 7)[0]["result"],
        json!({"outcome": {"outcome": "cancelled"}})
    );
    rig.events.wait(
        "PermissionGone",
        |c| matches!(c, Change::PermissionGone { outcome, .. } if outcome == "cancelled"),
    );
}

#[test]
fn a_new_permission_replaces_the_old_one_in_order() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events.wait(
        "first",
        |c| matches!(c, Change::Permission(p) if p.rpc_text().starts_with("7~")),
    );
    permission(&host, 8);
    rig.events.wait(
        "second",
        |c| matches!(c, Change::Permission(p) if p.rpc_text().starts_with("8~")),
    );
    let ev = &rig.events;
    let first = position(
        ev,
        |c| matches!(c, Change::Permission(p) if p.rpc_text().starts_with("7~")),
    );
    let gone = position(
        ev,
        |c| matches!(c, Change::PermissionGone { rpc_id, .. } if rpc_id.starts_with("7~")),
    );
    let second = position(
        ev,
        |c| matches!(c, Change::Permission(p) if p.rpc_text().starts_with("8~")),
    );
    assert!(first < gone && gone < second);
    until("the reply", || !responses(&host, 7).is_empty());
    assert_eq!(
        responses(&host, 7)[0]["result"],
        json!({"outcome": {"outcome": "cancelled"}, "_meta": {"notchling": {"unanswered": true}}})
    );
    assert!(asked(&rig, &id).starts_with("8~"));
}

#[test]
fn a_permission_that_arrives_while_closing_is_dropped() {
    let rig = rig_timed(FakeSpawner::with_responder(responder()), long_close());
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    rig.runner.close(&id);
    permission(&host, 9);
    host.push(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s0",
        "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "x"}}}}));
    rig.events.wait("Chunk", |c| *c == Change::Chunk);
    assert_eq!(rig.events.count(|c| matches!(c, Change::Permission(_))), 0);
    assert!(rig.runner.permission(&id).is_none());
    host.die(None);
}

#[test]
fn the_gone_event_comes_before_the_reply_that_breaks_the_pipe() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    host.break_pipe();
    let rpc = asked(&rig, &id);
    rig.runner
        .answer_permission(&id, &rpc, Some("yes"))
        .unwrap();
    rig.events.wait("Closed", |c| *c == Change::Closed);
    let ev = &rig.events;
    let gone = position(ev, |c| matches!(c, Change::PermissionGone { .. }));
    let closed = position(ev, |c| *c == Change::Closed);
    assert!(gone < closed);
}

#[test]
fn a_load_that_finishes_after_close_fails_the_prompt_and_never_announces() {
    let rig = rig_timed(ignoring("session/load"), long_close());
    std::thread::scope(|s| {
        let prompting = s.spawn(|| rig.runner.prompt("old", "/w", "x", "o", Delivery::Queue));
        until("a host", || !rig.spawner.spawned().is_empty());
        let host = rig.spawner.spawned().remove(0);
        until("session/load", || !host.requests("session/load").is_empty());
        rig.runner.close("old");
        let load = host.requests("session/load").remove(0);
        host.push(&json!({"jsonrpc": "2.0", "id": load["id"], "result": {}}));
        assert_eq!(prompting.join().unwrap(), Err(RunError::Closing));
        assert_eq!(rig.events.count(|c| *c == Change::Started), 0);
        assert!(host.requests("session/prompt").is_empty());
        host.die(None);
    });
}

#[test]
fn cancel_on_a_closing_host_does_not_write_and_so_does_not_kill_it() {
    let rig = rig_timed(FakeSpawner::with_responder(responder()), long_close());
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    rig.runner.close(&id);
    rig.runner.cancel(&id);
    assert!(!host.killed());
    host.die(None);
}
