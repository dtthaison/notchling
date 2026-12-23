use super::*;
use crate::acting_ops_tests::app;
use crate::op_group::OpGroup;
use notchling_engine::outbox::{QUEUE_LINE_MS, UNSURE_HOLD_MS, VERIFY_LOOK_MS};
use notchling_engine::sessions::AgentGroup;

const TYPED: &str = "! sleep 110 && echo done";
const COMMAND: &str = "sleep 110 && echo done";

fn ran(ms: i64, command: &str) -> String {
    json!({"type": "user", "message": {"role": "user",
        "content": format!("<bash-input>{command}</bash-input>")}, "uuid": "b",
        "timestamp": stamp(ms), "sessionId": "s-1", "cwd": "/work/demo"})
    .to_string()
}

fn works(e: &Env, working: bool) {
    let mut agent = e.r.files.row(IDLE).unwrap();
    agent.group = match working {
        true => AgentGroup::Working,
        false => AgentGroup::Completed,
    };
    e.r.files.put(IDLE, agent);
    e.r.files
        .set_status(IDLE, if working { "busy" } else { "idle" });
}

fn busy_from_enter(e: &Env) {
    let files = e.r.files.clone();
    e.at(200, move || files.set_status(IDLE, "busy"));
}

fn resend(e: &Env, id: &str) {
    let said = e.r.ops.call(&app(), "outbox.resend", &json!({"id": id}));
    assert_eq!(said.unwrap()["state"], "queued");
}

fn was_sent(e: &Env, id: &str) {
    assert_eq!(e.state(id), None);
    let gone = e.r.room.named("outbox.removed");
    assert_eq!(gone.last().unwrap()["why"], "sent");
}

#[test]
fn a_command_that_runs_for_minutes_is_held_by_the_session_until_its_line_comes() {
    let e = env(true);
    let row = e.r.send("job-idle", TYPED);
    busy_from_enter(&e);
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    let held = e.r.row(&row.id).unwrap();
    assert_eq!((held.state, held.why), (State::InQueue, None));
    assert_eq!(held.updated_ms, T0 + QUEUE_LINE_MS, "told within seconds");
    let wire = crate::outbox_rows::wire(&held, 1, None, None);
    assert_eq!(
        wire["attemptMs"],
        json!(T0),
        "Chat shows since when it runs"
    );
    for ms in [6_000, 31_000, 61_000, 119_000] {
        postman.pass(e.r.at(T0 + ms));
        assert_eq!(e.state(&row.id), Some((State::InQueue, None)), "{ms}");
    }
    append(&e.path, &[ran(200, COMMAND)]);
    e.r.files.set_status(IDLE, "shell");
    postman.pass(e.r.at(T0 + 121_000));
    was_sent(&e, &row.id);
    assert_eq!(e.r.returns(), 1);
    assert!(!e.told().iter().any(|then| then == "unsure"));
}

#[test]
fn a_retry_of_a_command_that_went_in_never_runs_it_again() {
    let e = env(true);
    let (id, mut postman) = e.unsure(TYPED);
    works(&e, true);
    e.r.at(T0 + 49_000);
    resend(&e, &id);
    for ms in [50_000, 60_000, 90_000, 119_000] {
        postman.pass(e.r.at(T0 + ms));
        let (state, _) = e.state(&id).expect("still waits");
        assert!(matches!(state, State::Queued | State::Waiting), "{state:?}");
        assert_eq!(e.r.returns(), 1, "nothing is typed while the session works");
    }
    append(&e.path, &[ran(200, COMMAND)]);
    postman.pass(e.r.at(T0 + 125_000));
    was_sent(&e, &id);
    works(&e, false);
    for ms in 126..135 {
        postman.pass(e.r.at(T0 + ms * 1_000));
    }
    assert_eq!(e.r.returns(), 1, "the command ran once");
}

#[test]
fn a_retry_of_a_message_the_session_took_meanwhile_is_not_typed_again() {
    let e = env(true);
    let (id, mut postman) = e.unsure("hello there");
    append(&e.path, &[user(31_000, "hello there")]);
    e.r.at(T0 + 32_000);
    resend(&e, &id);
    postman.pass(e.r.at(T0 + 33_000));
    was_sent(&e, &id);
    assert_eq!(e.r.returns(), 1);
}

