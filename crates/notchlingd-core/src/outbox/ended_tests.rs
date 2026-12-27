use crate::acting_ops_tests::{app, PROMPT};
use crate::event_assert::{of, text};
use crate::op_group::OpGroup;
use crate::outbox_courier::Courier;
use crate::outbox_ops::Press;
use crate::outbox_testkit::{rig, rig_with, FakeFiles, Options, Rig, IDLE, T0};
use notchling_engine::outbox::{
    Job, State, TryEnd, Verdict, Why, DONE_STOPS_AFTER_TRIES, SLOW_READ_MS, UNSURE_HOLD_MS,
};
use notchling_engine::reply::exec::Failure;
use notchling_local_api::ops::{OUTBOX_EDIT, OUTBOX_REMOVE, OUTBOX_RESEND};
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub(super) type Screen = &'static [&'static str];

pub(super) const NO_JOB: &str = "No job to respawn";
const NO_WORDS: Screen = &["claude: no such job"];
pub(super) const CANT_WAKE: Screen = &[
    "Waking session 5de74ffd…",
    "Couldn't wake 5de74ffd — No conversation for mia@example.com in /Users/mia/work/app",
];
pub(super) const CANT_WAKE_SHOWN: &str = "No conversation for m***@e***.com in …";
pub(super) const NEVER_UP_MS: u64 = 10_000_000;

fn respawned() -> Vec<String> {
    ["claude", "respawn", IDLE].map(String::from).to_vec()
}

