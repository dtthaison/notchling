pub(super) use super::race_tests::until;
use super::*;
use crate::tools::acp::fake::{FakeHandle, FakeSpawner};
use crate::tools::notchling_agent::Change;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Events(pub(super) Mutex<Vec<(String, Change)>>);

impl Sink for Events {
    fn changed(&self, session: &str, change: Change) {
        self.0.lock().unwrap().push((session.to_string(), change));
    }
}

impl Events {
    pub(super) fn all(&self) -> Vec<Change> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|(_, c)| c.clone())
            .collect()
    }

    pub(super) fn wait(&self, what: &str, pred: impl Fn(&Change) -> bool) -> Change {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(found) = self.all().into_iter().find(|c| pred(c)) {
                return found;
            }
            assert!(
                Instant::now() < end,
                "timed out waiting for {what}: {:?}",
                self.all()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn count(&self, pred: impl Fn(&Change) -> bool) -> usize {
        self.all().iter().filter(|c| pred(c)).count()
    }
}

pub(super) struct Rig {
    pub(super) runner: Runner,
    pub(super) events: Arc<Events>,
    pub(super) spawner: Arc<FakeSpawner>,
    pub(super) clock: Arc<AtomicU64>,
}

pub(super) fn options(current: &str) -> Value {
    json!([{"id": "model", "name": "Model", "type": "select", "currentValue": current,
        "options": [{"value": "a", "name": "A"}, {"value": "b", "name": "B"}]}])
}

pub(super) fn responder() -> crate::tools::acp::fake::Responder {
    let next = Arc::new(AtomicUsize::new(0));
    Arc::new(move |message: &Value, host: &FakeHandle| {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
            return;
        };
        if method == "session/prompt" {
            if let Some(outbox) = message["params"]["_meta"]["outbox"].as_str() {
                host.push(&json!({"jsonrpc": "2.0", "method": "_notchling/accepted",
                    "params": {"sessionId": message["params"]["sessionId"], "outbox": outbox}}));
            }
            return;
        }
        let result = match method {
            "initialize" => json!({}),
            "session/new" => json!({
                "sessionId": format!("s{}", next.fetch_add(1, Ordering::SeqCst)),
                "configOptions": options("a"),
            }),
            "session/load" => json!({"configOptions": options("a")}),
            "_notchling/take_back" => json!({"taken": message["params"]["outbox"] == "queued"}),
            "_notchling/queue" | "_notchling/steer" | "session/set_config_option" => json!({}),
            _ => return,
        };
        host.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    })
}

pub(super) fn rig() -> Rig {
    rig_with(FakeSpawner::with_responder(responder()))
}

pub(super) fn rig_with(spawner: FakeSpawner) -> Rig {
    let timing = Timing {
        kill_after: 0.05,
        ..Timing::default()
    };
    rig_timed(spawner, timing)
}

pub(super) fn rig_timed(spawner: FakeSpawner, timing: Timing) -> Rig {
    let spawner = Arc::new(spawner);
    let events = Arc::new(Events::default());
    let clock = Arc::new(AtomicU64::new(1_000));
    let c = clock.clone();
    let runner = Runner::new(
        spawner.clone(),
        Some("/fake/notchling".into()),
        events.clone(),
        Arc::new(move || c.load(Ordering::SeqCst) as f64),
        timing,
    );
    Rig {
        runner,
        events,
        spawner,
        clock,
    }
}

pub(super) fn pick() -> Pick {
    Pick {
        endpoint: "local".into(),
        model: Some("m1".into()),
        mode: Some("ask".into()),
        ..Pick::default()
    }
}

pub(super) fn started(rig: &Rig) -> (String, FakeHandle) {
    let id = rig.runner.start("/work", &pick()).unwrap();
    let host = rig.spawner.spawned().pop().unwrap();
    (id, host)
}

pub(super) fn say(rig: &Rig, id: &str, text: &str, outbox: &str, delivery: Delivery) -> Route {
    rig.runner
        .prompt(id, "/work", text, outbox, delivery)
        .unwrap()
}