#[test]
fn an_edit_made_while_the_look_runs_is_kept_and_not_called_sent() {
    let during: Arc<Mutex<Option<Step>>> = Arc::default();
    let step = during.clone();
    let e = build(true, move |inner| Arc::new(Racing { inner, during }));
    let (id, mut postman) = e.unsure("hello there");
    works(&e, true);
    append(&e.path, &[user(31_000, "hello there")]);
    e.r.at(T0 + 32_000);
    resend(&e, &id);
    let (ops, edited) = (e.r.ops.clone(), id.clone());
    *step.lock().unwrap() = Some(Box::new(move || {
        let args = json!({"id": edited, "text": "hello again"});
        assert!(ops.call(&app(), "outbox.edit", &args).is_ok());
    }));
    postman.pass(e.r.at(T0 + 33_000));
    let row = e.r.row(&id).expect("the new words still go");
    assert_eq!((row.text.as_str(), row.tries), ("hello again", 0));
    assert!(e.r.room.named("outbox.removed").is_empty());
    assert_eq!(e.r.returns(), 1);
}

#[test]
fn a_retry_of_a_command_that_never_went_in_types_it_again() {
    let e = env(true);
    let (id, mut postman) = e.unsure(TYPED);
    e.r.at(T0 + 35_000);
    resend(&e, &id);
    let path = e.path.clone();
    e.at(45_000, move || append(&path, &[ran(44_000, COMMAND)]));
    for ms in [40_000, 41_000, 42_000, 43_000] {
        postman.pass(e.r.at(T0 + ms));
    }
    was_sent(&e, &id);
    assert_eq!(
        e.r.returns(),
        2,
        "the first one was lost, so it is typed again"
    );
}

#[test]
fn a_command_the_session_left_in_its_box_does_not_count_as_running() {
    let e = env(true);
    e.r.deaf.store(true, Ordering::SeqCst);
    let row = e.r.send("job-idle", TYPED);
    busy_from_enter(&e);
    e.postmen.postman(IDLE).pass(e.r.at(T0));
    assert_eq!(e.state(&row.id), Some((State::Box, Some(Why::NotCleared))));
}

#[test]
fn a_command_with_no_line_after_two_minutes_is_unsure_even_in_a_busy_session() {
    let e = env(true);
    let row = e.r.send("job-idle", TYPED);
    busy_from_enter(&e);
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    let over = COMMAND_RUNS_MS + VERIFY_LOOK_MS;
    let mut ms = QUEUE_LINE_MS;
    while ms < over {
        ms += 1_000;
        postman.pass(e.r.at(T0 + ms));
        if ms < over {
            assert_eq!(e.state(&row.id), Some((State::InQueue, None)), "{ms}");
        }
    }
    let row = e.r.row(&row.id).unwrap();
    assert_eq!((row.state, row.why), (State::Unsure, Some(Why::NotFound)));
    assert!(row
        .aside_at_ms
        .is_some_and(|at| at >= T0 + over + UNSURE_HOLD_MS));
}

#[test]
fn a_message_behind_a_running_command_waits_and_goes_when_it_ends() {
    let e = env(true);
    let command = e.r.send("job-idle", TYPED);
    busy_from_enter(&e);
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    let behind = e.r.send("job-idle", "and then push");
    postman.pass(e.r.at(T0 + 60_000));
    assert_eq!(e.state(&behind.id), Some((State::Queued, None)));
    assert_eq!(e.r.returns(), 1);
    append(&e.path, &[ran(200, COMMAND)]);
    e.r.files.set_status(IDLE, "idle");
    let path = e.path.clone();
    e.at(62_000, move || {
        append(&path, &[user(61_500, "and then push")])
    });
    postman.pass(e.r.at(T0 + 61_000));
    assert_eq!(e.state(&command.id), None);
    assert_eq!(e.state(&behind.id), None);
    assert_eq!(e.r.returns(), 2);
}

#[test]
fn a_restarted_daemon_still_knows_the_command_runs() {
    let e = env(true);
    let row = e.r.send("job-idle", TYPED);
    busy_from_enter(&e);
    e.postmen.postman(IDLE).pass(e.r.at(T0));
    let mut fresh = e.postmen.postman(IDLE);
    for ms in [20_000, 60_000, 100_000] {
        fresh.pass(e.r.at(T0 + ms));
        assert_eq!(e.state(&row.id), Some((State::InQueue, None)), "{ms}");
    }
    append(&e.path, &[ran(200, COMMAND)]);
    fresh.pass(e.r.at(T0 + 101_000));
    was_sent(&e, &row.id);
}
