use super::*;
use crate::acting::ops;
use crate::actions::SendFailure;
use crate::chat::outbox::{bubble, OutboxRow};
use crate::chat::rows::{tail_rows, Row};
use notchling_engine::outbox::{BEING_SENT, CHANGED, IN_QUEUE, NO_MESSAGE};

fn editing() -> Editing {
    Editing {
        chat_row: "job-a".into(),
        outbox_id: "o7".into(),
        session: "ab12cd34".into(),
        before: "a half-typed line".into(),
        was: "the queued text".into(),
        round: 1,
        save: Save::Settled,
    }
}

fn queued_row(text: &str) -> OutboxRow {
    OutboxRow::from_wire(&json!({
        "id": "o1", "session": "ab12cd34", "tool": "claude", "kind": "prompt", "text": text,
        "state": "queued", "position": 1, "queuedMs": 1, "updatedMs": 1, "via": "chat",
    }))
    .expect("a row")
}

#[test]
fn send_returns_and_clears_box_at_once() {
    let begun = begin(None, send_request("job-a", "hello", None), "hello");
    assert_eq!(begun.draft_after.as_deref(), Some(""));
    assert!(begun.shows_queued);
    let rows = tail_rows(&[], None, &[], &["hello".to_owned()], begun.shows_queued);
    let Row::User {
        outbox, sending, ..
    } = &rows[0]
    else {
        panic!("a user row");
    };
    assert!(!sending);
    let shown = outbox.as_ref().expect("a bubble before any delivery");
    assert_eq!(status_line(&shown.status), "Queued");
    assert!(shown.buttons.is_empty());
}

#[test]
fn edit_mode_sends_outbox_edit() {
    let editing = editing();
    let begun = begin(
        Some(&editing),
        send_request("job-a", "new words", None),
        "new words",
    );
    assert_eq!(begun.request.op, ops::OUTBOX_EDIT);
    assert_eq!(begun.request.args["id"], "o7");
    assert_eq!(begun.request.args["session"], "ab12cd34");
    assert_eq!(begun.request.args["text"], "new words");
    assert_eq!(begun.request.args["from"], "the queued text");
    assert_eq!(begun.draft_after, None);
    assert!(!begun.shows_queued);
    let end = editing.finished(Ok(()), "new words");
    assert!(end.leave);
    assert_eq!(end.draft.as_deref(), Some("a half-typed line"));
    assert_eq!(end.note, None);
    assert_eq!(editing.cancelled(), "a half-typed line");
}

#[test]
fn an_edit_of_a_message_that_is_gone_or_sent_keeps_the_text_as_a_draft() {
    for message in [NO_MESSAGE, IN_QUEUE] {
        let end = editing().finished(Err(message), "new words");
        assert!(end.leave, "{message}");
        assert_eq!(end.draft.as_deref(), Some(KEPT), "{message}");
        assert_eq!(end.note.as_deref(), Some("Already sent"), "{message}");
    }
}

#[test]
fn a_message_still_being_sent_is_not_called_sent() {
    let end = editing().finished(Err(BEING_SENT), "new words");
    assert!(!end.leave);
    assert_eq!(end.draft, None);
    assert_eq!(end.note.as_deref(), Some(BEING_SENT));
}

#[test]
fn a_box_left_as_the_message_was_gets_the_earlier_draft_back() {
    let open = editing();
    for unchanged in ["the queued text", " the queued text\n", "", "  "] {
        assert_eq!(open.left(unchanged), "a half-typed line", "{unchanged:?}");
    }
    assert_eq!(open.left("new words"), KEPT);
    let alone = Editing {
        before: String::new(),
        ..editing()
    };
    assert_eq!(alone.left("the queued text"), "");
    assert_eq!(alone.left("new words"), "new words");
}

const KEPT: &str = "new words\n\na half-typed line";

fn said(message: &str) -> SendFailure {
    SendFailure {
        message: message.to_owned(),
        data: None,
    }
}

#[test]
fn a_message_the_turn_started_on_ends_the_edit_with_the_daemons_words_in_any_language() {
    let started = SendFailure {
        data: Some(serde_json::json!({"reason": "started"})),
        ..said("Bereits gestartet.")
    };
    let typed = editing().refused(&started, "new words");
    let held = editing().hold_refused(&started, "new words");
    for end in [typed, held] {
        assert!(end.leave);
        assert_eq!(end.draft.as_deref(), Some(KEPT));
        assert_eq!(end.note.as_deref(), Some("Bereits gestartet."));
    }
}

