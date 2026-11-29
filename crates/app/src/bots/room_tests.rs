use serde_json::{json, Value};

use super::*;
use crate::bots::renders::NOW_MS;
use crate::bots::renders_work::{blocked_get, parked_get, room_get, room_outputs};

fn room() -> Room {
    Room::from_reply(&room_get(), Some(&room_outputs())).expect("room")
}

#[test]
fn the_timeline_runs_oldest_first_and_says_who_did_each_step() {
    let room = room();
    let lines: Vec<&str> = room.timeline.iter().map(|e| e.line.as_str()).collect();
    assert_eq!(
        lines,
        vec![
            "Moved from Planning to Waiting for You, by planner",
            "Moved from Waiting for You to Building, by you",
            "A step started, by builder",
            "A note was added, by you",
        ]
    );
    assert!(room.timeline.windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
    assert!(room.has_more);
}

#[test]
fn tasks_carry_their_status() {
    let room = room();
    assert_eq!(room.tasks.len(), 5);
    assert_eq!(room.tasks[0].status, TaskStatus::Done);
    assert_eq!(room.tasks[3].status, TaskStatus::Doing);
    assert_eq!(room.tasks[4].status, TaskStatus::Open);
    assert_eq!(room.task_count, Some((3, 5)));
}

#[test]
fn a_note_says_who_it_is_for_and_which_run_used_it() {
    let room = room();
    assert_eq!(room.notes[0].for_line, "For next");
    assert_eq!(room.notes[0].used_line, "Used by run r2");
    assert_eq!(room.notes[1].used_line, "Not used yet");
    assert_eq!(room.notes[2].for_line, "For builder");
    assert!(!room.notes[0].by_agent);
    assert!(room.notes[1].by_agent);
}

#[test]
fn a_bots_note_is_cleaned_of_invisible_characters() {
    let room = room();
    let text = room.notes[1].text.as_deref().expect("text");
    assert_eq!(text, "The room reuses the board's header.");
}

#[test]
fn a_note_whose_words_the_daemon_hides_stays_hidden() {
    let reply = json!({"id": "i", "title": "t", "state": "building", "shown": "building",
                       "notes": [{"n": 1, "by": "app", "text": null}]});
    let room = Room::from_reply(&reply, None).expect("room");
    assert_eq!(room.notes[0].text, None);
}

#[test]
fn outputs_show_name_kind_size_and_step() {
    let room = room();
    assert_eq!(room.outputs[0].name, "o-12");
    assert_eq!(
        room.outputs[0].line,
        "report, 3 KB from planner, written by a bot"
    );
    assert!(!room.outputs[0].outside);
    assert_eq!(
        room.outputs[1].line,
        "log, 40 KB from builder, from outside, not checked"
    );
    assert!(room.outputs[1].outside);
}

#[test]
fn links_show_as_text_with_their_kind() {
    assert_eq!(room().links, vec!["Issue: acme/notchling#412"]);
}

#[test]
fn a_parked_room_says_why_and_when_it_resumes() {
    let room = Room::from_reply(&parked_get(), None).expect("room");
    assert_eq!(room.shown, Shown::Parked);
    assert_eq!(
        room.parked_text(NOW_MS).as_deref(),
        Some("Parked: the limit was reached. Resumes in 2h 5m")
    );
    assert_eq!(room.resets_ms, Some(NOW_MS + 2 * 3_600_000 + 5 * 60_000));
}

#[test]
fn a_blocked_room_shows_the_question_and_answers_it() {
    let room = Room::from_reply(&blocked_get(), None).expect("room");
    assert!(room.answers_question());
    assert!(room
        .question
        .as_deref()
        .is_some_and(|q| q.starts_with("Should the retry")));
    let request = steer_request("w2", "  Stop after 3.  ", true, "k1");
    assert_eq!(request.op, "work.steer");
    assert_eq!(request.args["answer"], json!(true));
    assert_eq!(request.args["text"], json!("Stop after 3."));
}

#[test]
fn the_reply_box_sends_a_steer_never_a_session_message() {
    let request = steer_request("w3", "Keep it small", false, "k2");
    assert_eq!(request.op, "work.steer");
    assert!(request.args.get("answer").is_none());
    assert_eq!(request.args["id"], json!("w3"));
    assert_eq!(request.args["key"], json!("k2"));
}

#[test]
fn every_send_gets_a_new_key() {
    let first = steer_key("w3", NOW_MS, 1);
    let second = steer_key("w3", NOW_MS, 2);
    let later = steer_key("w3", NOW_MS + 1, 1);
    assert_ne!(first, second);
    assert_ne!(first, later);
}

#[test]
fn a_note_must_have_words_and_stay_within_the_limit() {
    assert!(!can_send("   "));
    assert!(can_send("go on"));
    assert!(can_send(&"x".repeat(STEER_MAX)));
    assert!(!can_send(&"x".repeat(STEER_MAX + 1)));
}

#[test]
fn the_form_link_opens_only_on_github() {
    assert_eq!(
        form_url(&json!({"form": "https://github.com/acme/notchling/issues/new?title=x"}))
            .as_deref(),
        Some("https://github.com/acme/notchling/issues/new?title=x")
    );
    assert_eq!(form_url(&json!({"form": "https://example.com/new"})), None);
    assert_eq!(form_url(&json!({})), None);
}

#[test]
fn lines_keeps_breaks_drops_invisible_characters_and_caps() {
    assert_eq!(lines("a\u{200b}b\n\n\n\nc\u{0007}", 50), "ab\n\nc");
    let cut = lines(&"y".repeat(30), 10);
    assert_eq!(cut.chars().count(), 10);
    assert!(cut.ends_with('\u{2026}'));
}

#[test]
fn an_unknown_event_shows_its_name_as_data() {
    let line = event_line(&json!({"kind": "weird\u{202e}kind", "atMs": 1}));
    assert_eq!(line, "Event: weirdkind");
}

#[test]
fn a_reply_without_the_new_fields_still_makes_a_room() {
    let reply = json!({"id": "i", "title": "t", "state": "queued", "shown": "queued",
                       "project": "p",
                       "events": [{"atMs": 5, "kind": "transitioned", "to": "queued"}]});
    let room = Room::from_reply(&reply, None).expect("room");
    assert_eq!(room.timeline[0].line, "Moved to Queued");
    assert!(room.notes.is_empty() && room.children.is_empty() && !room.has_more);
}

#[test]
fn the_daemons_work_get_and_outputs_replies_make_a_room() {
    let get: Value = serde_json::from_str(include_str!("samples/work_get.json")).expect("json");
    let outputs: Value =
        serde_json::from_str(include_str!("samples/work_outputs.json")).expect("json");
    let room = Room::from_reply(&get, Some(&outputs)).expect("room");
    assert_eq!(room.title, "Retry the upload");
    assert_eq!(room.shown, Shown::WaitingForYou);
    assert_eq!(room.links, vec!["Issue: acme/app#412"]);
    assert_eq!(room.task_count, Some((1, 2)));
    assert_eq!(room.tasks[0].status, TaskStatus::Done);
    assert_eq!(room.tasks[1].status, TaskStatus::Open);
    let lines: Vec<&str> = room.timeline.iter().map(|e| e.line.as_str()).collect();
    assert_eq!(
        lines,
        vec![
            "Moved to Proposed, by session:parent",
            "Moved from Proposed to Waiting for You, by you",
            "A note was added, by Notchling",
            "A note was added, by you",
            "A step started, by Notchling",
        ]
    );
    assert_eq!(room.notes.len(), 2);
    assert_eq!(room.notes[0].for_line, "For next");
    assert_eq!(room.notes[0].used_line, "Not used yet");
    assert_eq!(room.notes[1].text.as_deref(), Some("Use the old client"));
    assert!(!room.has_more && room.session.is_none());
    assert_eq!(room.children.len(), 1);
    assert_eq!(room.children[0].title, "Cover the retry with a test");
    assert_eq!(room.outputs.len(), 1);
    assert_eq!(room.outputs[0].name, "findings.md");
    assert_eq!(
        room.outputs[0].line,
        "report, 1 KB from builder, written by a bot"
    );
}

#[test]
fn a_blocked_reply_keeps_the_question_and_a_skipped_task_its_word() {
    let reply = json!({"id": "i", "title": "t", "state": "blocked:building", "shown": "blocked",
                       "question": "Which one?", "choices": null,
                       "taskList": [{"n": "1", "title": "x", "status": "skipped"}]});
    let room = Room::from_reply(&reply, None).expect("room");
    assert_eq!(room.question.as_deref(), Some("Which one?"));
    assert_eq!(room.tasks[0].status, TaskStatus::Skipped);
    assert_eq!(room.tasks[0].status.word(), "Skipped");
}

#[test]
fn the_outputs_and_steer_requests_use_the_daemons_ops() {
    let outputs = outputs_request("w3");
    assert_eq!(outputs.op, ops::WORK_OUTPUTS);
    assert_eq!(outputs.args["id"], json!("w3"));
    assert_eq!(room_request("w3", 50).op, ops::WORK_GET);
    assert_eq!(steer_request("w3", "x", false, "k").op, ops::WORK_STEER);
}

#[test]
fn an_output_shows_its_name_and_a_child_its_title_when_the_daemon_gives_them() {
    let reply = json!({"id": "i", "title": "t", "state": "building", "shown": "building",
                       "children": [{"id": "w-2", "shown": "queued", "title": "Write the\u{200b} retry"},
                                    {"id": "w-3", "shown": "queued"}]});
    let outputs = json!({"outputs": [
        {"id": "o-1", "kind": "report", "name": "find\u{200b}ings.md", "size": 5, "bot": "planner", "trust": "bot"},
        {"id": "o-2", "kind": "report", "name": "", "size": 5, "bot": "planner", "trust": "bot"}]});
    let room = Room::from_reply(&reply, Some(&outputs)).expect("room");
    assert_eq!(room.outputs[0].name, "findings.md");
    assert_eq!(room.outputs[1].name, "o-2");
    assert_eq!(room.children[0].title, "Write the retry");
    assert_eq!(room.children[1].title, "w-3");
}
