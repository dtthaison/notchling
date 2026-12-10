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
        .all(|s| Tool::of(&s.agent.id) == Tool::Notchling));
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
    assert!(texts[2].starts_with("note: ") && texts[2].contains("claude:work"));
    assert!(texts[3].starts_with("bot: Here is a short draft"));
}
