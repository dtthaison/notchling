use crate::acting_ops_tests::{app, PROMPT};
use crate::event_assert::{of, text};
use crate::op_group::OpGroup;
use crate::outbox_courier::Courier;
use crate::outbox_testkit::{rig, rig_with, Options, Rig, IDLE, T0};
use notchling_engine::outbox::{State, TryEnd, Why, DONE_STOPS_AFTER_TRIES, SLOW_READ_MS};
use notchling_engine::reply::exec::Failure;
use notchling_local_api::ops::OUTBOX_RESEND;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

type Screen = &'static [&'static str];

const NO_JOB: &str = "No job to respawn";
const NO_WORDS: Screen = &["claude: no such job"];
const CANT_WAKE: Screen = &[
    "Waking session 5de74ffd…",
    "Couldn't wake 5de74ffd — No conversation for mia@example.com in /Users/mia/work/app",
];
const CANT_WAKE_SHOWN: &str = "No conversation for m***@e***.com in …";
const NEVER_UP_MS: u64 = 10_000_000;

fn respawned() -> Vec<String> {
    ["claude", "respawn", IDLE].map(String::from).to_vec()
}

fn listed(r: &Rig, id: &str) -> Value {
    let list = r
        .ops
        .call(&app(), "outbox.list", &json!({"session": "job-idle"}))
        .unwrap();
    list.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id))
        .expect("the row is listed")
        .clone()
}

fn ended(screen: Screen) -> Rig {
    let r = rig_with(Options {
        screen,
        ..Options::default()
    });
    r.files.set_state(IDLE, "done");
    r
}

fn refusing(screen: Screen, says: &str) -> Rig {
    let r = ended(screen);
    r.launched.refuses.store(true, Ordering::SeqCst);
    *r.launched.says.lock().unwrap() = says.to_string();
    r
}

fn hanging() -> Rig {
    let r = ended(PROMPT);
    r.launched.hangs.store(true, Ordering::SeqCst);
    r
}

fn comes_up_during_the_respawn(r: &Rig) {
    let files = r.files.clone();
    *r.launched.during.lock().unwrap() = Some(Box::new(move || {
        files.set_state(IDLE, "working");
    }));
}

fn respawns(r: &Rig) -> usize {
    let runs = r.launched.runs.lock().unwrap();
    assert!(runs.iter().all(|run| *run == respawned()), "{runs:?}");
    runs.len()
}

fn typed_times(r: &Rig, message: &str) -> usize {
    r.typed().matches(message).count()
}

fn noted(r: &Rig) -> Vec<[Option<String>; 3]> {
    of(&r.sink, "session.reply")
        .iter()
        .map(|e| ["result", "why", "respawn"].map(|field| text(e, field)))
        .collect()
}

fn note(result: &str, why: Option<&str>, respawn: Option<&str>) -> [Option<String>; 3] {
    [Some(result), why, respawn].map(|word| word.map(String::from))
}

fn resend(r: &Rig, id: &str) -> Result<Value, ApiError> {
    let courier = r.courier.clone();
    r.ops.set_resume(Arc::new(move |row| courier.resume(row)));
    r.ops
        .call(&app(), OUTBOX_RESEND, &json!({"id": id, "resume": true}))
}

fn stopped_row(r: &Rig, message: &str) -> String {
    let row = r.send("job-idle", message);
    r.ops
        .store()
        .set_state(&row.id, &[State::Queued], State::Stopped, None, None, T0)
        .unwrap();
    row.id
}

#[test]
fn a_reply_to_an_ended_background_job_resumes_it_then_types() {
    let r = rig();
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "is the check green now?");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(*r.launched.runs.lock().unwrap(), [respawned()]);
    assert!(r.typed().contains("is the check green now?"));
    assert_eq!(r.row(&row.id), None, "the reply went in");
    assert_eq!(noted(&r), [note("sent", None, None)]);
}

#[test]
fn a_refused_respawn_goes_on_to_the_attach_and_types_the_message_once() {
    let r = refusing(PROMPT, NO_JOB);
    let row = r.send("job-idle", "is it green?");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!((respawns(&r), r.attaches()), (1, 1));
    assert_eq!(typed_times(&r, "is it green?"), 1);
    assert_eq!(r.row(&row.id), None, "the reply went in");
    assert_eq!(noted(&r), [note("sent", None, Some("refused"))]);
}

