use crate::common;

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

fn error_event(message: &str) -> String {
    r#"{"timestamp":"2026-11-05T08:44:18.100Z","ordinal":3,"type":"event_msg","payload":{"type":"error","message":"__M__"}}"#
        .replace("__M__", message)
}

fn notices(c: &Conversation) -> Vec<String> {
    c.items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Notice { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_turn_that_ends_without_an_error_has_no_notice() {
    for tail in ["", r#","error":null"#] {
        assert!(notices(&read(tail)).is_empty(), "{tail}");
    }
}

#[test]
fn a_string_error_is_shown_trimmed() {
    assert_eq!(notices(&read(r#","error":"  boom  ""#)), ["boom"]);
}

#[test]
fn an_error_without_a_usable_message_says_codex_hit_an_error() {
    for tail in [
        r#","error":{"codex_error_info":"x"}"#,
        r#","error":{"message":""}"#,
        r#","error":{"message":"  \n "}"#,
        r##","error":"""##,
        r##","error":"   ""##,
    ] {
        assert_eq!(notices(&read(tail)), ["Codex hit an error."], "{tail}");
    }
}

#[test]
fn an_error_event_and_the_same_task_complete_error_show_one_notice() {
    let scratch = Scratch::new("codex-245-dup");
    let mut all = lines(&format!(r#","error":{{"message":" {FLAGGED} "}}"#));
    all.insert(3, error_event(FLAGGED));
    let path = s(&scratch.write(
        "rollout-2026-11-05T15-44-11-01a1aae1-432d.jsonl",
        &(all.join("\n") + "\n"),
    ));
    assert_eq!(notices(&codex::read(&path)), [FLAGGED]);
}

#[test]
fn the_next_turn_shows_its_own_error_even_when_it_matches_an_unfinished_one() {
    let scratch = Scratch::new("codex-245-next");
    let mut all = lines(&format!(r#","error":{{"message":"{FLAGGED}"}}"#));
    all.pop();
    all.push(error_event(FLAGGED));
    let again = lines(&format!(r#","error":{{"message":"{FLAGGED}"}}"#))[1..].to_vec();
    all.extend(again);
    let path = s(&scratch.write(
        "rollout-2026-11-05T15-44-11-01a1aae1-432d.jsonl",
        &(all.join("\n") + "\n"),
    ));
    assert_eq!(notices(&codex::read(&path)), [FLAGGED, FLAGGED]);
}

#[test]
fn an_error_event_with_a_blank_message_says_codex_hit_an_error() {
    let scratch = Scratch::new("codex-245-blank");
    let mut all = lines("");
    all.insert(3, error_event("  "));
    let path = s(&scratch.write(
        "rollout-2026-11-05T15-44-11-01a1aae1-432d.jsonl",
        &(all.join("\n") + "\n"),
    ));
    assert_eq!(notices(&codex::read(&path)), ["Codex hit an error."]);
}
