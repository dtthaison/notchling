#![allow(dead_code)]

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("nl-memory-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("make the folder");
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn words(seed: usize, bytes: usize) -> String {
    const WORDS: [&str; 12] = [
        "parser", "window", "ledger", "socket", "reads", "the", "budget", "of", "every", "row",
        "before", "writes",
    ];
    let mut out = String::with_capacity(bytes + 16);
    let mut n = seed.wrapping_mul(2_654_435_761) | 1;
    while out.len() < bytes {
        n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7fff_ffff;
        out.push_str(WORDS[(n >> 8) % WORDS.len()]);
        out.push(if (n >> 4).is_multiple_of(11) {
            '\n'
        } else {
            ' '
        });
    }
    out
}

fn envelope(session: &str, n: usize, kind: &str, message: Value) -> Value {
    json!({
        "parentUuid": format!("{session}-{:08}-4c1e-9d0a-parent", n.saturating_sub(1)),
        "isSidechain": false,
        "userType": "external",
        "cwd": "/Users/me/work/bench/crates/parser",
        "sessionId": session,
        "version": "2.9.1",
        "gitBranch": "agent/bench",
        "type": kind,
        "uuid": format!("{session}-{n:08}-4c1e-9d0a-line"),
        "timestamp": format!("2026-12-20T{:02}:{:02}:{:02}.000Z", n / 3600 % 24, n / 60 % 60, n % 60),
        "message": message,
    })
}

fn call(session: &str, n: usize, name: &str, input: Value) -> Value {
    envelope(
        session,
        n,
        "assistant",
        json!({
            "id": format!("msg_{session}_{n}"),
            "role": "assistant",
            "model": "claude-opus-5-5",
            "content": [{"type": "tool_use", "id": format!("toolu_{session}_{n}"), "name": name, "input": input}],
            "usage": {"input_tokens": 12, "cache_read_input_tokens": 90_000, "output_tokens": 240},
        }),
    )
}

fn result(session: &str, n: usize, text: &str, detail: Value) -> Value {
    let mut line = envelope(
        session,
        n + 1,
        "user",
        json!({"role": "user", "content": [{
            "type": "tool_result", "tool_use_id": format!("toolu_{session}_{n}"), "content": text,
        }]}),
    );
    line["toolUseResult"] = detail;
    line
}

fn step(session: &str, n: usize) -> [Value; 2] {
    let file = format!("/Users/me/work/bench/crates/parser/src/part{}.rs", n % 40);
    match n / 2 % 4 {
        0 => {
            let out = words(n, 600 + n * 37 % 9_000);
            [
                call(
                    session,
                    n,
                    "Bash",
                    json!({"command": format!("cargo test -p parser part_{n}"), "description": "Run the parser tests"}),
                ),
                result(
                    session,
                    n,
                    &out,
                    json!({"stdout": out, "stderr": "", "interrupted": false}),
                ),
            ]
        }
        1 => {
            let out = words(n, 2_000 + n * 53 % 14_000);
            [
                call(session, n, "Read", json!({"file_path": file})),
                result(
                    session,
                    n,
                    &out,
                    json!({"type": "text", "file": {"filePath": file, "content": out}}),
                ),
            ]
        }
        2 => {
            let old = words(n, 900);
            let new = words(n + 1, 1_400);
            let lines: Vec<String> = old
                .lines()
                .map(|l| format!("-{l}"))
                .chain(new.lines().map(|l| format!("+{l}")))
                .collect();
            [
                call(
                    session,
                    n,
                    "Edit",
                    json!({"file_path": file, "old_string": old, "new_string": new}),
                ),
                result(
                    session,
                    n,
                    "The file has been updated.",
                    json!({
                        "filePath": file, "oldString": old, "newString": new,
                        "structuredPatch": [{"oldStart": 10, "newStart": 10, "lines": lines}],
                    }),
                ),
            ]
        }
        _ => {
            let out = words(n, 300 + n * 29 % 3_000);
            [
                call(
                    session,
                    n,
                    "Grep",
                    json!({"pattern": "fn part", "path": "crates/parser"}),
                ),
                result(session, n, &out, json!({"mode": "content", "content": out})),
            ]
        }
    }
}

fn turn(session: &str, n: usize) -> Vec<Value> {
    let mut out = vec![envelope(
        session,
        n,
        "user",
        json!({"role": "user", "content": format!("Turn {n}: {}", words(n, 220))}),
    )];
    for k in 0..12 {
        let at = n + 1 + k * 3;
        if k % 3 == 0 {
            out.push(envelope(
                session,
                at,
                "assistant",
                json!({
                    "id": format!("msg_{session}_t{at}"), "role": "assistant", "model": "claude-opus-5-5",
                    "content": [{"type": "text", "text": words(at, 500)}],
                    "usage": {"input_tokens": 9, "output_tokens": 160},
                }),
            ));
        }
        out.extend(step(session, at + 1));
    }
    out
}

pub fn write_session(dir: &Path, name: &str, bytes: u64) -> String {
    let path = dir.join(format!("{name}.jsonl"));
    let mut file = std::io::BufWriter::new(std::fs::File::create(&path).expect("create"));
    let (mut wrote, mut n) = (0u64, 0);
    while wrote < bytes {
        for line in turn(name, n) {
            let text = line.to_string();
            wrote += text.len() as u64 + 1;
            writeln!(file, "{text}").expect("write");
        }
        n += 40;
    }
    file.flush().expect("flush");
    path.to_string_lossy().into_owned()
}

pub fn append(path: &str, n: usize) {
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open");
    let line = envelope(
        "later",
        n,
        "assistant",
        json!({
            "id": format!("msg_later_{n}"), "role": "assistant", "model": "claude-opus-5-5",
            "content": [{"type": "text", "text": "One more line."}],
        }),
    );
    writeln!(file, "{line}").expect("write");
}

pub fn size_of_session(n: usize) -> u64 {
    match n {
        0 => 60_000_000,
        1 => 40_000_000,
        2 => 20_000_000,
        n if n % 3 == 0 => 6_000_000,
        _ => 1_500_000,
    }
}