#[test]
fn when_the_attach_cannot_wake_it_either_the_row_says_why_in_its_words_masked() {
    let r = refusing(CANT_WAKE, NO_JOB);
    let row = r.send("job-idle", "hi");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!((respawns(&r), r.attaches()), (1, 1));
    assert_eq!(r.typed(), "");
    let now = r.row(&row.id).expect("the message is kept");
    assert_eq!((now.state, now.why), (State::Waiting, Some(Why::Retry)));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "wake");
    assert_eq!(wire["error"], CANT_WAKE_SHOWN);
    assert_eq!(noted(&r), [note("failed", Some("wake"), Some("refused"))]);
}

#[test]
fn an_attach_that_says_nothing_leaves_the_respawns_words_masked() {
    let token = format!("sk-ant-{}", "x1".repeat(12));
    let says = format!("Can't resume\n  /Users/mia/work/app as mia@example.com with {token}");
    for (screen, opens) in [(PROMPT, false), (NO_WORDS, true)] {
        let r = refusing(screen, &says);
        r.refuse.store(!opens, Ordering::SeqCst);
        let row = r.send("job-idle", "hi");
        r.postmen.postman(IDLE).pass(r.at(T0));
        assert_eq!(r.typed(), "");
        let wire = listed(&r, &row.id);
        assert_eq!(wire["why"], "wake");
        assert_eq!(
            wire["error"],
            "Can't resume … as m***@e***.com with sk-ant-***"
        );
        assert_eq!(noted(&r), [note("failed", Some("wake"), Some("refused"))]);
    }
}

#[test]
fn an_attach_that_never_opens_the_ended_session_counts_as_not_woken() {
    let r = refusing(PROMPT, NO_JOB);
    r.starting.store(NEVER_UP_MS, Ordering::SeqCst);
    let row = r.send("job-idle", "hi");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(r.typed(), "");
    assert_eq!(listed(&r, &row.id)["error"], NO_JOB);
}

#[test]
fn a_session_that_came_up_but_opens_slowly_is_not_said_to_be_asleep() {
    let r = refusing(PROMPT, NO_JOB);
    r.starting.store(NEVER_UP_MS, Ordering::SeqCst);
    comes_up_during_the_respawn(&r);
    let row = r.send("job-idle", "hi");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(r.typed(), "");
    assert_eq!(listed(&r, &row.id)["why"], "retry");
    assert_eq!(
        noted(&r),
        [note("failed", Some("timeout"), Some("refused"))]
    );
}

#[test]
fn a_refusal_that_is_only_a_path_falls_back_to_our_own_words() {
    let r = refusing(PROMPT, "/Users/mia/work/app");
    r.refuse.store(true, Ordering::SeqCst);
    let row = r.send("job-idle", "hi");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(
        listed(&r, &row.id)["error"],
        notchling_locale::chat::outbox_ended_unresumable()
    );
}

#[test]
fn an_ended_job_that_never_resumes_stops_after_its_tries_and_is_never_unsure() {
    let r = refusing(CANT_WAKE, NO_JOB);
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    let mut at = T0;
    for n in 1..=DONE_STOPS_AFTER_TRIES {
        p.pass(r.at(at));
        let now = r.row(&row.id).unwrap();
        assert_eq!(now.state, State::Waiting, "try {n}");
        at = now.next_ms.unwrap();
    }
    p.pass(r.at(at));
    assert_eq!(r.row(&row.id).unwrap().state, State::Stopped);
    assert_eq!(r.typed(), "");
}

#[test]
fn a_respawn_out_of_time_types_nothing_and_the_next_try_only_attaches() {
    let r = hanging();
    let row = r.send("job-idle", "is it green?");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!((respawns(&r), r.attaches()), (1, 0));
    assert_eq!(r.typed(), "");
    let now = r.row(&row.id).expect("the message is kept");
    assert_eq!((now.state, now.why), (State::Waiting, Some(Why::Retry)));
    p.pass(r.at(now.next_ms.unwrap()));
    assert_eq!((respawns(&r), r.attaches()), (1, 1), "no second respawn");
    assert_eq!(typed_times(&r, "is it green?"), 1);
    assert_eq!(r.row(&row.id), None, "the reply went in");
    assert_eq!(
        noted(&r),
        [
            note("failed", Some("timeout"), Some("timed_out")),
            note("sent", None, Some("timed_out")),
        ]
    );
}

#[test]
fn a_respawn_out_of_time_that_started_the_session_gets_the_message_at_once() {
    let r = hanging();
    comes_up_during_the_respawn(&r);
    let row = r.send("job-idle", "is it green?");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!((respawns(&r), r.attaches()), (1, 1));
    assert_eq!(typed_times(&r, "is it green?"), 1);
    assert_eq!(r.row(&row.id), None);
}