pub(super) fn methods(host: &FakeHandle) -> Vec<String> {
    host.written()
        .iter()
        .filter_map(|m| m["method"].as_str().map(String::from))
        .collect()
}

pub(super) fn end_turn(host: &FakeHandle) {
    let prompt = host.requests("session/prompt").pop().unwrap();
    host.push(&json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}));
}

pub(super) fn permission(host: &FakeHandle, rpc: i64) {
    host.push(
        &json!({"jsonrpc": "2.0", "id": rpc, "method": "session/request_permission",
        "params": {"toolCall": {"toolCallId": "t1", "title": "Edit a.rs", "kind": "edit"},
            "options": [
                {"optionId": "yes", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}}),
    );
}

pub(super) fn asked(rig: &Rig, id: &str) -> String {
    rig.runner.permission(id).unwrap().rpc_text()
}

pub(super) fn responses(host: &FakeHandle, rpc: i64) -> Vec<Value> {
    host.written()
        .into_iter()
        .filter(|m| m["id"] == rpc && m.get("method").is_none())
        .collect()
}

#[test]
fn start_initializes_then_makes_a_session_with_the_pick() {
    let rig = rig();
    let (id, host) = started(&rig);
    assert_eq!(id, "s0");
    let (program, args, folder) = rig.spawner.calls().remove(0);
    assert_eq!(
        (program.as_str(), args, folder.as_str()),
        (
            "/fake/notchling",
            vec!["agent".to_string(), "acp".to_string()],
            "/work"
        )
    );
    assert_eq!(methods(&host), ["initialize", "session/new"]);
    let new = &host.requests("session/new")[0]["params"];
    assert_eq!(new["cwd"], "/work");
    assert_eq!(
        new["_meta"],
        json!({"endpoint": "local", "model": "m1", "mode": "ask"})
    );
    rig.events.wait("Started", |c| *c == Change::Started);
    assert!(rig.runner.is_open("s0") && !rig.runner.is_working("s0"));
    assert_eq!(rig.runner.config("s0")[0].current, "a");
}

#[test]
fn a_missing_binary_and_a_refused_spawn_fail_to_start() {
    let rig = rig();
    let bare = Runner::new(
        rig.spawner.clone(),
        None,
        rig.events.clone(),
        Arc::new(|| 0.0),
        Timing::default(),
    );
    assert_eq!(bare.start("/w", &pick()), Err(RunError::NoBinary));
    rig.spawner.refuse_with("no such file");
    assert!(matches!(
        rig.runner.start("/w", &pick()),
        Err(RunError::Start(why)) if why.contains("no such file")
    ));
    assert!(rig.runner.hosts().is_empty());
}

#[test]
fn a_prompt_to_an_idle_host_sends_session_prompt_and_the_turn_ends() {
    let rig = rig();
    let (id, host) = started(&rig);
    assert_eq!(say(&rig, &id, "hi", "o1", Delivery::Queue), Route::Prompt);
    let sent = &host.requests("session/prompt")[0]["params"];
    assert_eq!(sent["sessionId"], "s0");
    assert_eq!(sent["prompt"][0]["text"], "hi");
    assert_eq!(sent["_meta"]["outbox"], "o1");
    assert!(rig.runner.is_working(&id));
    rig.events.wait("Working", |c| *c == Change::Working);
    end_turn(&host);
    let ended = rig
        .events
        .wait("TurnEnded", |c| matches!(c, Change::TurnEnded { .. }));
    assert_eq!(
        ended,
        Change::TurnEnded {
            stop: Some("end_turn".into()),
            error: None
        }
    );
    assert!(!rig.runner.is_working(&id));
}

#[test]
fn a_prompt_while_working_queues_or_steers_and_never_starts_a_second_turn() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "first", "o1", Delivery::Queue);
    assert_eq!(say(&rig, &id, "later", "o2", Delivery::Queue), Route::Queue);
    assert_eq!(say(&rig, &id, "now", "o3", Delivery::Steer), Route::Steer);
    let queued = &host.requests("_notchling/queue")[0]["params"];
    assert_eq!(
        (queued["text"].as_str(), queued["outbox"].as_str()),
        (Some("later"), Some("o2"))
    );
    let steered = &host.requests("_notchling/steer")[0]["params"];
    assert_eq!(
        (steered["text"].as_str(), steered["outbox"].as_str()),
        (Some("now"), Some("o3"))
    );
    assert_eq!(host.requests("session/prompt").len(), 1);
}

