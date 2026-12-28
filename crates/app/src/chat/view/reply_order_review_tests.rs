use std::path::PathBuf;

use gpui::TestAppContext;
use notchling_local_api::ops;
use serde_json::json;

use super::*;
use crate::chat::composer::Add;

fn new_bot_chat(chat: &mut Chat) -> String {
    let row = "bot:personal/helper/0".to_owned();
    let id = row.clone();
    chat.act(|view, cx| {
        let mut session = view.selected_session().unwrap().clone();
        session.agent.id = id.clone();
        session.agent.at_prompt = true;
        session.tool = crate::chat::data::Tool::Notchling;
        view.sessions.insert(0, session);
        view.selected = Some(id);
        cx.notify();
    });
    row
}

fn pick_new_chat(chat: &mut Chat) {
    chat.act(|view, cx| {
        let session = view.selected_session().unwrap().clone();
        crate::chat::view::tool::adapter(&session).pick(view, "bot-conversation", "new-chat", cx);
    });
}

#[gpui::test]
fn a_slash_command_from_the_add_menu_replaces_the_marked_text(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    let view = chat.view.clone();
    chat.window
        .update(|window, cx| view.update(cx, |view, cx| view.pick_add(Add::Slash, window, cx)));
    let typed = chat.box_text();
    assert!(typed.starts_with('/'), "{typed}");
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), Vec::<String>::new());
    assert_eq!(chat.box_text(), typed);
    let row = chat.row(0);
    chat.act(|view, _| assert_eq!(view.tools.draft(&row), typed));
}

#[gpui::test]
fn send_as_text_puts_the_new_text_in_the_draft(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let row = chat.row(0);
    chat.type_more("/nosuchcommand");
    chat.window.run_until_parked();
    chat.act(|view, cx| {
        view.tools.gate.start(&row, Job::Remove);
        view.send_as_text(cx);
    });
    let typed = chat.box_text();
    assert_ne!(typed, "/nosuchcommand");
    chat.act(|view, _| assert_eq!(view.tools.draft(&row), typed));
}

#[gpui::test]
fn a_bots_new_chat_takes_the_mark_off_and_keeps_the_text(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    new_bot_chat(&mut chat);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    pick_new_chat(&mut chat);
    chat.settle(&[]);
    assert_eq!(chat.asked_the_bot(), ["bots.chat.new"]);
    let row = "bot:personal/helper/0";
    chat.act(|view, _| assert_eq!(view.tools.draft(row), "two"));
}

#[gpui::test]
fn a_bots_new_chat_is_refused_behind_a_reply_or_a_new_chat(cx: &mut TestAppContext) {
    for job in [Job::Reply, Job::NewChat] {
        let mut chat = open(cx);
        let row = new_bot_chat(&mut chat);
        chat.act(|view, _| {
            view.tools.gate.start(&row, job);
        });
        pick_new_chat(&mut chat);
        chat.settle(&[]);
        assert_eq!(chat.asked_the_bot(), Vec::<String>::new(), "{job:?}");
        assert_eq!(
            chat.note(),
            Some((row, notchling_locale::chat::session_action_busy())),
            "{job:?}"
        );
    }
}

fn seed_queued(chat: &mut Chat, text: &str) {
    chat.act(|view, _| {
        let agent = &view.selected_session().unwrap().agent;
        view.source.seed_outbox(&[json!({
            "id": "q1", "session": agent.outbox_key(), "tool": "claude", "kind": "prompt",
            "text": text, "state": "queued", "position": 1,
            "queuedMs": 10_000, "updatedMs": 10_000, "via": "chat",
        })]);
        assert_eq!(view.source.outbox_rows(agent).len(), 1);
    });
}

#[gpui::test]
fn nothing_acts_on_a_session_while_it_is_removed(cx: &mut TestAppContext) {
    let mut acted = Vec::new();
    for what in [
        "run command",
        "retry",
        "model",
        "stop",
        "option",
        "edit",
        "steer",
    ] {
        let mut chat = open(cx);
        let row = chat.row(0);
        seed_queued(&mut chat, "queued");
        if what == "retry" {
            stalled(&mut chat);
        }
        let did = chat.act(|view, cx| {
            view.tools.adopted.insert(row.clone(), row.clone());
            view.remove_row(row.clone(), cx);
            assert!(view.tools.gate.removing(&row), "{what}");
            match what {
                "run command" => view.run_command("ls", RunHow::Send, cx),
                "retry" => view.retry_stalled(cx),
                "model" => view.pick_claude(Kind::Model, "opus", cx),
                "stop" => view.stop(cx),
                "option" => view.set_notchling_option("model", "some-model", cx),
                "edit" => view.outbox_press("q1", crate::chat::outbox::Button::Edit, "", cx),
                _ => view.steer_text("q1", "n1", &row, "go left".to_owned(), cx),
            }
            view.tools.editing.is_some()
                || view.tools.gate.flying(
                    &row,
                    &[Job::Reply, Job::Retry, Job::Pick, Job::Stop, Job::Outbox],
                )
        });
        if did {
            acted.push(what);
        }
    }
    assert_eq!(acted, Vec::<&str>::new());
}