#[test]
fn an_older_daemons_already_delivered_keeps_the_typed_text() {
    let delivered = said("Already delivered.");
    let typed = editing().refused(&delivered, "new words");
    let held = editing().hold_refused(&delivered, "new words");
    for end in [typed, held] {
        assert!(end.leave);
        assert_eq!(end.draft.as_deref(), Some(KEPT));
        assert_eq!(end.note.as_deref(), Some("Already sent"));
    }
}

#[test]
fn a_hold_refused_after_typing_keeps_the_edit_and_the_text() {
    let end = editing().hold_refused(&said("It's busy. Try again."), "new words");
    assert!(!end.leave);
    assert_eq!(end.draft, None);
    assert_eq!(end.note.as_deref(), Some("It's busy. Try again."));
}

#[test]
fn any_other_refusal_keeps_the_edit_open_with_the_daemons_words() {
    for message in [
        "Type a message first.",
        "That message is over 100 KB.",
        "That command opens a menu; open the session's terminal.",
        "Couldn't save the message.",
        "Notchling's daemon isn't running.",
    ] {
        let end = editing().finished(Err(message), "new words");
        assert!(!end.leave, "{message}");
        assert_eq!(end.draft, None, "{message}");
        assert_eq!(end.note.as_deref(), Some(message));
    }
}

#[test]
fn an_edit_is_lost_when_its_row_is_no_longer_in_the_outbox() {
    let editing = editing();
    assert!(editing.is_lost(&[]));
    assert!(editing.is_lost(&[queued_row("x")]));
    let mut here = queued_row("x");
    here.id = "o7".into();
    assert!(!editing.is_lost(&[queued_row("y"), here]));
}

#[test]
fn an_answer_ends_only_the_edit_that_asked() {
    let asked = editing();
    let ends = || asked.finished(Ok(()), "new words");
    assert_eq!(settle_edit(Some(&asked), &asked, ends()), Some(ends()));
    assert_eq!(settle_edit(None, &asked, ends()), None);
    let began_again = Editing {
        round: 2,
        ..editing()
    };
    assert_eq!(settle_edit(Some(&began_again), &asked, ends()), None);
    let another_row = Editing {
        outbox_id: "o8".into(),
        ..editing()
    };
    assert_eq!(settle_edit(Some(&another_row), &asked, ends()), None);
    let renamed = Editing {
        chat_row: "job-b".into(),
        ..editing()
    };
    assert_eq!(settle_edit(Some(&renamed), &asked, ends()), Some(ends()));
}

#[test]
fn an_edit_whose_request_is_in_flight_is_not_lost() {
    let mut asked = editing();
    assert!(asked.lost("job-a", &[]));
    assert!(!asked.lost("job-b", &[]));
    asked.save = Save::Asked("new words".into());
    assert!(!asked.lost("job-a", &[]));
    assert!(asked.is_lost(&[]));
}

#[test]
fn edit_mode_attaches_nothing_to_the_message() {
    let files = vec![std::path::PathBuf::from("/tmp/a.png")];
    let editing = editing();
    assert!(attachments_for(Some(&editing), "job-a", files.clone()).is_empty());
    assert_eq!(
        attachments_for(Some(&editing), "job-b", files.clone()),
        files
    );
    assert_eq!(attachments_for(None, "job-a", files.clone()), files);
}

#[test]
fn cluster_row_sends_through_the_outbox_like_a_local_one() {
    let remote = send_request("n1/job-a", "hi", None);
    assert_eq!(remote.op, ops::SESSION_SEND);
    assert_eq!(remote.args["id"], "n1/job-a");
    let local = send_request("job-a", "hi", None);
    assert_eq!(local.op, ops::SESSION_SEND);
    assert_eq!(local.args["id"], "job-a");
    assert!(local.args.get("options").is_none());
}

#[test]
fn a_codex_pick_rides_as_options_and_an_empty_one_does_not() {
    let pick = Pick {
        model: Some("gpt-x".into()),
        effort: Some("high".into()),
    };
    let sent = send_request("codex:t1", "go", Some(&pick));
    assert_eq!(
        sent.args["options"],
        json!({"model": "gpt-x", "effort": "high"})
    );
    let none = send_request("codex:t1", "go", Some(&Pick::default()));
    assert!(none.args.get("options").is_none());
}

