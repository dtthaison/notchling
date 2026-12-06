mod common;

use common::*;
use notchling_engine::transcript::codex;
use notchling_engine::transcript::model::*;

const FLAGGED: &str = "This content was flagged for possible cybersecurity risk. If this seems wrong, try rephrasing your request.";

fn lines(complete: &str) -> Vec<String> {
    vec![
        r#"{"timestamp":"2026-11-05T08:44:11.961Z","ordinal":0,"type":"session_meta","payload":{"id":"01a1aae1-432d","cwd":"/tmp/proj","originator":"codex_exec"}}"#.into(),
        r#"{"timestamp":"2026-11-05T08:44:12.000Z","ordinal":1,"type":"event_msg","payload":{"type":"task_started","turn_id":"t1"}}"#.into(),
        r#"{"timestamp":"2026-11-05T08:44:12.004Z","ordinal":2,"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"hi"}]}}"#.into(),
        format!(
            r#"{{"timestamp":"2026-11-05T08:44:18.200Z","ordinal":3,"type":"event_msg","payload":{{"type":"task_complete","turn_id":"t1","last_agent_message":null{complete}}}}}"#
        ),
    ]
}

fn read(complete: &str) -> Conversation {
    let scratch = Scratch::new("codex-245");
    let path = s(&scratch.write(
        "rollout-2026-11-05T15-44-11-01a1aae1-432d.jsonl",
        &(lines(complete).join("\n") + "\n"),
    ));
    codex::read(&path)
}

#[test]
fn a_turn_that_ends_with_an_error_shows_codexs_message_before_its_end() {
    let c = read(&format!(
        r#","error":{{"message":"{FLAGGED}","codex_error_info":"cyber_policy"}}"#
    ));
    let kinds: Vec<&ItemKind> = c.items.iter().map(|i| &i.kind).collect();
    let [ItemKind::User { .. }, ItemKind::Notice { text, symbol }, ItemKind::TurnEnd { .. }] =
        kinds.as_slice()
    else {
        panic!("unexpected items: {kinds:?}");
    };
    assert_eq!(text, FLAGGED);
    assert_eq!(symbol, "exclamationmark.triangle");
}

#[test]
fn a_turn_that_ends_without_an_error_has_no_notice() {
    for tail in ["", r#","error":null"#, r#","error":{"message":""}"#] {
        let c = read(tail);
        assert!(
            !c.items
                .iter()
                .any(|i| matches!(i.kind, ItemKind::Notice { .. })),
            "{tail}"
        );
    }
}