fn two_of(chat: &mut Chat, tool: Tool) {
    let rows = [chat.row(0), chat.row(1)];
    chat.act(|view, _| {
        view.tools.agy_channel = "acp".to_owned();
        for session in view
            .sessions
            .iter_mut()
            .filter(|s| rows.contains(&s.agent.id))
        {
            session.tool = tool;
        }
    });
}

fn host(chat: &mut Chat, row: usize, terminal: bool) {
    let row = chat.row(row);
    chat.act(|view, _| {
        let state = crate::tools::agent_state::HostState {
            open: true,
            terminal,
            ..Default::default()
        };
        view.tools.notchling = Some((row, state));
    });
}

fn held_elsewhere(chat: &mut Chat, elsewhere: bool) {
    let note = elsewhere.then_some(notchling_engine::tools::agy::elsewhere::OTHER_NOTE);
    chat.act(|view, _| {
        view.tools.agy = crate::tools::requests::parse_conversation(&json!({
            "open": true, "working": false, "elsewhere": note,
            "conversation": {"items": []},
        }));
        assert!(view.tools.agy.is_some());
    });
}

fn assert_kept_for_later(chat: &mut Chat, case: &str) {
    assert_eq!(chat.texts(), Vec::<String>::new(), "{case}");
    let row = chat.row(0);
    assert_eq!(
        chat.note(),
        Some((row.clone(), notchling_locale::chat::reply_not_sent())),
        "{case}"
    );
    chat.act(|view, _| assert!(!view.tools.gate.marked(&row), "{case}"));
    chat.go(0);
    assert_eq!(chat.box_text(), "two", "{case}");
}

fn look_at_other(chat: &mut Chat) {
    let other = chat.row(1);
    chat.act(|view, cx| {
        view.selected = Some(other);
        view.show_draft(cx);
    });
}

#[gpui::test]
fn a_terminal_on_the_open_notchling_session_says_nothing_about_another(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    two_of(&mut chat, Tool::Notchling);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    look_at_other(&mut chat);
    host(&mut chat, 1, true);
    chat.settle(&["o1"]);
    assert_kept_for_later(&mut chat, "open one in a terminal");
}

#[gpui::test]
fn a_free_open_notchling_session_says_nothing_about_another(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    two_of(&mut chat, Tool::Notchling);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    look_at_other(&mut chat);
    host(&mut chat, 1, false);
    chat.settle(&["o1"]);
    assert_kept_for_later(&mut chat, "open one free");
}

#[gpui::test]
fn an_antigravity_session_open_elsewhere_says_nothing_about_another(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    two_of(&mut chat, Tool::Antigravity);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    look_at_other(&mut chat);
    held_elsewhere(&mut chat, true);
    chat.settle(&["o1"]);
    assert_kept_for_later(&mut chat, "open one elsewhere");
}

#[gpui::test]
fn a_free_open_antigravity_session_says_nothing_about_another(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    two_of(&mut chat, Tool::Antigravity);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    look_at_other(&mut chat);
    held_elsewhere(&mut chat, false);
    chat.settle(&["o1"]);
    assert_kept_for_later(&mut chat, "open one free");
}

fn marked_for_open_notchling(cx: &mut TestAppContext, terminal: bool) -> Vec<String> {
    let mut chat = open(cx);
    two_of(&mut chat, Tool::Notchling);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    host(&mut chat, 0, terminal);
    chat.settle(&["o1"]);
    chat.texts()
}

#[gpui::test]
fn an_open_notchling_session_in_a_terminal_keeps_the_text(cx: &mut TestAppContext) {
    assert_eq!(marked_for_open_notchling(cx, true), Vec::<String>::new());
}

#[gpui::test]
fn a_free_open_notchling_session_gets_the_text(cx: &mut TestAppContext) {
    assert_eq!(marked_for_open_notchling(cx, false), ["two"]);
}

#[gpui::test]
fn editing_a_queued_message_takes_the_mark_off(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    seed_queued(&mut chat, "two");
    chat.act(|view, cx| view.outbox_press("q1", crate::chat::outbox::Button::Edit, "", cx));
    let row = chat.row(0);
    chat.act(|view, _| {
        assert!(view.tools.editing.is_some());
        assert!(!view.tools.gate.marked(&row));
    });
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.texts(), Vec::<String>::new());
}

#[gpui::test]
fn a_failed_stop_leaves_another_sessions_stop_shown(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.failing.lock().unwrap().push("session.interrupt");
    let other = chat.row(1);
    chat.act(|view, cx| {
        view.stop(cx);
        view.tools.stopping = Some((other.clone(), 1));
    });
    chat.answer(&[]);
    chat.act(|view, _| assert_eq!(view.tools.stopping, Some((other, 1))));
}