pub(super) fn listed(r: &Rig, id: &str) -> Value {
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

pub(super) fn refusing(screen: Screen, says: &str) -> Rig {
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

pub(super) fn runs(files: &FakeFiles) {
    files.set_state(IDLE, "working");
    let process = (4242, Some(1));
    files.processes.lock().unwrap().insert(IDLE.into(), process);
}

pub(super) fn during_the_respawn(r: &Rig, then: fn(&FakeFiles)) {
    let files = r.files.clone();
    *r.launched.during.lock().unwrap() = Some(Box::new(move || then(&files)));
}

fn comes_up_during_the_respawn(r: &Rig) {
    during_the_respawn(r, runs);
}

fn works_again(r: &Rig) {
    r.launched.refuses.store(false, Ordering::SeqCst);
    r.launched.hangs.store(false, Ordering::SeqCst);
}

fn remove(r: &Rig, id: &str) {
    let args = json!({"id": id});
    r.ops.call(&app(), OUTBOX_REMOVE, &args).unwrap();
}

fn stopped_by_the_user(r: &Rig, message: &str) -> String {
    r.files.set_state(IDLE, "stopped");
    let id = r.send("job-idle", message).id;
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(r.row(&id).unwrap().state, State::Stopped);
    assert_eq!((respawns(r), r.attaches()), (0, 0), "a plain send");
    id
}

pub(super) fn respawns(r: &Rig) -> usize {
    let runs = r.launched.runs.lock().unwrap();
    assert!(runs.iter().all(|run| *run == respawned()), "{runs:?}");
    runs.len()
}

pub(super) fn typed_times(r: &Rig, message: &str) -> usize {
    r.typed().matches(message).count()
}

pub(super) fn noted(r: &Rig) -> Vec<[Option<String>; 3]> {
    of(&r.sink, "session.reply")
        .iter()
        .map(|e| ["result", "why", "respawn"].map(|field| text(e, field)))
        .collect()
}

pub(super) fn note(result: &str, why: Option<&str>, respawn: Option<&str>) -> [Option<String>; 3] {
    [Some(result), why, respawn].map(|word| word.map(String::from))
}

pub(super) fn resend(r: &Rig, id: &str) -> Result<Value, ApiError> {
    let courier = r.courier.clone();
    r.ops
        .set_resume(Arc::new(move |row, press| courier.resume(row, press)));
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
    runs(&r.files);
    p.pass(r.at(T0 + 60_000));
    r.launched.hangs.store(false, Ordering::SeqCst);
    r.files.processes.lock().unwrap().remove(IDLE);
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
fn resume_and_send_out_of_time_only_attaches_and_types_it_once() {
    let r = hanging();
    let id = stopped_row(&r, "is it green?");
    resend(&r, &id).unwrap();
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!((respawns(&r), r.attaches()), (1, 1), "no second respawn");
    assert_eq!(typed_times(&r, "is it green?"), 1);
    assert_eq!(r.row(&id), None);
    assert_eq!(noted(&r), [note("sent", None, Some("timed_out"))]);
}

#[test]
fn a_respawn_out_of_time_that_only_wrote_the_state_types_nothing_yet() {
    let r = hanging();
    during_the_respawn(&r, |files| files.set_state(IDLE, "working"));
    let row = r.send("job-idle", "is it green?");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!((r.attaches(), r.typed()), (0, String::new()));
    let now = r.row(&row.id).expect("the message is kept");
    assert_eq!((now.state, now.why), (State::Waiting, Some(Why::Retry)));
    runs(&r.files);
    p.pass(r.at(now.next_ms.unwrap()));
    assert_eq!((respawns(&r), r.attaches()), (1, 1));
    assert_eq!(typed_times(&r, "is it green?"), 1);
}

#[test]
fn a_respawn_out_of_time_for_a_removed_message_is_not_used_for_a_later_one() {
    let r = hanging();
    let first = r.send("job-idle", "first");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    remove(&r, &first.id);
    works_again(&r);
    r.send("job-idle", "second");
    p.pass(r.at(T0 + 60_000));
    assert_eq!(respawns(&r), 2, "asked again for the later message");
    assert_eq!(typed_times(&r, "second"), 1);
    assert_eq!(noted(&r).last(), Some(&note("sent", None, None)));
}

#[test]
fn a_respawn_out_of_time_is_known_to_a_resume_and_to_a_message_alike() {
    let r = hanging();
    r.send("job-idle", "first");
    r.postmen.postman(IDLE).pass(r.at(T0));
    let starting = |at: i64| r.acting.respawns.still_starting(IDLE, at, None).is_some();
    assert!(starting(T0 + 59_999), "a resume would not start it again");
    assert!(!starting(T0 + 60_000));

    let r = ended(PROMPT);
    r.acting
        .respawns
        .out_of_time(IDLE, T0, "claude respawn didn't finish in 60 s.");
    let row = r.send("job-idle", "is it green?");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!((respawns(&r), r.attaches()), (0, 0), "the resume's start");
    p.pass(r.at(r.row(&row.id).unwrap().next_ms.unwrap()));
    assert_eq!((respawns(&r), r.attaches()), (0, 1));
    assert_eq!(typed_times(&r, "is it green?"), 1);
}

#[test]
fn a_message_right_after_a_respawn_attaches_and_starts_nothing() {
    let r = ended(PROMPT);
    for (message, after, starts) in [("one", 0, 1), ("two", 14_999, 1), ("three", 15_000, 2)] {
        r.send("job-idle", message);
        r.postmen.postman(IDLE).pass(r.at(T0 + after));
        assert_eq!(respawns(&r), starts, "{message}");
        assert_eq!(typed_times(&r, message), 1, "{message}");
    }
}

#[test]
fn a_refusal_of_a_resume_that_queued_nothing_is_not_used_for_a_later_message() {
    let r = refusing(PROMPT, NO_JOB);
    let first = r.send("job-idle", "first");
    r.courier.resume(&first, Press::Button).unwrap();
    remove(&r, &first.id);
    works_again(&r);
    r.send("job-idle", "second");
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(respawns(&r), 2, "asked again for the later message");
    assert_eq!(noted(&r), [note("sent", None, None)]);
}

#[test]
fn a_resume_that_works_forgets_the_refusal_of_the_one_before() {
    let r = refusing(PROMPT, NO_JOB);
    let row = r.send("job-idle", "hi");
    r.courier.resume(&row, Press::Button).unwrap();
    works_again(&r);
    r.courier.resume(&row, Press::Button).unwrap();
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(noted(&r), [note("sent", None, None)]);
}

#[test]
fn resume_and_send_wakes_a_session_the_user_stopped() {
    let r = rig();
    let id = stopped_by_the_user(&r, "is it green?");
    comes_up_during_the_respawn(&r);
    resend(&r, &id).unwrap();
    assert_eq!(respawns(&r), 1);
    r.postmen.postman(IDLE).pass(r.at(T0 + 1_000));
    assert_eq!((respawns(&r), r.attaches()), (1, 1));
    assert_eq!(typed_times(&r, "is it green?"), 1);
    assert_eq!(r.row(&id), None);
}

#[test]
fn resume_and_send_goes_on_while_the_files_still_say_stopped() {
    for (refuses, hangs, end) in [
        (false, false, None),
        (true, false, Some("refused")),
        (false, true, Some("timed_out")),
    ] {
        let r = rig();
        let id = stopped_by_the_user(&r, "is it green?");
        r.launched.refuses.store(refuses, Ordering::SeqCst);
        r.launched.hangs.store(hangs, Ordering::SeqCst);
        resend(&r, &id).unwrap();
        r.postmen.postman(IDLE).pass(r.at(T0 + 1_000));
        assert_eq!(typed_times(&r, "is it green?"), 1, "{end:?}");
        assert_eq!(r.row(&id), None);
        assert_eq!(noted(&r), [note("sent", None, end)]);
    }
}

#[test]
fn a_stopped_session_that_cannot_wake_says_why_and_stops_after_its_tries() {
    let r = refusing(CANT_WAKE, NO_JOB);
    let id = stopped_by_the_user(&r, "hi");
    resend(&r, &id).unwrap();
    let mut p = r.postmen.postman(IDLE);
    let mut at = T0 + 1_000;
    for n in 1..=DONE_STOPS_AFTER_TRIES {
        p.pass(r.at(at));
        assert_eq!(listed(&r, &id)["error"], CANT_WAKE_SHOWN, "try {n}");
        at = r.row(&id).unwrap().next_ms.unwrap();
    }
    p.pass(r.at(at));
    assert_eq!(r.row(&id).unwrap().state, State::Stopped);
    assert_eq!(r.typed(), "");
}

#[test]
fn an_attach_that_says_nothing_about_a_stopped_session_leaves_the_respawns_words() {
    let r = refusing(NO_WORDS, NO_JOB);
    let id = stopped_by_the_user(&r, "hi");
    resend(&r, &id).unwrap();
    r.postmen.postman(IDLE).pass(r.at(T0 + 1_000));
    let wire = listed(&r, &id);
    assert_eq!(
        (&wire["why"], &wire["error"]),
        (&json!("wake"), &json!(NO_JOB))
    );
}

#[test]
fn a_resume_wakes_a_stopped_session_only_for_its_own_message() {
    let r = rig();
    let id = stopped_by_the_user(&r, "first");
    let resumed = r.row(&id).unwrap();
    r.courier.resume(&resumed, Press::Button).unwrap();
    assert_eq!(r.courier.facts(&resumed, T0).job, Job::Done);
    let later = r.send("job-idle", "second");
    assert_eq!(r.courier.facts(&later, T0).job, Job::Vanished, "it starts");
    r.postmen.postman(IDLE).pass(r.at(T0 + 15_000));
    assert_eq!(r.courier.facts(&later, T0 + 15_000).job, Job::Stopped);
}

fn runs_then_stops_again(files: &FakeFiles) {
    runs(files);
    files.processes.lock().unwrap().clear();
    files.set_state(IDLE, "stopped");
}

fn stays_stopped(r: &Rig, id: &str, before: (usize, usize)) {
    r.postmen.postman(IDLE).pass(r.at(T0 + 600_000));
    assert_eq!(r.row(id).unwrap().state, State::Stopped);
    assert_eq!((respawns(r), r.attaches()), before, "nothing was started");
}

#[test]
fn a_session_stopped_again_after_a_resume_stays_stopped() {
    let r = rig();
    let id = stopped_by_the_user(&r, "hi");
    during_the_respawn(&r, runs_then_stops_again);
    resend(&r, &id).unwrap();
    assert_eq!(r.row(&id).unwrap().state, State::Queued);
    stays_stopped(&r, &id, (1, 0));
    assert_eq!(r.typed(), "");
}

#[test]
fn send_again_after_the_session_was_stopped_again_does_not_wake_it() {
    let r = refusing(PROMPT, NO_JOB);
    let id = stopped_by_the_user(&r, "is it green?");
    let unsure = Verdict::Unsure;
    r.verifier.waits.lock().unwrap().push_back(unsure);
    resend(&r, &id).unwrap();
    r.postmen.postman(IDLE).pass(r.at(T0 + 1_000));
    assert_eq!(r.row(&id).unwrap().state, State::Unsure);
    assert_eq!(typed_times(&r, "is it green?"), 1);
    let before = (respawns(&r), r.attaches());
    runs_then_stops_again(&r.files);
    r.ops
        .call(&app(), OUTBOX_RESEND, &json!({"id": id}))
        .unwrap();
    stays_stopped(&r, &id, before);
    assert_eq!(typed_times(&r, "is it green?"), 1);
}

#[test]
fn an_edit_of_a_message_that_stopped_after_its_tries_does_not_wake_the_session() {
    let r = refusing(CANT_WAKE, NO_JOB);
    let id = stopped_by_the_user(&r, "hi");
    resend(&r, &id).unwrap();
    let mut p = r.postmen.postman(IDLE);
    let mut at = T0 + 1_000;
    while r.row(&id).unwrap().state != State::Stopped {
        p.pass(r.at(at));
        at = r.row(&id).unwrap().next_ms.unwrap_or(at);
    }
    let before = (respawns(&r), r.attaches());
    let edit = json!({"id": id, "text": "hello"});
    r.ops.call(&app(), OUTBOX_EDIT, &edit).unwrap();
    assert_eq!(r.row(&id).unwrap().state, State::Queued);
    stays_stopped(&r, &id, before);
}

#[test]
fn a_session_stopped_again_while_acting_was_off_does_not_wake() {
    let r = refusing(PROMPT, NO_JOB);
    let id = stopped_by_the_user(&r, "hi");
    resend(&r, &id).unwrap();
    r.acting_switch().set(false);
    r.postmen.postman(IDLE).pass(r.at(T0 + 1_000));
    runs_then_stops_again(&r.files);
    r.acting_switch().set(true);
    stays_stopped(&r, &id, (1, 0));
    assert_eq!(r.typed(), "");
}

#[test]
fn resume_and_send_behind_an_earlier_stopped_message_says_so_and_starts_nothing() {
    let r = rig();
    r.verifier.waits.lock().unwrap().push_back(Verdict::Unsure);
    let first = r.send("job-idle", "first").id;
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(r.row(&first).unwrap().state, State::Unsure);
    r.files.set_state(IDLE, "stopped");
    let second = r.send("job-idle", "second").id;
    p.pass(r.at(T0 + UNSURE_HOLD_MS + 1_000));
    assert_eq!(r.row(&second).unwrap().state, State::Stopped);
    r.ops
        .call(&app(), OUTBOX_RESEND, &json!({"id": first}))
        .unwrap();
    p.pass(r.at(T0 + UNSURE_HOLD_MS + 2_000));
    assert_eq!(r.row(&first).unwrap().state, State::Stopped);
    let refused = resend(&r, &second).unwrap_err();
    assert_eq!(refused.message, "Send or remove the earlier message first.");
    assert_eq!(r.row(&second).unwrap().state, State::Stopped);
    assert_eq!(respawns(&r), 0);
    comes_up_during_the_respawn(&r);
    resend(&r, &first).unwrap();
    resend(&r, &second).unwrap();
    p.pass(r.at(T0 + UNSURE_HOLD_MS + 3_000));
    assert_eq!((r.row(&first), r.row(&second)), (None, None));
    assert_eq!((respawns(&r), typed_times(&r, "second")), (1, 1));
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