#[test]
fn a_prompt_with_no_host_spawns_loads_then_prompts() {
    let rig = rig();
    let route = rig
        .runner
        .prompt("old", "/w", "hello", "o1", Delivery::Queue)
        .unwrap();
    assert_eq!(route, Route::Prompt);
    rig.events.wait("Working", |c| *c == Change::Working);
    let host = rig.spawner.spawned().remove(0);
    until("session/prompt", || methods(&host).len() == 3);
    assert_eq!(
        methods(&host),
        ["initialize", "session/load", "session/prompt"]
    );
    assert_eq!(
        host.requests("session/load")[0]["params"]["sessionId"],
        "old"
    );
    assert_eq!(
        host.requests("session/prompt")[0]["params"]["prompt"][0]["text"],
        "hello"
    );
}

#[test]
fn a_host_that_fails_to_load_refuses_the_prompt_and_closes() {
    let good = responder();
    let rig = rig_with(FakeSpawner::with_responder(Arc::new(move |m, host| {
        if m["method"] == "session/load" {
            host.push(&json!({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32000, "message": "no such session"}}));
        } else {
            good(m, host);
        }
    })));
    assert_eq!(
        rig.runner.prompt("old", "/w", "x", "o", Delivery::Queue),
        Err(RunError::Refused("no such session".into()))
    );
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert!(rig.runner.hosts().is_empty());
    assert!(rig.spawner.spawned()[0]
        .requests("session/prompt")
        .is_empty());
}

#[test]
fn cancel_notifies_the_host_only_while_working() {
    let rig = rig();
    let (id, host) = started(&rig);
    rig.runner.cancel(&id);
    assert!(host.requests("session/cancel").is_empty());
    say(&rig, &id, "go", "o1", Delivery::Queue);
    rig.runner.cancel(&id);
    assert_eq!(
        host.requests("session/cancel")[0]["params"]["sessionId"],
        "s0"
    );
}

#[test]
fn an_idle_host_is_reaped_but_a_working_one_is_not() {
    let rig = rig();
    let (idle, idle_host) = started(&rig);
    let (busy, _busy_host) = started(&rig);
    say(&rig, &busy, "go", "o1", Delivery::Queue);
    rig.clock.fetch_add(599, Ordering::SeqCst);
    rig.runner.reap();
    assert!(!idle_host.input_closed());
    rig.clock.fetch_add(2, Ordering::SeqCst);
    rig.runner.reap();
    assert!(idle_host.input_closed(), "stdin closes first");
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert!(idle_host.killed(), "killed after the grace");
    assert!(!rig.runner.is_open(&idle));
    assert!(rig.runner.is_open(&busy));
}

#[test]
fn the_ninth_host_closes_the_oldest_idle_one() {
    let rig = rig();
    let mut hosts = Vec::new();
    for _ in 0..8 {
        rig.clock.fetch_add(10, Ordering::SeqCst);
        hosts.push(started(&rig));
    }
    say(&rig, &hosts[0].0, "go", "o1", Delivery::Queue);
    rig.clock.fetch_add(10, Ordering::SeqCst);
    let (ninth, _) = started(&rig);
    assert_eq!(ninth, "s8");
    assert!(
        !hosts[0].1.input_closed(),
        "a working host is never evicted"
    );
    assert!(hosts[1].1.input_closed(), "the oldest idle one closes");
    assert!(!hosts[2].1.input_closed());
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert!(!rig.runner.is_open("s1"));
    assert_eq!(rig.runner.hosts().len(), 8);
}

