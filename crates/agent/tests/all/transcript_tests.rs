#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::secrets::Masker;
use notchling_agent::transcript::{self, Block, Line, Meta, Record, Writer};
use serde_json::{json, Value};
use std::path::PathBuf;

fn fixture() -> String {
    std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/session.jsonl"),
    )
    .unwrap()
}

fn meta() -> Meta {
    Meta {
        id: "id-1".into(),
        cwd: "/x".into(),
        endpoint: "e".into(),
        host: String::new(),
        api: "openai".into(),
        model: "m".into(),
        mode: "ask".into(),
        network: false,
        sandbox: "none".into(),
        tool_calls: "auto".into(),
        profile: "full".into(),
        parent: Some("p".into()),
        agent: "2.3.0".into(),
        instructions: Vec::new(),
    }
}

#[test]
fn the_fixture_matches_the_schema_except_the_line_of_a_future_kind() {
    let schema = schema::load();
    let mut checked = 0;
    for line in fixture().lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        let r = schema::check(&schema, &schema, &v, "line");
        if v["t"] == "future_kind" {
            assert!(r.is_err());
        } else {
            r.unwrap_or_else(|e| panic!("{e}: {line}"));
            checked += 1;
        }
    }
    assert_eq!(checked, 15);
}

#[test]
fn the_schema_refuses_a_line_with_a_missing_field_or_a_wrong_value() {
    let schema = schema::load();
    let bad = [
        json!({"v": 1, "ts": 1, "t": "user", "id": "u", "text": "x"}),
        json!({"v": 2, "ts": 1, "t": "title", "text": "x"}),
        json!({"v": 1, "ts": 1, "t": "turn_end", "turn": 1, "reason": "whatever"}),
        json!({"v": 1, "ts": -1, "t": "title", "text": "x"}),
        json!({"v": 1, "ts": 1, "t": "assistant", "id": "a", "turn": 1, "blocks": [{"type": "video"}]}),
    ];
    for v in bad {
        assert!(schema::check(&schema, &schema, &v, "line").is_err(), "{v}");
    }
}

#[test]
fn every_note_kind_the_agent_writes_is_in_the_schema() {
    let schema = schema::load();
    for kind in [
        notchling_agent::run::BUSY_NOTE,
        notchling_agent::run::NETWORK_NOTE,
        notchling_agent::run::NO_END_NOTE,
        notchling_agent::run::LENGTH_NOTE,
        notchling_agent::auto_review::SPENT_NOTE,
        "tools_off",
        "ollama_context",
        "auto",
    ] {
        let line = json!({"v": 1, "ts": 1, "t": "note", "kind": kind, "text": "x"});
        let checked = schema::check(&schema, &schema, &line, "line");
        assert_eq!(checked, Ok(()), "{kind}");
    }
}

#[test]
fn every_line_of_the_fixture_reads_and_writes_back_the_same() {
    let records = transcript::parse_lines(&fixture());
    assert_eq!(records.len(), 15);
    for (record, line) in records
        .iter()
        .zip(fixture().lines().filter(|l| !l.contains("future_kind")))
    {
        let again = serde_json::to_value(record).unwrap();
        let original: Value = serde_json::from_str(line).unwrap();
        assert_eq!(again, original);
    }
    assert!(
        matches!(records[0].line, Line::Meta(ref m) if m.tool_calls == "auto" && m.sandbox == "seatbelt")
    );
}

#[test]
fn a_reader_skips_unknown_kinds_and_broken_lines() {
    let text = format!("{}\nnot json\n\n{{\"v\":1,\"t\":\"title\"}}\n", fixture());
    assert_eq!(transcript::parse_lines(&text).len(), 15);
}

