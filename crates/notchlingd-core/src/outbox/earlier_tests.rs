use super::tests::{append, enqueue, env, operation, set_process, user, Env};
use crate::acting_ops_tests::app;
use crate::op_group::OpGroup;
use crate::outbox_courier::JobFiles;
use crate::outbox_postman::Verifier;
use crate::outbox_testkit::{IDLE, T0};
use notchling_engine::outbox::{Row, State, Why, UNSURE_HOLD_MS};
use notchling_local_api::{ops, ApiError};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

const MAY_BE_IN: &str = "That message may already be in the session.";
const UNSURE: Option<(State, Option<Why>)> = Some((State::Unsure, Some(Why::Restart)));
const SECOND: i64 = 1_000;

fn typed_and_not_proven(e: &mut Env, texts: &[&str]) -> Row {
    let rows: Vec<Row> = texts
        .iter()
        .map(|text| e.r.send("job-idle", text))
        .collect();
    let (row, _) = e.r.ops.take(&rows[0], T0).unwrap().unwrap();
    let based = e.verifier.seen(&row);
    let store = e.r.ops.store();
    store
        .set_baseline(&row.id, based.seen, based.anchor.as_ref())
        .unwrap();
    e.restart_notchling();
    e.r.ops.load(e.r.at(T0 + SECOND));
    assert_eq!(e.state(&row.id), UNSURE);
    e.r.row(&row.id).unwrap()
}

fn call(e: &Env, op: &str, args: &Value) -> Result<Value, ApiError> {
    e.r.ops.call(&app(), op, args)
}

fn retried_behind_a_dialog(e: &Env, row: &Row) {
    e.r.files.set_status(IDLE, "waiting");
    call(e, ops::OUTBOX_RESEND, &json!({"id": row.id})).unwrap();
    e.pass(2 * SECOND);
    let waits = Some((State::Waiting, Some(Why::Dialog)));
    assert_eq!(e.state(&row.id), waits);
}

fn retried_and_not_typed(e: &Env, row: &Row) {
    e.r.refuse.store(true, Ordering::SeqCst);
    call(e, ops::OUTBOX_RESEND, &json!({"id": row.id})).unwrap();
    e.pass(2 * SECOND);
    let (state, _) = e.state(&row.id).unwrap();
    assert!(matches!(state, State::Queued | State::Waiting), "{state:?}");
    assert_eq!(e.r.typed(), "");
}

fn take_back(e: &Env) -> Result<Value, ApiError> {
    let args = json!({"id": "job-idle"});
    e.r.acting.call(&app(), ops::SESSION_TAKE_BACK, &args)
}

fn is_unsure_again(e: &Env, row: &Row, answer: Result<Value, ApiError>) {
    assert_eq!(answer.unwrap_err().message, MAY_BE_IN);
    assert_eq!(e.state(&row.id), UNSURE);
    assert_eq!(e.r.row(&row.id).unwrap().text, row.text);
}

#[test]
fn take_back_after_a_retry_that_waits_never_says_done_while_the_first_copy_may_be_in() {
    let mut e = env();
    let row = typed_and_not_proven(&mut e, &["first", "second"]);
    assert_eq!(row.text, "first\n\nsecond");
    retried_behind_a_dialog(&e, &row);
    is_unsure_again(&e, &row, take_back(&e));
    e.now(3 * SECOND, &[user(3 * SECOND, &row.text)]);
    e.pass(10 * SECOND);
    assert_eq!(e.state(&row.id), None, "read by the session, so sent");
}

#[test]
fn edit_after_a_retry_that_typed_nothing_never_says_done_while_the_first_copy_may_be_in() {
    let mut e = env();
    let row = typed_and_not_proven(&mut e, &["first"]);
    retried_and_not_typed(&e, &row);
    let args = json!({"id": row.id, "text": "other words"});
    is_unsure_again(&e, &row, call(&e, ops::OUTBOX_EDIT, &args));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    TakeBack,
    Remove,
    RemoveShown,
    Edit,
}

const ACTS: [Act; 4] = [Act::TakeBack, Act::Remove, Act::RemoveShown, Act::Edit];

impl Act {
    fn on(self, e: &Env, row: &Row) -> Result<Value, ApiError> {
        let id = &row.id;
        match self {
            Act::TakeBack => take_back(e),
            Act::Remove => call(e, ops::OUTBOX_REMOVE, &json!({"id": id})),
            Act::RemoveShown => {
                let args = json!({"id": id, "from": row.text});
                call(e, ops::OUTBOX_REMOVE, &args)
            }
            Act::Edit => {
                let args = json!({"id": id, "text": "other words", "from": row.text});
                call(e, ops::OUTBOX_EDIT, &args)
            }
        }
    }

    fn is_done(self, e: &Env, row: &Row) {
        let text = e.r.row(&row.id).map(|row| row.text);
        let left = (self == Act::Edit).then(|| "other words".to_string());
        assert_eq!(text, left, "{self:?}");
    }
}

fn ends(e: &Env) {
    set_process(e, None);
    e.r.files.statuses.lock().unwrap().remove(IDLE);
    e.r.files.set_state(IDLE, "failed");
}