#[gpui::test]
fn a_session_under_a_new_id_keeps_its_draft_and_attachments(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let old = chat.row(0);
    chat.type_more("kept");
    chat.window.run_until_parked();
    chat.act(|view, cx| {
        view.set_attached(&old, &[PathBuf::from("/work/a.png")], cx);
        view.finish_send(
            old.clone(),
            "one".to_owned(),
            false,
            false,
            Ok(json!({"id": "continued"})),
            cx,
        );
        assert_eq!(view.selected.as_deref(), Some("continued"));
        assert_eq!(view.tools.editor.read(cx).text(), "kept");
        assert_eq!(view.attached("continued"), [PathBuf::from("/work/a.png")]);
        assert!(view.tools.adopted.is_empty());
        assert_eq!(view.tools.draft(&old), "");
        assert!(view.attached(&old).is_empty());
    });
}

#[gpui::test]
fn send_anyway_holds_after_another_session_is_opened(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("/nosuchcommand");
    chat.act(|view, cx| view.stop(cx));
    chat.act(|view, cx| view.send_anyway(cx));
    chat.go(1);
    chat.type_more("mine");
    chat.answer(&[Ok("o1")]);
    let row = chat.row(0);
    assert_eq!(chat.sent(), [(row, "/nosuchcommand".to_owned())]);
    assert_eq!(chat.box_text(), "mine");
}

#[gpui::test]
fn a_failed_change_keeps_the_text_from_going(cx: &mut TestAppContext) {
    let mut wrong = Vec::new();
    for (what, op) in [
        ("model", ""),
        ("antigravity option", ops::AGY_SET_OPTION),
        ("notchling option", ops::AGENT_SET_OPTION),
        ("resume", ops::SESSION_RESUME),
    ] {
        let mut chat = open(cx);
        let row = chat.row(0);
        chat.failing.lock().unwrap().push(op);
        chat.act(|view, cx| match what {
            "model" => view.pick_claude(Kind::Model, "opus", cx),
            "antigravity option" => view.set_agy_option("model", "some-model", cx),
            "notchling option" => view.set_notchling_option("model", "some-model", cx),
            _ => view.resume_via_daemon(&row, cx),
        });
        chat.enter("two");
        if what == "model" {
            chat.answer(&[Err("That failed."), Ok("o1")]);
        } else {
            chat.answer(&[Ok("o1")]);
        }
        if chat.texts().iter().any(|text| text == "two") || chat.box_text() != "two" {
            wrong.push(what);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

#[gpui::test]
fn a_failed_new_chat_keeps_the_text_from_going(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    new_bot_chat(&mut chat);
    chat.failing.lock().unwrap().push("bots.chat.new");
    pick_new_chat(&mut chat);
    chat.enter("two");
    chat.settle(&[]);
    assert_eq!(chat.asked_the_bot(), ["bots.chat.new"]);
    assert_eq!(chat.box_text(), "two");
}

#[gpui::test]
fn escape_takes_the_mark_off(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.enter("one");
    chat.enter("two");
    chat.window.update(|window, cx| {
        window.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
    });
    let row = chat.row(0);
    chat.act(|view, _| assert!(!view.tools.gate.marked(&row)));
    chat.answer(&[Ok("o1"), Ok("o2")]);
    assert_eq!(chat.texts(), ["one"]);
    assert_eq!(chat.box_text(), "two");
}

#[gpui::test]
fn a_starting_session_gets_its_id_and_then_the_marked_text(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.mark_starting("first");
    chat.enter("two");
    let row = chat.row(0);
    chat.act(|view, cx| {
        view.tools.live.named.insert(row, "named".to_owned());
        view.follow_starting_drafts(cx);
    });
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.sent(), [("named".to_owned(), "two".to_owned())]);
}

#[gpui::test]
fn a_renamed_session_gets_its_marked_text(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    chat.act(|view, cx| view.stop(cx));
    chat.enter("two");
    let row = chat.row(0);
    chat.act(|view, cx| {
        view.rekey_draft(&row, "renamed", cx);
        view.selected = Some("renamed".to_owned());
        view.show_draft(cx);
    });
    chat.answer(&[Ok("o1")]);
    assert_eq!(chat.sent(), [("renamed".to_owned(), "two".to_owned())]);
}

#[gpui::test]
fn the_clock_under_a_message_is_taken_away_when_it_stops(cx: &mut TestAppContext) {
    let mut chat = open(cx);
    let second = |chat: &mut Chat| {
        chat.act(|view, cx| {
            let shown = view.parts.conversation.read(cx);
            shown.input.as_ref().and_then(|input| input.second)
        })
    };
    chat.act(|view, cx| {
        view.outbox_second = Some(5);
        view.refresh_conversation(cx);
    });
    assert_eq!(second(&mut chat), Some(5));
    chat.act(|view, cx| view.outbox_clock(cx));
    chat.window.run_until_parked();
    assert_eq!(second(&mut chat), None);
}