#[test]
fn the_writer_makes_private_dated_files_and_reads_back_what_it_wrote() {
    let home = temp("transcript");
    let mut w = Writer::create(&home, meta(), 1_796_380_800_000, Masker::none()).unwrap();
    let path = w.path().to_path_buf();
    assert_eq!(path, home.join("sessions/2026/12/04/id-1.jsonl"));
    w.append(
        1_796_380_800_100,
        Line::Assistant {
            id: "a1".into(),
            turn: 1,
            blocks: vec![
                Block::Text {
                    text: "hi \"there\"\nline".into(),
                },
                Block::ToolUse {
                    id: "c".into(),
                    name: "Echo".into(),
                    input: json!({"n": 1.5, "t": "é"}),
                },
            ],
            interrupted: None,
        },
    )
    .unwrap();
    w.append(1_796_380_800_200, Line::Title { text: "T".into() })
        .unwrap();
    let records: Vec<Record> = transcript::read(&path).unwrap();
    assert_eq!(records.len(), 3);
    assert!(records.iter().all(|r| r.v == 1));
    assert_eq!(records[1].ts, 1_796_380_800_100);
    assert!(matches!(&records[1].line, Line::Assistant { blocks, .. } if blocks.len() == 2));
    let schema = schema::load();
    for line in std::fs::read_to_string(&path).unwrap().lines() {
        assert!(!line.contains('\n'));
        schema::check(
            &schema,
            &schema,
            &serde_json::from_str(line).unwrap(),
            "line",
        )
        .unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }
    assert!(Writer::create(&home, meta(), 1_796_380_800_000, Masker::none()).is_err());
}

#[test]
fn the_writer_masks_a_secret_in_every_line() {
    let home = temp("transcript-mask");
    let mut w = Writer::create(&home, meta(), 1_796_380_800_000, Masker::of(&[KEY])).unwrap();
    let path = w.path().to_path_buf();
    w.append(
        1,
        Line::Title {
            text: format!("key {KEY}"),
        },
    )
    .unwrap();
    let raw = std::fs::read_to_string(path).unwrap();
    assert!(!raw.contains(KEY) && raw.contains("***"));
}

#[test]
fn dates_come_from_the_timestamp() {
    assert_eq!(transcript::date_of(0), "1970-01-01");
    assert_eq!(transcript::date_of(1_796_380_800_000), "2026-12-04");
    assert_eq!(transcript::date_of(1_709_164_800_000), "2024-02-29");
}

#[test]
fn appending_to_a_file_without_a_final_newline_starts_a_new_line() {
    let home = temp("append-nl");
    let mut w = Writer::create(&home, meta(), 1_700_000_000_000, Masker::none()).unwrap();
    let path = w.path().to_path_buf();
    w.append(
        2,
        Line::TurnStart {
            turn: 1,
            model: "m".into(),
        },
    )
    .unwrap();
    drop(w);
    let mut text = std::fs::read_to_string(&path).unwrap();
    assert!(text.ends_with('\n'));
    text.pop();
    std::fs::write(&path, text).unwrap();
    let mut w = Writer::append_to(&path, Masker::none()).unwrap();
    w.append(
        3,
        Line::TurnStart {
            turn: 2,
            model: "m".into(),
        },
    )
    .unwrap();
    drop(w);
    let records = transcript::read(&path).unwrap();
    assert_eq!(records.len(), 3);
}

#[test]
fn a_line_that_is_not_text_is_skipped_and_the_rest_still_reads() {
    let home = temp("bad-utf8");
    let w = Writer::create(&home, meta(), 1_700_000_000_000, Masker::none()).unwrap();
    let path = w.path().to_path_buf();
    drop(w);
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        f.write_all(b"\xff\xfe not json\n").unwrap();
    }
    let mut w = Writer::append_to(&path, Masker::none()).unwrap();
    w.append(
        3,
        Line::TurnStart {
            turn: 1,
            model: "m".into(),
        },
    )
    .unwrap();
    drop(w);
    let records = transcript::read(&path).unwrap();
    assert_eq!(records.len(), 2);
    let listed = notchling_agent::store::list(&home, None);
    assert_eq!(listed.len(), 1);
}