#[test]
fn every_status_has_words_and_every_button_a_label_and_an_id() {
    let words = [
        (Status::Queued, "Queued"),
        (
            Status::QueuedRetry,
            "Couldn't reach the session, trying again",
        ),
        (Status::Checking, "Checking the session…"),
        (Status::Unreadable, "Can't read the session's status"),
        (Status::WaitingDialog, "Waiting for a dialog"),
        (Status::WaitsForTurn, "Waiting for the turn to end"),
        (
            Status::WaitsForQueue(Tool::Claude),
            "Waiting for Claude Code to read the message before",
        ),
        (
            Status::WaitsForQueue(Tool::Codex),
            "Waiting for Codex to read the message before",
        ),
        (Status::WaitsForPrevious, "Waiting for the message before"),
        (Status::Editing, "Editing"),
        (Status::Sending, "Sending…"),
        (
            Status::QueuedInSession(Tool::Claude),
            "In Claude Code's queue",
        ),
        (
            Status::QueuedInSession(Tool::Antigravity),
            "In Antigravity's queue",
        ),
        (Status::Sent, "Sent"),
        (Status::MayBeIn, "May already be in the session"),
        (Status::NotSent, "Not sent"),
        (
            Status::NeverRead(None),
            "Not sent: the session ended before reading it",
        ),
        (
            Status::BoxHasText("other words".into()),
            "Box has other text: other words",
        ),
        (Status::Stopped, "Session stopped"),
        (Status::NotFound, "Session not found"),
    ];
    for (status, want) in words {
        assert_eq!(status_line(&status), want);
    }
    let labels = [
        (Button::Edit, "Edit"),
        (Button::Remove, "Remove"),
        (Button::Retry, "Retry"),
        (Button::MarkAsSent, "Mark as Sent"),
        (Button::ClearBoxAndSend, "Clear Box and Send"),
        (Button::ResumeAndSend, "Resume and Send"),
        (Button::Steer, "Steer"),
        (Button::TakeBack, "Take Back"),
        (Button::StopCommand, "Stop Command"),
    ];
    let mut ids = std::collections::HashSet::new();
    for (button, want) in labels {
        assert_eq!(button_label(button), want);
        assert!(ids.insert(button_id(button)));
    }
}

#[test]
fn a_long_box_text_is_cut_to_one_short_line() {
    let long = "w ".repeat(400);
    let line = status_line(&Status::BoxHasText(long.trim().to_owned()));
    assert!(line.ends_with('…'));
    assert!(line.chars().count() < 200);
    let row = queued_row("x");
    assert_eq!(bubble(&row).status, Status::Queued);
}

#[test]
fn every_render_state_makes_its_bubbles() {
    for state in crate::chat::renders::OUTBOX_STATES {
        let shown = crate::chat::renders::outbox_preview(state).unwrap_or_default();
        assert!(!shown.is_empty(), "{state}");
    }
    assert!(crate::chat::renders::outbox_preview("nothing").is_none());
    let three = crate::chat::renders::outbox_preview("three").unwrap_or_default();
    assert_eq!(three.len(), 3);
}

#[test]
fn a_saved_edit_leaves_only_what_was_typed_since() {
    let open = Editing {
        before: "earlier".into(),
        ..editing()
    };
    for (now, added) in [
        ("sent words", ""),
        ("  ", ""),
        ("sent words and more", "and more\n\n"),
        ("sent words\nand more", "and more\n\n"),
        ("first, sent words", "first,\n\n"),
        ("sent wordsmith", "sent wordsmith\n\n"),
        ("sent other words", "sent other words\n\n"),
        ("a new line", "a new line\n\n"),
    ] {
        let end = open.saved("sent words", now);
        assert!(end.leave, "{now:?}");
        assert_eq!(end.draft, Some(format!("{added}earlier")), "{now:?}");
    }
}

#[test]
fn an_edit_refused_because_the_message_changed_stays_open_and_asks_for_the_current_text() {
    let end = editing().finished(Err(CHANGED), "my words");
    assert!(!end.leave);
    assert_eq!(end.draft, None);
    assert!(end.refresh);
    let note = end.note.expect("a note");
    assert!(note.contains("changed"), "{note}");
    for end in [
        editing().finished(Ok(()), "x"),
        editing().finished(Err("boom"), "x"),
        editing().finished(Err(NO_MESSAGE), "x"),
    ] {
        assert!(!end.refresh);
    }
}

#[test]
fn the_current_text_of_a_changed_row_is_read_from_the_feed() {
    let mut joined = queued_row("the queued text\n\nand more");
    joined.id = "o7".into();
    let rows = [queued_row("other"), joined];
    assert_eq!(
        editing().current_text(&rows),
        Some("the queued text\n\nand more")
    );
    let unchanged = {
        let mut row = queued_row("the queued text");
        row.id = "o7".into();
        [row]
    };
    assert_eq!(editing().current_text(&unchanged), None);
    assert_eq!(editing().current_text(&[queued_row("x")]), None);
}