#[test]
fn a_session_that_ran_again_forgets_the_respawn_that_ran_out_of_time() {
    let r = hanging();
    r.send("job-idle", "first");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    r.files.set_state(IDLE, "working");
    p.pass(r.at(T0 + 60_000));
    r.launched.hangs.store(false, Ordering::SeqCst);
    r.files.set_state(IDLE, "done");
    r.send("job-idle", "second");
    p.pass(r.at(T0 + 120_000));
    assert_eq!(respawns(&r), 2, "asked again for the new end");
    assert_eq!(typed_times(&r, "second"), 1);
    assert_eq!(noted(&r).last(), Some(&note("sent", None, None)));
}

#[test]
fn a_daemon_that_closes_while_it_waits_does_not_count_the_try() {
    let r = refusing(PROMPT, NO_JOB);
    r.starting.store(NEVER_UP_MS, Ordering::SeqCst);
    let row = r.send("job-idle", "hi");
    r.courier.stop();
    let (end, tried, _) = r.courier.deliver(&row, false);
    assert_eq!(end, TryEnd::Failed(Failure::Timeout));
    assert!(!tried.pasted && !tried.entered);
}

#[test]
fn a_slow_read_still_never_respawns_and_leaves_the_wake_to_the_attach() {
    let r = refusing(PROMPT, NO_JOB);
    let row = r.send("job-idle", "hi");
    r.files.reads_take(&r.clock, SLOW_READ_MS);
    r.courier.deliver(&row, false);
    assert_eq!((respawns(&r), r.attaches()), (0, 1));
    assert_eq!(noted(&r), [note("sent", None, None)]);
}

#[test]
fn why_a_respawn_was_refused_is_kept_masked_also_when_the_attach_woke_it() {
    let dir = std::env::temp_dir().join(format!("nl-ended-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let r = rig_with(Options {
        reply_screen: Some(dir.join("reply-screen.txt")),
        ..Options::default()
    });
    r.files.set_state(IDLE, "done");
    r.launched.refuses.store(true, Ordering::SeqCst);
    *r.launched.says.lock().unwrap() = "Not yours: mia@example.com in /Users/mia/app".into();
    r.send("job-idle", "planted words");
    r.postmen.postman(IDLE).pass(r.at(T0));
    let kept: Vec<PathBuf> = std::fs::read_dir(dir.join("reply-screens"))
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    let said: Vec<String> = kept
        .iter()
        .map(|file| std::fs::read_to_string(file).unwrap())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].to_string_lossy().ends_with("-idle0001-respawn.txt"));
    assert!(
        said[0].contains("Not yours: m***@e***.com in …"),
        "{said:?}"
    );
    for planted in ["mia@example.com", "/Users/mia", "planted words"] {
        assert!(!said[0].contains(planted), "{said:?}");
    }
}

#[test]
fn resume_and_send_goes_on_when_the_respawn_is_refused_and_asks_for_it_once() {
    let r = refusing(PROMPT, NO_JOB);
    let id = stopped_row(&r, "is it green?");
    assert_eq!(resend(&r, &id).unwrap(), json!({"state": "queued"}));
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!((respawns(&r), r.attaches()), (1, 1));
    assert_eq!(typed_times(&r, "is it green?"), 1);
    assert_eq!(r.row(&id), None);
    assert_eq!(noted(&r), [note("sent", None, Some("refused"))]);
}

#[test]
fn resume_and_send_shows_why_when_the_attach_cannot_wake_it_either() {
    let r = refusing(CANT_WAKE, NO_JOB);
    let id = stopped_row(&r, "hi");
    resend(&r, &id).unwrap();
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(r.typed(), "");
    assert_eq!(listed(&r, &id)["error"], CANT_WAKE_SHOWN);
}

#[test]
fn resume_and_send_out_of_time_queues_the_message_and_types_it_once() {
    let r = hanging();
    let id = stopped_row(&r, "is it green?");
    resend(&r, &id).unwrap();
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!((r.attaches(), r.typed()), (0, String::new()));
    p.pass(r.at(r.row(&id).unwrap().next_ms.unwrap()));
    assert_eq!(typed_times(&r, "is it green?"), 1);
    assert_eq!(r.row(&id), None);
}

#[test]
fn a_reply_to_a_live_job_is_not_resumed() {
    let r = rig();
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert!(r.launched.runs.lock().unwrap().is_empty());
    assert_eq!(r.row(&row.id), None);
}