#[test]
fn with_every_host_busy_the_ninth_is_refused() {
    let rig = rig();
    for n in 0..8 {
        let (id, _) = started(&rig);
        say(&rig, &id, "go", &format!("o{n}"), Delivery::Queue);
    }
    let refused = rig.runner.start("/work", &pick()).unwrap_err();
    assert_eq!(refused, RunError::Full(8));
    assert_eq!(refused.to_string(), "8 sessions are running");
    assert_eq!(rig.spawner.calls().len(), 8);
}

#[test]
fn a_host_that_dies_mid_turn_ends_the_turn_and_closes() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    host.die(Some("boom"));
    rig.events.wait("Closed", |c| *c == Change::Closed);
    let ended = rig
        .events
        .wait("TurnEnded", |c| matches!(c, Change::TurnEnded { .. }));
    assert!(matches!(ended, Change::TurnEnded { error: Some(_), .. }));
    assert!(!rig.runner.is_open(&id) && !rig.runner.is_working(&id));
    assert_eq!(rig.events.count(|c| *c == Change::Closed), 1);
}

#[test]
fn the_first_answer_to_a_permission_wins() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    let shown = rig
        .events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    let Change::Permission(p) = shown else {
        panic!()
    };
    assert!(p.rpc_text().starts_with("7~"));
    let rpc = p.rpc_text();
    assert_eq!(
        rig.runner.answer_permission(&id, &rpc, Some("yes")),
        Ok("allow_once".into())
    );
    assert!(matches!(
        rig.runner.answer_permission(&id, &rpc, Some("no")),
        Err(RunError::Refused(_))
    ));
    let sent = responses(&host, 7);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0]["result"]["outcome"],
        json!({"outcome": "selected", "optionId": "yes"})
    );
    rig.events.wait(
        "PermissionGone",
        |c| matches!(c, Change::PermissionGone { outcome, .. } if outcome == "allow_once"),
    );
    assert!(rig.runner.permission(&id).is_none());
}

#[test]
fn an_answer_that_is_not_an_option_is_refused_and_keeps_the_prompt_waiting() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    let rpc = asked(&rig, &id);
    assert!(rig
        .runner
        .answer_permission(&id, &rpc, Some("maybe"))
        .is_err());
    assert!(rig.runner.answer_permission(&id, "8", Some("yes")).is_err());
    assert!(rig.runner.permission(&id).is_some());
    assert!(responses(&host, 7).is_empty());
}

#[test]
fn a_permission_with_no_answer_for_ten_minutes_is_denied() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    let rpc = asked(&rig, &id);
    rig.clock.fetch_add(600, Ordering::SeqCst);
    rig.runner.reap();
    assert!(responses(&host, 7).is_empty(), "not yet at ten minutes");
    rig.clock.fetch_add(1, Ordering::SeqCst);
    rig.runner.reap();
    let sent = responses(&host, 7);
    assert_eq!(
        sent[0]["result"]["outcome"],
        json!({"outcome": "selected", "optionId": "no"})
    );
    assert_eq!(sent[0]["result"]["_meta"]["notchling"]["unanswered"], true);
    rig.events.wait(
        "PermissionGone",
        |c| matches!(c, Change::PermissionGone { outcome, .. } if outcome == "timeout"),
    );
    assert!(rig
        .runner
        .answer_permission(&id, &rpc, Some("yes"))
        .is_err());
    assert_eq!(responses(&host, 7).len(), 1);
}

#[test]
fn a_turn_that_ends_clears_a_waiting_permission() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    end_turn(&host);
    rig.events
        .wait("TurnEnded", |c| matches!(c, Change::TurnEnded { .. }));
    rig.events.wait("PermissionGone", |c| {
        matches!(c, Change::PermissionGone { .. })
    });
    assert!(rig.runner.permission(&id).is_none());
}