#[test]
fn an_open_edit_renews_its_hold_well_before_the_lease_runs_out() {
    let open = editing();
    const { assert!(HOLD_RENEW_MS * 2 <= HOLD_LEASE_MS) };
    assert!(!hold_due(Some(&open), 1_000, 1_000 + HOLD_RENEW_MS - 1));
    assert!(hold_due(Some(&open), 1_000, 1_000 + HOLD_RENEW_MS));
    assert!(!hold_due(None, 0, i64::MAX));
    let saving = Editing {
        save: Save::Asked("new words".into()),
        ..editing()
    };
    assert!(!hold_due(Some(&saving), 0, i64::MAX));
}

#[test]
fn a_refused_hold_ends_the_edit_and_says_why() {
    let open = editing();
    for message in [NO_MESSAGE, IN_QUEUE] {
        let end = open.hold_refused(&said(message), "my words");
        assert!(end.leave, "{message}");
        assert_eq!(end.draft.as_deref(), Some("my words\n\na half-typed line"));
        assert_eq!(end.note.as_deref(), Some(t::chat::outbox_already_sent()));
    }
    let end = open.hold_refused(&said("Couldn't reach Notchling."), "the queued text");
    assert!(end.leave);
    assert_eq!(end.draft.as_deref(), Some("a half-typed line"));
    assert_eq!(end.note.as_deref(), Some("Couldn't reach Notchling."));
    assert!(!end.refresh);
}

#[test]
fn a_sent_word_counts_as_kept_only_whole_or_typed_on_at_the_very_end() {
    for (text, sent) in [
        ("queued words first", "queued words first"),
        ("queued words first then", "queued words first"),
        ("queued more words first", "queued words first"),
        ("queued words firster", "queued words first"),
        ("say no more", "no"),
        ("noted", "no"),
        ("anything", ""),
    ] {
        assert!(holds_words(text, sent), "{text:?} {sent:?}");
    }
    for (text, sent) in [
        ("not now", "no"),
        ("queued wordsmith first", "queued words first"),
        ("queued firster words", "queued words first"),
        ("queued first", "queued words first"),
        ("queued words", "queued words first"),
        ("queued words firster then", "queued words first"),
        ("", "no"),
    ] {
        assert!(!holds_words(text, sent), "{text:?} {sent:?}");
    }
}

#[test]
fn a_lost_answer_from_another_mac_may_mean_the_save_went_in() {
    let local = "codex:abc";
    let remote = "fedcba9876543210/codex:abc";
    let lost = said("the cluster node didn't answer");
    assert!(may_have_gone_in(&lost, remote));
    assert!(!may_have_gone_in(&lost, local));
    for refused in [CHANGED, BEING_SENT, NO_MESSAGE] {
        assert!(!may_have_gone_in(&said(refused), remote), "{refused}");
    }
}

#[test]
fn words_that_may_have_been_sent_never_count_as_unsent() {
    let open = Editing {
        save: Save::Unanswered("the queued text, mine ".into()),
        ..editing()
    };
    for (typed, left, unsure) in [
        ("the queued text, mine ", "", "the queued text, mine"),
        ("the queued text, mine", "", "the queued text, mine"),
        (
            "the queued text, mine and more",
            "and more",
            "the queued text, mine",
        ),
        (
            "before the queued text, mine ",
            "before",
            "the queued text, mine",
        ),
        ("the queued text, yours", "", "the queued text, yours"),
        ("the queued text", "", "the queued text, mine"),
        ("", "", "the queued text, mine"),
    ] {
        assert_eq!(
            open.left(typed),
            both(left, "a half-typed line"),
            "{typed:?}"
        );
        assert_eq!(open.unsure(typed).as_deref(), Some(unsure), "{typed:?}");
        for why in ["sent", "joined", "removed"] {
            let end = open.removed(why, typed);
            assert_eq!((end.leave, end.note), (true, None), "{typed:?}");
        }
    }
    let same = Editing {
        save: Save::Unanswered("the queued text\n".into()),
        ..editing()
    };
    assert_eq!(same.unsure("new words"), None, "nothing was changed by it");
    assert_eq!(same.left("new words"), KEPT);
}

#[test]
fn only_an_answer_or_the_message_itself_ends_the_doubt() {
    let mut open = Editing {
        save: Save::Unanswered("mine ".into()),
        ..editing()
    };
    for refusal in [CHANGED, BEING_SENT] {
        let failure = SendFailure {
            message: refusal.into(),
            data: None,
        };
        assert_eq!(open.after("again", &failure), open.save, "{refusal}");
    }
    assert!(!open.went_in("the queued text"));
    assert!(!open.went_in("theirs"));
    assert_eq!(open.unanswered(), Some("mine "));
    assert!(open.went_in("mine"));
    assert_eq!((open.was.as_str(), open.unanswered()), ("mine", None));
    assert!(!open.went_in("mine"));
}
