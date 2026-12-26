#![allow(dead_code)]

use notchling_transcript::search::chunk::{hash, ChunkKind, ChunkText};
use notchling_transcript::search::corpus::Doc;
use notchling_transcript::search::embed::ModelId;
use notchling_transcript::search::store::{VecFormat, VectorDb};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

pub const AT: &str = "2026-12-20T12:00:00.000Z";
pub const FOLDER: &str = "/Users/me/work/bench";

const DIMS: usize = 384;

pub fn prose(seed: usize, bytes: usize) -> String {
    let mut out = String::with_capacity(bytes + 32);
    let mut n = seed;
    while out.len() < bytes {
        out.push_str(&format!("line {n} of what the tool said\n"));
        n += 1;
    }
    out
}

pub fn add_lines(path: &Path, lines: &[Value]) {
    let file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .expect("open");
    let mut file = std::io::BufWriter::new(file);
    for line in lines {
        writeln!(file, "{line}").expect("write");
    }
    file.flush().expect("flush");
}

fn size(path: &Path) -> u64 {
    std::fs::metadata(path).expect("size").len()
}

pub fn tool_turn(n: usize, output: usize) -> [Value; 4] {
    let item =
        |payload: Value| json!({"timestamp": AT, "type": "response_item", "payload": payload});
    [
        item(json!({
            "type": "message", "role": "assistant",
            "content": [{"type": "output_text", "text": prose(n, 400)}],
        })),
        item(json!({
            "type": "function_call", "name": "exec_command", "call_id": format!("call-{n}"),
            "arguments": json!({"cmd": format!("cargo test part_{n}")}).to_string(),
        })),
        item(json!({
            "type": "function_call_output", "call_id": format!("call-{n}"),
            "output": prose(n, output),
        })),
        json!({"timestamp": AT, "type": "event_msg", "payload": {
            "type": "token_count", "info": {"total_token_usage": {
                "input_tokens": 1_000 * n, "output_tokens": 10 * n, "cached_input_tokens": 900 * n,
            }},
        }}),
    ]
}

pub fn write_rollout(path: &Path, bytes: u64) -> String {
    let head = [
        json!({"timestamp": AT, "type": "session_meta",
            "payload": {"id": "019f0000-0000-7000-8000-000000000001", "cwd": FOLDER}}),
        json!({"timestamp": AT, "type": "response_item", "payload": {
            "type": "message", "role": "user",
            "content": [{"type": "input_text", "text": "Make the parser faster"}],
        }}),
        json!({"timestamp": AT, "type": "turn_context", "payload": {"model": "gpt-5.5"}}),
    ];
    add_lines(path, &head);
    let mut n = 0;
    while size(path) < bytes {
        for k in 0..12 {
            let long = 500_000 + (n / 12 % 10) * 500_000;
            let output = if k == 11 { long } else { 2_000 + k * 1_500 };
            add_lines(path, &tool_turn(n + k, output));
        }
        n += 12;
    }
    path.to_string_lossy().into_owned()
}

pub fn write_talk(path: &Path, bytes: u64) -> String {
    let mut n = 0;
    while n == 0 || size(path) < bytes {
        let turns: Vec<Value> = (0..20).flat_map(|k| tool_turn(n + k, 12_000)).collect();
        add_lines(path, &turns);
        n += 20;
    }
    path.to_string_lossy().into_owned()
}

pub fn vectors(path: &Path, model: &ModelId, docs: usize, chunks: usize) -> VectorDb {
    let db = VectorDb::open(path).expect("a database");
    for d in 0..docs {
        let texts: Vec<ChunkText> = (0..chunks)
            .map(|c| ChunkText {
                kind: ChunkKind::Turn,
                text: format!("doc {d} chunk {c} {}", prose(c, 700)),
            })
            .collect();
        let of = |c: usize| (0..DIMS).map(move |i| ((d * 31 + c * 7 + i) % 97) as f32 / 97.0 - 0.5);
        let rows: Vec<([u8; 16], Vec<f32>)> = texts
            .iter()
            .enumerate()
            .map(|(c, t)| (hash(&t.text), of(c).collect()))
            .collect();
        let doc = Doc {
            key: format!("claude:peak-{d:05}"),
            title: format!("Session {d}"),
            at: 1_766_000_000.0 + d as f64,
            facets: vec![("project".into(), format!("bench-{}", d % 9))],
            chunks: texts,
        };
        db.put_doc("sessions", "1", &doc).expect("a doc");
        db.put_vectors(model, VecFormat::Q8, &rows)
            .expect("vectors");
    }
    db
}