#[test]
fn cancel_answers_a_waiting_permission_as_cancelled() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    rig.runner.cancel(&id);
    assert_eq!(
        responses(&host, 7)[0]["result"]["outcome"],
        json!({"outcome": "cancelled"})
    );
    assert_eq!(host.requests("session/cancel").len(), 1);
}

#[test]
fn a_question_with_no_answer_in_time_is_marked_as_unanswered() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    let asking = r#"{"jsonrpc": "2.0", "id": "q1", "method": "_notchling/ask",
        "params": {"question": "Which file?", "options": []}}"#;
    host.push(&serde_json::from_str(asking).unwrap());
    rig.events.wait("Ask", |c| matches!(c, Change::Ask { .. }));
    rig.clock.fetch_add(601, Ordering::SeqCst);
    rig.runner.reap();
    let sent: Vec<Value> = host
        .written()
        .into_iter()
        .filter(|m| m["id"] == "q1" && m.get("method").is_none())
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["result"]["_meta"]["notchling"]["unanswered"], true);
}

fn withdraw(host: &FakeHandle, kind: &str, call: &str, reason: &str) {
    let params = [("sessionId", "s0"), ("kind", kind)]
        .into_iter()
        .chain([("toolCallId", call), ("reason", reason)])
        .collect::<std::collections::BTreeMap<_, _>>();
    host.push(
        &json!({"jsonrpc": "2.0", "method": "_notchling/prompt_withdrawn", "params": params}),
    );
}

#[test]
fn a_withdrawn_prompt_goes_without_a_reply_and_only_its_own() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    permission(&host, 7);
    rig.events
        .wait("Permission", |c| matches!(c, Change::Permission(_)));
    withdraw(&host, "permission", "t0", "timeout");
    withdraw(&host, "ask", "t1", "timeout");
    withdraw(&host, "permission", "t1", "cancelled");
    rig.events.wait(
        "PermissionGone",
        |c| matches!(c, Change::PermissionGone { outcome, .. } if outcome == "cancelled"),
    );
    assert!(rig.runner.permission(&id).is_none());
    assert!(responses(&host, 7).is_empty());

    let asking = r#"{"jsonrpc": "2.0", "id": "q1", "method": "_notchling/ask",
        "params": {"toolCallId": "t2", "question": "Which?", "options": []}}"#;
    host.push(&serde_json::from_str(asking).unwrap());
    let Change::Ask { rpc_id: asked, .. } =
        rig.events.wait("Ask", |c| matches!(c, Change::Ask { .. }))
    else {
        panic!()
    };
    withdraw(&host, "ask", "t1", "cancelled");
    withdraw(&host, "permission", "t2", "cancelled");
    withdraw(&host, "ask", "t2", "cancelled");
    rig.events.wait("AskGone", |c| {
        *c == Change::AskGone {
            rpc_id: asked.clone(),
            answered: false,
        }
    });
    assert!(rig.runner.answer_ask(&id, &asked, Some("late")).is_err());
    assert!(!host.written().iter().any(|m| m["id"] == "q1"));
}

#[test]
fn an_ask_is_shown_answered_once_and_gone() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    host.push(
        &json!({"jsonrpc": "2.0", "id": "q1", "method": "_notchling/ask",
        "params": {"question": "Which file?", "options": ["a.rs", "b.rs"]}}),
    );
    let shown = rig.events.wait("Ask", |c| matches!(c, Change::Ask { .. }));
    let Change::Ask {
        rpc_id: asked,
        question,
        options,
    } = shown
    else {
        panic!()
    };
    assert!(asked.starts_with("q1~"));
    assert_eq!(question, "Which file?");
    assert_eq!(options, ["a.rs", "b.rs"]);
    assert_eq!(rig.runner.answer_ask(&id, &asked, Some("a.rs")), Ok(()));
    assert!(rig.runner.answer_ask(&id, &asked, Some("b.rs")).is_err());
    let sent: Vec<Value> = host
        .written()
        .into_iter()
        .filter(|m| m["id"] == "q1" && m.get("method").is_none())
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["result"], json!({"answer": "a.rs"}));
    rig.events.wait("AskGone", |c| {
        *c == Change::AskGone {
            rpc_id: asked.clone(),
            answered: true,
        }
    });
}

