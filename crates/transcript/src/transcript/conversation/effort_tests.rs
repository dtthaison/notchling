use serde_json::{json, Value};

use super::Parser;
use crate::transcript::model::Conversation;

const CONFIRMED: &str = "<local-command-stdout>Set effort level to high (saved as your default for new sessions): Comprehensive implementation with extensive testing</local-command-stdout>";

fn answer(id: &str, effort: &str) -> Value {
    json!({
        "type": "assistant",
        "effort": effort,
        "message": {
            "id": id,
            "role": "assistant",
            "model": "claude-opus-5-5",
            "content": [{"type": "text", "text": "Done."}],
        },
    })
}

fn said(content: &str) -> Value {
    json!({"type": "user", "message": {"role": "user", "content": content}})
}

fn local(content: &str) -> Value {
    json!({"type": "system", "subtype": "local_command", "content": content})
}

fn command() -> Value {
    said("<command-name>/effort</command-name><command-message>effort</command-message><command-args>high</command-args>")
}

fn parse(lines: &[Value]) -> Conversation {
    let mut parser = Parser::new();
    for line in lines {
        parser.consume(line.to_string().as_bytes());
    }
    parser.conversation()
}

fn effort(lines: &[Value]) -> Option<String> {
    parse(lines).facts.effort
}

#[test]
fn a_confirmed_effort_change_counts_before_the_next_answer() {
    let typed = [answer("m1", "medium"), command(), said(CONFIRMED)];
    assert_eq!(effort(&typed).as_deref(), Some("high"));
    let noted = [answer("m1", "medium"), local(CONFIRMED)];
    assert_eq!(effort(&noted).as_deref(), Some("high"));
}

#[test]
fn an_answer_after_the_change_wins_again() {
    let lines = [answer("m1", "medium"), said(CONFIRMED), answer("m2", "low")];
    assert_eq!(effort(&lines).as_deref(), Some("low"));
}

#[test]
fn every_known_level_and_ending_is_read() {
    for (words, level) in [
        ("Set effort level to low (this session only)", "low"),
        ("Set effort level to medium", "medium"),
        (
            "Set effort level to xhigh (this session only): more",
            "xhigh",
        ),
        ("Set effort level to max: the most thorough", "max"),
        ("Set effort level to \u{1b}[1mhigh\u{1b}[22m.", "high"),
    ] {
        let line = said(&format!(
            "<local-command-stdout>{words}</local-command-stdout>"
        ));
        assert_eq!(effort(&[line]).as_deref(), Some(level), "{words}");
    }
}

#[test]
fn the_same_words_elsewhere_change_nothing() {
    let quoted = format!("Why does it print {CONFIRMED}");
    let lines = [
        answer("m1", "medium"),
        said("Set effort level to high"),
        said(&quoted),
        said("<local-command-stdout>Set effort level to turbo</local-command-stdout>"),
        said("<local-command-stdout>grep: Set effort level to high</local-command-stdout>"),
        json!({"type": "user", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": CONFIRMED},
        ]}}),
        json!({"type": "user", "message": {"role": "user", "content": [
            {"type": "text", "text": CONFIRMED},
        ]}}),
    ];
    assert_eq!(effort(&lines).as_deref(), Some("medium"));
}

#[test]
fn a_model_confirmation_names_the_model_in_every_form() {
    for (line, model) in [
        (
            "Set model to `Opus 5.6` and saved as your default for new sessions",
            "claude-opus-5-6",
        ),
        (
            "Set model to `claude-opus-5-6` and saved as your default",
            "claude-opus-5-6",
        ),
        ("Set model to `Opus 5.6 (1M context)`", "claude-opus-5-6"),
        ("Kept model as `Sonnet 5.6`", "claude-sonnet-5-6"),
    ] {
        let output = format!("<local-command-stdout>{line}</local-command-stdout>");
        for confirmation in [said(&output), local(&output)] {
            let read = parse(&[answer("a", "medium"), confirmation]);
            assert_eq!(read.facts.model.as_deref(), Some(model), "{line}");
        }
    }
}

#[test]
fn a_model_line_quoted_in_a_message_changes_nothing() {
    let read = parse(&[
        answer("a", "medium"),
        said("It said: Set model to `Sonnet 5.6` and stopped."),
        said("Look: <local-command-stdout>Set model to `Sonnet 5.6`</local-command-stdout>"),
    ]);
    assert_eq!(read.facts.model.as_deref(), Some("claude-opus-5-5"));
}