#[test]
fn a_retried_message_is_let_go_only_when_its_first_copy_is_surely_not_in_the_session() {
    let first = 1_000;
    let queued = || vec![enqueue(first, "first")];
    let dequeued = || vec![enqueue(first, "first"), operation(2_000, "dequeue")];
    let read = || vec![user(first, "first")];
    let cases = [
        ("no trace, it runs", vec![], false, false),
        ("no trace, it ended", vec![], true, true),
        ("queued, it runs", queued(), false, false),
        ("queued, it ended", queued(), true, true),
        ("out of the queue, it ended", dequeued(), true, false),
        ("read, it runs", read(), false, false),
        ("read, it ended", read(), true, false),
    ];
    for (case, lines, ended, let_go) in cases {
        for act in ACTS {
            let mut e = env();
            let row = typed_and_not_proven(&mut e, &["first"]);
            retried_and_not_typed(&e, &row);
            e.now(4 * SECOND, &lines);
            if ended {
                ends(&e);
            }
            let answer = act.on(&e, &row);
            assert_eq!(answer.is_ok(), let_go, "{case}, {act:?}: {answer:?}");
            match let_go {
                true => act.is_done(&e, &row),
                false => is_unsure_again(&e, &row, answer),
            }
        }
    }
}

#[test]
fn a_message_that_was_never_unsure_is_let_go_as_before() {
    for act in ACTS {
        let e = env();
        e.r.refuse.store(true, Ordering::SeqCst);
        let row = e.r.send("job-idle", "first");
        e.pass(0);
        act.on(&e, &row).unwrap();
        act.is_done(&e, &row);
    }
}

#[test]
fn a_joined_message_whose_copy_may_be_in_stays_whole_and_comes_apart_once_it_is_not() {
    let mut e = env();
    let row = typed_and_not_proven(&mut e, &["first", "second"]);
    retried_behind_a_dialog(&e, &row);
    let args = json!({"id": row.id, "from": "first"});
    is_unsure_again(&e, &row, call(&e, ops::OUTBOX_REMOVE, &args));
    retried_behind_a_dialog(&e, &row);
    ends(&e);
    call(&e, ops::OUTBOX_REMOVE, &args).unwrap();
    let left = e.r.ops.store().list(Some(IDLE)).unwrap();
    let left: Vec<&str> = left.iter().map(|row| row.text.as_str()).collect();
    assert_eq!(left, ["second"]);
}

#[test]
fn discard_drops_a_retried_message_as_it_drops_an_unsure_one() {
    let mut e = env();
    let row = typed_and_not_proven(&mut e, &["first"]);
    retried_and_not_typed(&e, &row);
    let args = json!({"session": "job-idle"});
    let answer = call(&e, ops::OUTBOX_DISCARD, &args).unwrap();
    assert_eq!(answer, json!({"discarded": 1}));
    assert_eq!(e.state(&row.id), None);
}

#[test]
fn a_message_behind_one_that_is_unsure_again_goes_after_the_usual_time() {
    for act in ACTS {
        let mut e = env();
        let row = typed_and_not_proven(&mut e, &["first"]);
        retried_and_not_typed(&e, &row);
        is_unsure_again(&e, &row, act.on(&e, &row));
        let again = e.r.row(&row.id).unwrap();
        let planned = Some(again.updated_ms + UNSURE_HOLD_MS);
        assert_eq!(again.aside_at_ms, planned, "{act:?}");
        let next = e.r.send("job-idle", "second");
        e.r.refuse.store(false, Ordering::SeqCst);
        e.r.files.set_status(IDLE, "busy");
        let at = again.updated_ms - T0 + UNSURE_HOLD_MS;
        e.pass(at - SECOND);
        assert_eq!(e.state(&next.id), Some((State::Queued, None)), "{act:?}");
        e.pass(at);
        assert_eq!(e.r.typed().matches("second").count(), 1, "{act:?}");
        assert_eq!(e.r.typed().matches("first").count(), 0, "{act:?}");
        assert_eq!(e.state(&row.id), UNSURE, "it keeps its buttons");
    }
}

type Step = Box<dyn FnOnce() + Send>;

#[test]
fn a_first_copy_read_just_before_the_session_ends_is_seen_whenever_the_look_runs() {
    for looks_before in 0..3 {
        let mut e = env();
        let row = typed_and_not_proven(&mut e, &["first"]);
        retried_and_not_typed(&e, &row);
        let (path, files) = (e.path.clone(), e.r.files.clone());
        let ends: Step = Box::new(move || {
            append(&path, &[user(2 * SECOND, "first")]);
            files.processes.lock().unwrap().remove(IDLE);
        });
        let mut steps = vec![ends];
        steps.extend((0..looks_before).map(|_| Box::new(|| ()) as Step));
        *e.r.files.at_holder.lock().unwrap() = steps;
        let answer = Act::Remove.on(&e, &row);
        assert!(answer.is_err(), "after {looks_before} looks: {answer:?}");
        assert!(e.r.row(&row.id).is_some());
    }
}

#[test]
fn a_first_copy_that_landed_in_the_file_before_a_clear_is_still_found() {
    for (act, landed) in ACTS.into_iter().flat_map(|act| [(act, false), (act, true)]) {
        let mut e = env();
        let row = typed_and_not_proven(&mut e, &["first"]);
        retried_and_not_typed(&e, &row);
        let lines = [user(2 * SECOND, "first")];
        e.now(3 * SECOND, if landed { &lines } else { &[] });
        let next = e.path.with_file_name("next.jsonl");
        append(&next, &[user(4 * SECOND, "/clear")]);
        e.r.files.born_at(&next, T0 + 4 * SECOND);
        let mut agent = e.r.files.row(IDLE).unwrap();
        agent.transcript_path = Some(next.to_string_lossy().into_owned());
        e.r.files.put(IDLE, agent);
        ends(&e);
        let answer = act.on(&e, &row);
        assert_eq!(answer.is_ok(), !landed, "{act:?}: {answer:?}");
        if landed {
            is_unsure_again(&e, &row, answer);
            e.pass(20 * SECOND);
            assert_eq!(e.state(&row.id), None, "found, so sent");
        }
    }
}
