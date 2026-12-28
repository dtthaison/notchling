use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use notchling_engine::sessions::AgentGroup;
use notchling_engine::transcript::model::{ChatItem, Conversation, ItemKind};
use notchling_local_api::{topics, Event};
use notchling_locale as t;
use serde_json::{json, Value};

use super::ChatView;
use crate::chat::data::{DataRoot, Session, Tool};
use crate::session_source::SessionSource;

fn settle(window: &mut VisualTestContext) {
    window.executor().advance_clock(Duration::from_millis(500));
    window.run_until_parked();
}

fn open(cx: &mut TestAppContext) -> (Entity<ChatView>, VisualTestContext) {
    let source = Arc::new(SessionSource::attached());
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::with_source(DataRoot::fixture(&fixture), source, window, cx)
        })
    });
    let mut window = window.clone();
    settle(&mut window);
    (chat, window)
}

fn show(chat: &Entity<ChatView>, window: &mut VisualTestContext, row: &str, tool: Tool) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let mut agent = view.selected_session().unwrap().agent.clone();
            agent.id = row.to_owned();
            agent.group = AgentGroup::Completed;
            agent.node = None;
            agent.config_dir = None;
            view.sessions.retain(|s| s.agent.id != row);
            view.sessions.push(Session {
                agent,
                tool,
                transcript: None,
            });
            view.selected = Some(row.to_owned());
            cx.notify();
        })
    });
    settle(window);
}

fn daemon_says(chat: &Entity<ChatView>, window: &mut VisualTestContext, event: &str, data: Value) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let event = event.to_owned();
            view.source.seed_event(Event { event, data });
            view.sync_tools(cx);
        })
    });
    settle(window);
}

fn codex(chat: &Entity<ChatView>, window: &mut VisualTestContext, state: &str, why: Option<&str>) {
    let mut data = json!({"id": "codex:s1", "session": "s1", "state": state});
    if let Some(why) = why {
        data["error"] = json!(why);
    }
    daemon_says(chat, window, topics::CODEX_TURN, data);
}

fn note_over(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
    row: &str,
    items: Vec<ItemKind>,
) -> Option<String> {
    window.update(|_, cx| {
        chat.update(cx, |view, _| {
            view.selected = Some(row.to_owned());
            let items = items.into_iter().enumerate().map(|(n, kind)| ChatItem {
                id: format!("i{n}"),
                kind,
                date: None,
            });
            view.conversation = Arc::new(Conversation {
                items: items.collect(),
                ..Conversation::default()
            });
            view.turn_failed_note()
        })
    })
}

fn asked() -> Vec<ItemKind> {
    vec![ItemKind::user("hi")]
}

fn asked_and_told(line: &str) -> Vec<ItemKind> {
    vec![
        ItemKind::user("hi"),
        ItemKind::notice(line, "exclamationmark.triangle"),
        ItemKind::TurnEnd {
            seconds: 1.0,
            model: None,
        },
    ]
}

fn said(why: &str) -> Option<String> {
    Some(t::chat::turn_failed(why))
}

#[gpui::test]
fn a_failed_turn_is_said_in_its_chat_until_the_next_one_starts(cx: &mut TestAppContext) {
    let (chat, mut window) = open(cx);
    show(&chat, &mut window, "codex:s1", Tool::Codex);
    codex(&chat, &mut window, "started", None);
    codex(
        &chat,
        &mut window,
        "failed",
        Some("Codex exited with code 1."),
    );
    let note = note_over(&chat, &mut window, "codex:s1", asked());
    assert_eq!(note, said("Codex exited with code 1."));
    show(&chat, &mut window, "codex:other", Tool::Codex);
    assert_eq!(note_over(&chat, &mut window, "codex:other", asked()), None);
    show(&chat, &mut window, "codex:s1", Tool::Codex);
    let note = note_over(&chat, &mut window, "codex:s1", asked());
    assert_eq!(note, said("Codex exited with code 1."));
    codex(&chat, &mut window, "started", None);
    assert_eq!(note_over(&chat, &mut window, "codex:s1", asked()), None);
    codex(&chat, &mut window, "ended", None);
    assert_eq!(note_over(&chat, &mut window, "codex:s1", asked()), None);
}

#[gpui::test]
fn a_failure_the_transcript_already_shows_is_not_said_twice(cx: &mut TestAppContext) {
    let (chat, mut window) = open(cx);
    show(&chat, &mut window, "codex:s1", Tool::Codex);
    codex(&chat, &mut window, "failed", Some("Usage limit reached."));
    let told = asked_and_told("Usage limit reached.");
    assert_eq!(note_over(&chat, &mut window, "codex:s1", told), None);
    codex(
        &chat,
        &mut window,
        "failed",
        Some("Bad key *** was refused"),
    );
    let told = asked_and_told("Bad key sk-ant-api03-abcdefgh was refused");
    assert_eq!(note_over(&chat, &mut window, "codex:s1", told), None);
    let other = asked_and_told("Reconnecting...");
    let note = note_over(&chat, &mut window, "codex:s1", other);
    assert_eq!(note, said("Bad key *** was refused"));
    let mut earlier = asked_and_told("Bad key sk-1 was refused");
    earlier.push(ItemKind::user("again"));
    let note = note_over(&chat, &mut window, "codex:s1", earlier);
    assert_eq!(note, said("Bad key *** was refused"));
}

