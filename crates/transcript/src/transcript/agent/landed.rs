use serde_json::Value;
use std::fs::File;
use std::io::{BufRead, BufReader};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landed {
    No,
    Queued,
    Taken,
    Dropped,
    Lost,
}

pub fn landed(path: &str, outbox: &str) -> Landed {
    let Ok(file) = File::open(path) else {
        return Landed::No;
    };
    let mut queued: Option<String> = None;
    let mut dropped: Option<Landed> = None;
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let mine = line.contains(outbox);
        if !mine && !(queued.is_some() && line.contains("\"dropped\"")) {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let kind = value.get("t").and_then(Value::as_str);
        let named = value.get("outbox").and_then(Value::as_str) == Some(outbox);
        match kind {
            Some("user") if named => return Landed::Taken,
            Some("queued") if named => {
                queued = value.get("id").and_then(Value::as_str).map(String::from);
                dropped = None;
            }
            Some("dropped") if queued.is_some() => {
                let id = value.get("id").and_then(Value::as_str);
                if id == queued.as_deref() {
                    let reason = value.get("reason").and_then(Value::as_str);
                    dropped = Some(match reason {
                        Some("host_gone") => Landed::Lost,
                        _ => Landed::Dropped,
                    });
                }
            }
            _ => {}
        }
    }
    match queued {
        Some(_) => dropped.unwrap_or(Landed::Queued),
        None => Landed::No,
    }
}
