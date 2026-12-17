use super::earlier_message_paths;
use crate::transcript::model::{Conversation, ItemKind};
use crate::transcript::util::{parse_date, parse_object};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;

const MAX_USER_LINE: usize = 4 * 1024 * 1024;

type Lines = HashMap<u64, (String, String)>;

fn stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

fn user_lines(path: &str) -> Lines {
    let mut out = Lines::new();
    let Ok(file) = std::fs::File::open(path) else {
        return out;
    };
    let own = stem(path);
    for line in BufReader::new(file).split(b'\n').map_while(Result::ok) {
        if line.len() > MAX_USER_LINE || !line.windows(6).any(|w| w == b"\"user\"") {
            continue;
        }
        let Some(obj) = parse_object(&line) else {
            continue;
        };
        if obj.get("type").and_then(Value::as_str) != Some("user") {
            continue;
        }
        let uuid = obj.get("uuid").and_then(Value::as_str);
        let date = obj
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_date);
        let (Some(uuid), Some(date)) = (uuid, date) else {
            continue;
        };
        let session = obj
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map_or_else(|| own.clone(), String::from);
        out.entry(date.to_bits())
            .or_insert((session, uuid.to_string()));
    }
    out
}

pub fn stable_user_ids(path: &str, conversation: &mut Conversation) {
    let own = stem(path);
    let mut paths: HashMap<String, String> = earlier_message_paths(path)
        .into_iter()
        .map(|p| (stem(&p), p))
        .collect();
    paths.insert(own.clone(), path.to_string());
    let mut files: HashMap<String, Lines> = HashMap::new();
    for item in &mut conversation.items {
        if !matches!(item.kind, ItemKind::User { .. }) {
            continue;
        }
        let from = item
            .id
            .split_once(':')
            .map(|(from, _)| from.to_string())
            .filter(|from| paths.contains_key(from))
            .unwrap_or_else(|| own.clone());
        let found = item.date.and_then(|date| {
            let lines = files
                .entry(from.clone())
                .or_insert_with(|| user_lines(&paths[&from]));
            lines
                .get(&date.to_bits())
                .map(|(session, uuid)| format!("{session}/{uuid}"))
        });
        item.id = found.unwrap_or_default();
    }
}
