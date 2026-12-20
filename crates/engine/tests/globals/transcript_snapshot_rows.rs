use crate::common;

use common::*;
use notchling_engine::transcript::snapshot;
use notchling_engine::transcript::tail::PARSED_BYTES;
use std::sync::atomic::Ordering;

const ROWS: usize = 420;

fn transcript(n: usize) -> String {
    let mut text = String::new();
    for turn in 0..6 {
        text.push_str(&format!(
            r#"{{"type":"user","message":{{"role":"user","content":"row {n} prompt {turn} {}"}}}}"#,
            "p".repeat(300)
        ));
        text.push('\n');
        text.push_str(&format!(
            r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"row {n} answer {turn} {}"}}]}}}}"#,
            "a".repeat(600)
        ));
        text.push('\n');
    }
    text
}

fn parsed() -> u64 {
    PARSED_BYTES.load(Ordering::Relaxed)
}

#[test]
fn a_tick_over_more_rows_than_cursors_parses_only_what_changed() {
    let _serial = crate::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let scratch = Scratch::new("snapshot-rows");
    let paths: Vec<String> = (0..ROWS)
        .map(|n| s(&scratch.write(&format!("p/row-{n}.jsonl"), &transcript(n))))
        .collect();
    let first: Vec<_> = paths.iter().map(|p| snapshot::read(p)).collect();
    assert!(first.iter().all(|shot| shot.lines.len() == 12));

    let before = parsed();
    let second: Vec<_> = paths.iter().map(|p| snapshot::read(p)).collect();
    assert_eq!(
        parsed() - before,
        0,
        "nothing changed, so a tick over {ROWS} rows parses nothing"
    );
    assert_eq!(first, second);

    let line = format!(
        r#"{{"type":"user","message":{{"role":"user","content":"row 7 late prompt"}}}}{}"#,
        "\n"
    );
    scratch.append("p/row-7.jsonl", &line);
    let before = parsed();
    let third: Vec<_> = paths.iter().map(|p| snapshot::read(p)).collect();
    let added = parsed() - before;
    let one_file = (transcript(7).len() + line.len()) as u64;
    assert!(
        added <= one_file,
        "only the changed row is read again, at most once whole: {added} bytes"
    );
    assert_eq!(third[7].last_prompt.as_deref(), Some("row 7 late prompt"));

    scratch.append("p/row-7.jsonl", &line);
    let before = parsed();
    let _: Vec<_> = paths.iter().map(|p| snapshot::read(p)).collect();
    let added = parsed() - before;
    assert!(
        added <= line.len() as u64,
        "a row that keeps changing keeps its cursor and reads only the new line: {added} bytes"
    );
}