#[gpui::test]
fn a_clipped_reason_the_chat_already_shows_is_not_said_twice(cx: &mut TestAppContext) {
    let (chat, mut window) = open(cx);
    show(&chat, &mut window, "codex:s1", Tool::Codex);
    let clipped = "Bad key *** was refused: <html>\u{2026}";
    codex(&chat, &mut window, "failed", Some(clipped));
    let whole = "Bad key sk-1 was refused: <html><body>503</body></html>";
    let told = asked_and_told(whole);
    assert_eq!(note_over(&chat, &mut window, "codex:s1", told), None);
    window.update(|_, cx| chat.update(cx, |view, _| view.tools.error = Some(whole.into())));
    assert_eq!(note_over(&chat, &mut window, "codex:s1", asked()), None);
    window.update(|_, cx| chat.update(cx, |view, _| view.tools.error = None));
    let note = note_over(&chat, &mut window, "codex:s1", asked());
    assert_eq!(note, said(clipped));
}

#[gpui::test]
fn a_stopped_turn_and_a_refused_option_say_nothing(cx: &mut TestAppContext) {
    let (chat, mut window) = open(cx);
    show(&chat, &mut window, "agy:a1", Tool::Antigravity);
    let changed = |change: &str, why: Option<&str>| json!({"id": "agy:a1", "row": null, "change": change, "error": why});
    for data in [
        changed("turn_started", None),
        changed("turn_ended", None),
        changed("option_failed", Some("no such model")),
        changed("load_failed", Some("no such conversation")),
    ] {
        daemon_says(&chat, &mut window, topics::SESSION_CHANGED, data);
    }
    assert_eq!(note_over(&chat, &mut window, "agy:a1", asked()), None);
    let died = changed("turn_ended", Some("The model is not available."));
    daemon_says(&chat, &mut window, topics::SESSION_CHANGED, died);
    let note = note_over(&chat, &mut window, "agy:a1", asked());
    assert_eq!(note, said("The model is not available."));
    let next = changed("turn_started", None);
    daemon_says(&chat, &mut window, topics::SESSION_CHANGED, next);
    assert_eq!(note_over(&chat, &mut window, "agy:a1", asked()), None);
}

#[gpui::test]
fn a_restarted_app_reads_the_failure_from_the_daemons_row(cx: &mut TestAppContext) {
    let (chat, mut window) = open(cx);
    show(&chat, &mut window, "codex:s1", Tool::Codex);
    let listed = json!({"rows": [{"id": "codex:s1", "turnFailed": "Usage limit reached."}]});
    daemon_says(&chat, &mut window, topics::SESSIONS_OTHERS, listed);
    show(&chat, &mut window, "codex:s1", Tool::Codex);
    let note = note_over(&chat, &mut window, "codex:s1", asked());
    assert_eq!(note, said("Usage limit reached."));
    codex(&chat, &mut window, "started", None);
    codex(&chat, &mut window, "ended", None);
    assert_eq!(note_over(&chat, &mut window, "codex:s1", asked()), None);
}

fn listed(chat: &Entity<ChatView>, window: &mut VisualTestContext, since_ms: i64, marks: Value) {
    let row = notchling_engine::tools::codex::list::finished("s1", "n", "/w", None, since_ms);
    let mut row = serde_json::to_value(row).unwrap();
    for (key, value) in marks.as_object().unwrap() {
        row[key.as_str()] = value.clone();
    }
    daemon_says(
        chat,
        window,
        topics::SESSIONS_OTHERS,
        json!({"rows": [row]}),
    );
    show(chat, window, "codex:s1", Tool::Codex);
}

#[gpui::test]
fn what_chat_heard_goes_when_the_row_says_the_session_went_on(cx: &mut TestAppContext) {
    let (chat, mut window) = open(cx);
    let why = "Usage limit reached.";
    show(&chat, &mut window, "codex:s1", Tool::Codex);
    codex(&chat, &mut window, "started", None);
    codex(&chat, &mut window, "failed", Some(why));
    let since_epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = since_epoch.map_or(0, |d| d.as_millis() as i64);
    for (later, marks, note) in [
        (-60_000, json!({}), said(why)),
        (60_000, json!({}), said(why)),
        (61_000, json!({"turnFailed": why}), said(why)),
        (120_000, json!({"wentOn": true}), None),
        (121_000, json!({}), None),
        (180_000, json!({"turnFailed": why}), said(why)),
    ] {
        listed(&chat, &mut window, now + later, marks);
        let now = note_over(&chat, &mut window, "codex:s1", asked());
        assert_eq!(now, note, "{later}");
    }
}

#[gpui::test]
fn a_reason_with_nothing_to_compare_is_said_beside_another_warning(cx: &mut TestAppContext) {
    let (chat, mut window) = open(cx);
    show(&chat, &mut window, "codex:s1", Tool::Codex);
    for why in ["***", "\u{2026}"] {
        codex(&chat, &mut window, "failed", Some(why));
        let other = asked_and_told("Reconnecting...");
        assert_eq!(note_over(&chat, &mut window, "codex:s1", other), said(why));
        let same = asked_and_told(why);
        assert_eq!(note_over(&chat, &mut window, "codex:s1", same), None);
    }
}
