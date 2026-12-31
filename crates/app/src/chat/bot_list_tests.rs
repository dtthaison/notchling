use std::path::Path;

use notchling_engine::transcript::model::ItemKind;
use notchling_locale as t;

use super::bot_list::{bot_of, is_row};
use super::data::{DataRoot, Tool};
use super::sidebar::sections;

const NOW_MS: i64 = 1_765_364_400_000;

fn root() -> DataRoot {
    DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat-bots"))
}

#[test]
fn a_bot_s_conversations_are_sessions_in_a_bots_section_of_the_sidebar() {
    let sessions = root().sessions(NOW_MS);
    let bots: Vec<_> = sessions.iter().filter(|s| is_row(&s.agent.id)).collect();
    assert_eq!(bots.len(), 2);
    assert!(bots.iter().all(|s| s.tool == Tool::Notchling));
    assert!(bots
        .iter()
        .all(|s| Tool::of(&s.agent.id) == Some(Tool::Notchling)));
    assert_eq!(
        bot_of(&bots[0].agent.id),
        Some(("personal".to_owned(), "assistant".to_owned()))
    );
    let shown = sections(&sessions, NOW_MS);
    let last = shown.last().expect("a section");
    assert_eq!(last.title, t::chat::bots());
    assert_eq!(last.rows.len(), 2);
    assert_eq!(last.rows[0].name, "assistant");
    assert_eq!(last.rows[0].status_line, t::chat::bot_current());
    assert_eq!(last.rows[1].status_line, "What waits for me today?");
    assert!(shown[..shown.len() - 1]
        .iter()
        .all(|s| s.rows.iter().all(|r| !is_row(&r.id))));
}

#[test]
fn a_bot_conversation_reads_as_a_transcript_with_its_rebuilt_and_moved_lines() {
    let data = root();
    let sessions = data.sessions(NOW_MS);
    let newest = sessions
        .iter()
        .find(|s| is_row(&s.agent.id) && s.agent.at_prompt)
        .expect("the current conversation");
    let c = data.conversation_shared(newest);
    let texts: Vec<String> = c
        .items
        .iter()
        .map(|i| match &i.kind {
            ItemKind::User { text, .. } => format!("user: {text}"),
            ItemKind::Assistant { text } => format!("bot: {text}"),
            ItemKind::Notice { text, .. } => format!("note: {text}"),
            _ => String::new(),
        })
        .collect();
    assert_eq!(texts.len(), 4);
    assert_eq!(
        texts[0],
        "user: Draft a reply to the landlord about the heater."
    );
    assert_eq!(texts[1], format!("note: {}", t::bots::assistant_rebuilt()));
    assert!(texts[2].starts_with("note: "));
    assert!(texts[2].contains(&crate::bots::assistant_page::brain_label("claude:work")));
    assert!(!texts[2].contains("claude:work"));
    assert!(texts[3].starts_with("bot: Here is a short draft"));
}

#[test]
fn after_a_day_of_quiet_the_newest_conversation_still_takes_a_message() {
    let later = NOW_MS + 2 * notchling_engine::bots::personal::turn_log::IDLE_MS;
    let sessions = root().sessions(later);
    let bots: Vec<_> = sessions.iter().filter(|s| is_row(&s.agent.id)).collect();
    assert_eq!(bots.len(), 2);
    let open: Vec<_> = bots.iter().filter(|s| s.agent.at_prompt).collect();
    assert_eq!(open.len(), 1);
    let newest = bots
        .iter()
        .max_by_key(|s| s.agent.since_ms)
        .expect("newest");
    assert_eq!(open[0].agent.id, newest.agent.id);
}

#[test]
fn each_conversation_row_shows_its_own_transcript() {
    let data = root();
    let sessions = data.sessions(NOW_MS);
    let bots: Vec<_> = sessions.iter().filter(|s| is_row(&s.agent.id)).collect();
    assert_eq!(bots[0].transcript, bots[1].transcript);
    let first = data.conversation_shared(bots[0]);
    let second = data.conversation_shared(bots[1]);
    let user = |c: &notchling_engine::transcript::model::Conversation| {
        c.items
            .iter()
            .find_map(|i| match &i.kind {
                ItemKind::User { text, .. } => Some(text.clone()),
                _ => None,
            })
            .unwrap_or_default()
    };
    assert_ne!(user(&first), user(&second));
}

#[test]
fn a_parked_message_says_which_account_needs_to_sign_in() {
    let turn = serde_json::from_value(serde_json::json!({
        "id": "t1", "text": "x", "sent": "x", "phase": "before-accept", "state": "parked",
        "active": false, "started": 1, "configHash": "h", "soulVersion": 1,
        "reason": "limit", "signedOut": ["home"]
    }))
    .expect("turn");
    assert_eq!(
        super::bot_list::notes(&turn, 0),
        vec![t::delegate::seat_signed_out("home")]
    );
}

#[test]
fn a_brain_reads_as_its_tool_and_account() {
    use crate::bots::assistant_page::brain_label;
    assert_eq!(
        brain_label("claude:work"),
        t::bots::assistant_brain(t::chat::tool_claude_code(), "work")
    );
    assert_eq!(brain_label("agy:active"), t::chat::tool_antigravity());
}
