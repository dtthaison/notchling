use crate::common;

use common::*;
use notchling_engine::transcript::snapshot::{Snapshot, SnapshotParser};
use notchling_engine::transcript::tail::Cursors;
use std::fs::File;
use std::io::{BufWriter, Write};

const BIG_FILE: u64 = 16_000_000;
const BUDGET: u64 = 20_000;
const LINE_CAP: usize = 2_000;
const LOOK_BACK: u64 = 2_000_000;
const TOOL_RESULT: usize = 3_000;

fn small_cursors() -> Cursors<SnapshotParser, Snapshot> {
    Cursors::new(BUDGET, 4, SnapshotParser::snapshot).skipping_lines_over(LINE_CAP, LOOK_BACK)
}

fn prompt(n: usize) -> String {
    format!(
        r#"{{"type":"user","message":{{"role":"user","content":"prompt {n} {}"}}}}"#,
        "p".repeat(150)
    ) + "\n"
}

fn answer(n: usize) -> String {
    format!(
        r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"answer {n} {}"}}]}}}}"#,
        "a".repeat(250)
    ) + "\n"
}

fn tool_result(n: usize) -> String {
    format!(
        r#"{{"type":"user","message":{{"role":"user","content":[{{"tool_use_id":"t{n}","type":"tool_result","content":"{}"}}]}}}}"#,
        "r".repeat(TOOL_RESULT)
    ) + "\n"
}

fn write_big(path: &std::path::Path) -> usize {
    let mut out = BufWriter::new(File::create(path).expect("create"));
    let mut written = 0u64;
    let mut n = 0;
    while written < BIG_FILE {
        let mut chunk = prompt(n) + &answer(n);
        if n % 20 == 0 {
            chunk.push_str(&tool_result(n));
        }
        out.write_all(chunk.as_bytes()).expect("write");
        written += chunk.len() as u64;
        n += 1;
    }
    out.flush().expect("flush");
    n
}

#[test]
fn each_tick_on_a_large_transcript_reads_only_the_appended_bytes() {
    let scratch = Scratch::new("tick-cost");
    let file = scratch.path("big.jsonl");
    let mut n = write_big(&file);
    let path = s(&file);
    let cursors = small_cursors();

    let first = cursors.read(&path).expect("read");
    let opened = cursors.read_bytes();
    assert!(
        opened < BIG_FILE / 8,
        "opening a {BIG_FILE} byte transcript reads its tail, not the file: {opened} bytes"
    );
    assert!(first
        .last_prompt
        .is_some_and(|p| p.starts_with(&format!("prompt {} ", n - 1))));

    let tick = || {
        let before = cursors.read_bytes();
        let shot = cursors.read(&path).expect("read");
        (cursors.read_bytes() - before, shot)
    };

    for _ in 0..3 {
        let (read, _) = tick();
        assert_eq!(read, 0, "an unchanged transcript costs no read");
    }

    for _ in 0..5 {
        let appended = prompt(n) + &answer(n);
        n += 1;
        scratch.append("big.jsonl", &appended);
        let (read, shot) = tick();
        assert!(
            read <= appended.len() as u64,
            "a tick reads only the {} appended bytes, read {read}",
            appended.len()
        );
        assert_eq!(shot, small_cursors().read(&path).expect("fresh"));
    }

    let mut burst = String::new();
    while burst.len() < 3 * BUDGET as usize {
        burst.push_str(&prompt(n));
        burst.push_str(&answer(n));
        n += 1;
    }
    scratch.append("big.jsonl", &burst);
    let (read, shot) = tick();
    assert!(
        read <= 3 * burst.len() as u64,
        "more than a window appended costs about the window, read {read} for {}",
        burst.len()
    );
    assert!(shot
        .last_prompt
        .is_some_and(|p| p.starts_with(&format!("prompt {} ", n - 1))));

    let pictures = tool_result(n).repeat(10);
    scratch.append("big.jsonl", &pictures);
    let (read, _) = tick();
    assert!(
        read <= 2 * pictures.len() as u64,
        "long appended lines are looked at, not the file behind them: read {read} for {}",
        pictures.len()
    );
    let (read, _) = tick();
    assert_eq!(read, 0);
}
