use super::*;
use crate::acting_ops_tests::app;
use crate::op_group::OpGroup;
use crate::outbox_running::COMMAND_RUNS_MS;
use crate::outbox_testkit::DRAFT;
use notchling_engine::outbox::{
    Change, QUEUE_LINE_MS, TURN_SETTLE_MS, UNSURE_HOLD_MS, VERIFY_LOOK_MS,
};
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

fn background_work(e: &Env) {
    works(e, true);
    let mut agent = e.r.files.row(IDLE).unwrap();
    agent.at_prompt = true;
    e.r.files.put(IDLE, agent);
}

fn queued(ms: i64, operation: &str, content: Option<&str>) -> String {
    let mut line = json!({"type": "queue-operation", "operation": operation,
        "timestamp": stamp(ms), "sessionId": "s-1"});
    if let Some(content) = content {
        line["content"] = json!(content);
    }
    line.to_string()
}

fn cut_by_a_restart(e: &Env, id: &str) {
    let (from, why) = ([State::InQueue], Some(Why::Restart));
    let store = e.r.ops.store();
    let cut = store.set_state(id, &from, State::Unsure, why, None, T0 + 6_000);
    assert_eq!(cut, Ok(true));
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
fn a_retry_waits_for_the_first_run_in_a_session_kept_busy_by_background_work() {
    let e = env(true);
    background_work(&e);
    let row = e.r.send("job-idle", TYPED);
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    cut_by_a_restart(&e, &row.id);
    e.r.at(T0 + 7_000);
    resend(&e, &row.id);
    for ms in (8..108).step_by(4) {
        postman.pass(e.r.at(T0 + ms * 1_000));
        assert_eq!(e.r.returns(), 1, "the first run may still go: {ms} s");
    }
    append(&e.path, &[ran(200, COMMAND)]);
    postman.pass(e.r.at(T0 + 112_000));
    was_sent(&e, &row.id);
    assert_eq!(e.r.returns(), 1, "the command ran once");
}

#[test]
fn a_lost_command_is_typed_again_as_soon_as_it_cant_still_be_running() {
    let e = env(true);
    background_work(&e);
    let row = e.r.send("job-idle", TYPED);
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    cut_by_a_restart(&e, &row.id);
    e.r.at(T0 + 7_000);
    resend(&e, &row.id);
    let mut typed_at = None;
    for ms in 8..200 {
        postman.pass(e.r.at(T0 + ms * 1_000));
        if e.r.returns() == 2 {
            typed_at = Some(ms * 1_000);
            break;
        }
    }
    let settled = COMMAND_RUNS_MS + TURN_SETTLE_MS;
    let within = settled..=settled + 1_000;
    assert!(
        typed_at.is_some_and(|at| within.contains(&at)),
        "{typed_at:?}"
    );
}

#[test]
fn a_command_that_waited_for_the_turn_has_its_time_from_when_it_left_the_queue() {
    let e = env(true);
    background_work(&e);
    let path = e.path.clone();
    e.at(200, move || {
        append(&path, &[queued(200, "enqueue", Some(COMMAND))])
    });
    let row = e.r.send("job-idle", TYPED);
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    postman.pass(e.r.at(T0 + 99_000));
    append(&e.path, &[queued(100_000, "dequeue", None)]);
    for ms in (100..205).step_by(3) {
        postman.pass(e.r.at(T0 + ms * 1_000));
        let state = e.state(&row.id);
        assert_eq!(state, Some((State::InQueue, None)), "{ms} s");
    }
    append(&e.path, &[ran(100_007, COMMAND)]);
    postman.pass(e.r.at(T0 + 206_000));
    was_sent(&e, &row.id);
    assert_eq!(e.r.returns(), 1);
}

#[test]
fn a_retry_counts_the_first_run_from_when_it_left_the_queue() {
    let e = env(true);
    background_work(&e);
    let path = e.path.clone();
    e.at(200, move || {
        append(&path, &[queued(200, "enqueue", Some(COMMAND))])
    });
    let row = e.r.send("job-idle", TYPED);
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    append(&e.path, &[queued(100_000, "dequeue", None)]);
    cut_by_a_restart(&e, &row.id);
    e.r.at(T0 + 140_000);
    resend(&e, &row.id);
    for ms in (141..205).step_by(3) {
        postman.pass(e.r.at(T0 + ms * 1_000));
        assert_eq!(e.r.returns(), 1, "it runs since 100 s, now {ms} s");
    }
    append(&e.path, &[ran(100_007, COMMAND)]);
    postman.pass(e.r.at(T0 + 210_000));
    was_sent(&e, &row.id);
    assert_eq!(e.r.returns(), 1, "the command ran once");
}

#[test]
fn a_command_that_waits_for_your_choice_is_not_done_because_its_line_is_there() {
    let e = env(true);
    let row = e.r.send("job-idle", "/model claude-opus-5-5");
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    postman.pass(e.r.at(T0 + TURN_SETTLE_MS));
    let store = e.r.ops.store();
    let (from, why) = ([State::Unsure], Some(Why::Answer));
    let asks = store.set_state(&row.id, &from, State::Waiting, why, None, T0 + 34_000);
    assert_eq!(asks, Ok(true));
    e.r.files.set_status(IDLE, "waiting");
    let named = "<command-name>/model</command-name>\n<command-args>claude-opus-5-5</command-args>";
    append(&e.path, &[user(TURN_SETTLE_MS + 200, named)]);
    for ms in [40_000, 50_000, 60_000] {
        postman.pass(e.r.at(T0 + ms));
        let state = e.state(&row.id);
        assert_eq!(state, Some((State::Waiting, Some(Why::Answer))), "{ms}");
    }
}

#[test]
fn the_same_words_an_hour_later_are_not_taken_for_a_lost_message() {
    let e = env(true);
    let (id, mut postman) = e.unsure("continue");
    append(&e.path, &[user(3_600_000, "continue")]);
    e.r.at(T0 + 7_200_000);
    resend(&e, &id);
    let path = e.path.clone();
    e.at(7_205_000, move || {
        append(&path, &[user(7_204_500, "continue")])
    });
    for ms in [7_201_000, 7_202_000, 7_203_000, 7_204_000] {
        postman.pass(e.r.at(T0 + ms));
    }
    was_sent(&e, &id);
    assert_eq!(e.r.returns(), 2, "you asked for it again, so it is typed");
}

#[test]
fn a_message_that_was_queued_and_taken_an_hour_later_is_not_typed_again() {
    let e = env(true);
    let path = e.path.clone();
    e.at(200, move || {
        append(&path, &[queued(200, "enqueue", Some("continue"))])
    });
    let row = e.r.send("job-idle", "continue");
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    cut_by_a_restart(&e, &row.id);
    let taken = [
        queued(3_600_000, "dequeue", None),
        user(3_600_010, "continue"),
    ];
    append(&e.path, &taken);
    e.r.at(T0 + 7_200_000);
    resend(&e, &row.id);
    postman.pass(e.r.at(T0 + 7_201_000));
    was_sent(&e, &row.id);
    assert_eq!(e.r.returns(), 1);
}

#[test]
fn a_command_whose_first_try_never_reached_the_box_is_not_held_back() {
    let e = env(true);
    background_work(&e);
    let away = e.r.files.vanish(IDLE).unwrap();
    let files = e.r.files.clone();
    let row = e.r.send("job-idle", TYPED);
    let mut postman = e.postmen.postman(IDLE);
    e.r.files.set_state(IDLE, "working");
    postman.pass(e.r.at(T0));
    let tried = e.r.row(&row.id).unwrap();
    assert_eq!((tried.why, tried.tries), (Some(Why::Retry), 1));
    assert_eq!((tried.attempt_ms, tried.seen_before), (None, None));
    files.put(IDLE, away);
    let next = tried.next_ms.expect("it is tried again by itself");
    postman.pass(e.r.at(next));
    assert_eq!(e.r.returns(), 1, "typed at the first look");
    assert_eq!(e.state(&row.id), Some((State::InQueue, None)));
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
        let queued = ops.store().get(&edited).unwrap().unwrap();
        assert!(ops.store().forget_earlier(&queued).unwrap());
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
fn clear_box_and_send_waits_while_a_command_you_entered_by_hand_may_run() {
    let e = env(true);
    background_work(&e);
    e.r.deaf.store(true, Ordering::SeqCst);
    let row = e.r.send("job-idle", TYPED);
    let mut postman = e.postmen.postman(IDLE);
    postman.pass(e.r.at(T0));
    assert_eq!(e.state(&row.id), Some((State::Box, Some(Why::NotCleared))));
    e.r.deaf.store(false, Ordering::SeqCst);
    let entered = e.r.returns();
    let store = e.r.ops.store();
    let cleared = store.requeue(&row.id, &[State::Box], true, T0 + 20_000);
    assert_eq!(cleared, Ok(Change::Done));
    for ms in (21..113).step_by(4) {
        postman.pass(e.r.at(T0 + ms * 1_000));
        assert_eq!(e.r.returns(), entered, "it may run since you entered it");
    }
    append(&e.path, &[ran(10_000, COMMAND)]);
    postman.pass(e.r.at(T0 + 117_000));
    was_sent(&e, &row.id);
    assert_eq!(e.r.returns(), entered);
}

#[test]
fn a_try_that_stops_at_other_text_in_the_box_keeps_the_record_of_the_first() {
    let e = env(true);
    let (id, mut postman) = e.unsure(TYPED);
    let first = e.r.row(&id).unwrap();
    e.r.at(T0 + 149_000);
    resend(&e, &id);
    e.r.show(DRAFT);
    postman.pass(e.r.at(T0 + 150_000));
    postman.pass(e.r.at(T0 + 150_000 + TURN_SETTLE_MS));
    let row = e.r.row(&id).unwrap();
    assert_eq!((row.state, row.why), (State::Box, Some(Why::NotCleared)));
    assert_eq!((row.tries, row.attempt_ms), (2, Some(T0)));
    assert_eq!(row.seen_before, first.seen_before);
    append(&e.path, &[ran(200, COMMAND)]);
    let store = e.r.ops.store();
    let cleared = store.requeue(&id, &[State::Box], true, T0 + 160_000);
    assert_eq!(cleared, Ok(Change::Done));
    postman.pass(e.r.at(T0 + 161_000));
    was_sent(&e, &id);
    assert_eq!(e.r.returns(), 1, "the first try ran it");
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