#[test]
fn take_back_asks_the_host_and_reports_whether_it_took_the_message() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    say(&rig, &id, "later", "queued", Delivery::Queue);
    assert_eq!(rig.runner.take_back(&id, "queued"), Ok(true));
    assert_eq!(rig.runner.take_back(&id, "delivered"), Ok(false));
    assert_eq!(
        host.requests("_notchling/take_back")[0]["params"]["outbox"],
        "queued"
    );
    assert!(rig.runner.take_back("nobody", "queued").is_err());
}

#[test]
fn set_option_checks_the_value_then_asks_the_host() {
    let rig = rig();
    let (id, host) = started(&rig);
    assert!(rig.runner.set_option(&id, "model", "zzz").is_err());
    assert!(rig.runner.set_option(&id, "nope", "a").is_err());
    assert!(host.requests("session/set_config_option").is_empty());
    rig.runner.set_option(&id, "model", "b").unwrap();
    let sent = &host.requests("session/set_config_option")[0]["params"];
    assert_eq!(
        (
            sent["sessionId"].as_str(),
            sent["configId"].as_str(),
            sent["value"].as_str()
        ),
        (Some("s0"), Some("model"), Some("b"))
    );
    assert_eq!(rig.runner.config(&id)[0].current, "b");
    rig.events.wait("Config", |c| *c == Change::Config);
}

#[test]
fn a_config_update_from_the_host_changes_the_options() {
    let rig = rig();
    let (id, host) = started(&rig);
    host.push(
        &json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s0",
        "update": {"sessionUpdate": "config_option_update", "configOptions": options("b")}}}),
    );
    rig.events.wait("Config", |c| *c == Change::Config);
    assert_eq!(rig.runner.config(&id)[0].current, "b");
}

#[test]
fn close_shuts_stdin_first_then_kills_a_host_that_stays() {
    let rig = rig();
    let (id, host) = started(&rig);
    rig.runner.close(&id);
    assert!(host.input_closed());
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert!(host.killed());
}

#[test]
fn a_restarted_process_never_repeats_a_question_id() {
    let rig = rig();
    let (id, host) = started(&rig);
    say(&rig, &id, "go", "o1", Delivery::Queue);
    let ask = |host: &FakeHandle| {
        host.push(
            &json!({"jsonrpc": "2.0", "id": 7, "method": "_notchling/ask",
            "params": {"question": "Which file?", "options": ["a.rs", "b.rs"]}}),
        );
    };
    let asked = || {
        let mut ids = Vec::new();
        for change in rig.events.all() {
            if let Change::Ask { rpc_id, .. } = change {
                ids.push(rpc_id);
            }
        }
        ids
    };
    ask(&host);
    until("the first question", || asked().len() == 1);
    let first = asked()[0].clone();
    assert_eq!(rig.runner.answer_ask(&id, &first, Some("a.rs")), Ok(()));
    host.die(None);
    until("the process to end", || !rig.runner.is_open(&id));
    say(&rig, &id, "again", "o2", Delivery::Queue);
    let host = rig.spawner.spawned().pop().unwrap();
    until("the new process's prompt", || {
        !host.requests("session/prompt").is_empty()
    });
    ask(&host);
    until("the second question", || asked().len() == 2);
    let second = asked()[1].clone();
    assert_ne!(second, first);
    assert!(rig.runner.answer_ask(&id, &first, Some("b.rs")).is_err());
    assert_eq!(rig.runner.answer_ask(&id, &second, Some("b.rs")), Ok(()));
}
