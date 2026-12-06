use notchling_agent::mcp::config;
use notchling_agent::mcp::import::{self, Import, Source};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Map, Value};
use std::path::Path;

use crate::acting::Request;
use crate::actions::Actions;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub name: String,
    pub kind: String,
    pub summary: String,
    pub secrets: Vec<String>,
}

pub fn lines_of(reply: &Value) -> Vec<Line> {
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    reply["servers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| Line {
            name: text(row, "name"),
            kind: text(row, "kind"),
            summary: text(row, "summary"),
            secrets: row["secrets"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect(),
        })
        .collect()
}

pub fn vault_note(line: &Line) -> Option<String> {
    (!line.secrets.is_empty()).then(|| t::settings::mcp_vault(&line.secrets.join(", ")))
}

fn as_reference(value: &str) -> String {
    match value.strip_prefix("vault:") {
        Some(entry) => format!("${{vault:{entry}}}"),
        None => value.to_owned(),
    }
}

fn pair(word: &str) -> Option<(String, String)> {
    let (key, value) = word.split_once('=')?;
    let named = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    named.then(|| (key.to_owned(), as_reference(value)))
}

pub fn parse_add(text: &str) -> Result<Value, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let [name, first, rest @ ..] = words.as_slice() else {
        return Err(t::settings::mcp_bad_text().to_owned());
    };
    let mut server = Map::new();
    if first.starts_with("http://") || first.starts_with("https://") {
        let headers: Map<String, Value> = rest
            .iter()
            .filter_map(|w| pair(w))
            .map(|(k, v)| (k, json!(v)))
            .collect();
        server.insert("type".into(), json!("http"));
        server.insert("url".into(), json!(first));
        if !headers.is_empty() {
            server.insert("headers".into(), Value::Object(headers));
        }
        if first.starts_with("http://") {
            server.insert("allowHttp".into(), json!(true));
        }
    } else {
        let all: Vec<&str> = std::iter::once(first).chain(rest.iter()).copied().collect();
        let mut env = Map::new();
        let mut at = 0;
        while let Some((key, value)) = all.get(at).and_then(|w| pair(w)) {
            env.insert(key, json!(value));
            at += 1;
        }
        let Some((command, args)) = all[at..].split_first() else {
            return Err(t::settings::mcp_bad_text().to_owned());
        };
        server.insert("command".into(), json!(command));
        if !args.is_empty() {
            server.insert("args".into(), json!(args));
        }
        if !env.is_empty() {
            server.insert("env".into(), Value::Object(env));
        }
    }
    Ok(json!({"name": name, "server": server}))
}

pub fn import_calls(found: &Import) -> Vec<Value> {
    found
        .found
        .iter()
        .map(|f| json!({"name": f.server.name, "server": f.server.to_json()}))
        .collect()
}

pub fn import_needs(found: &Import) -> usize {
    found.found.iter().map(|f| f.needs.len()).sum()
}

pub fn load(actions: &Actions) -> Result<Vec<Line>, String> {
    actions
        .read(&Request {
            op: ops::AGENT_MCP_LIST,
            args: json!({}),
        })
        .map(|reply| lines_of(&reply))
}

pub fn set(actions: &Actions, args: Value) -> Result<Value, String> {
    actions.send(&Request {
        op: ops::AGENT_MCP_SET,
        args,
    })
}

pub fn remove(actions: &Actions, name: &str) -> Result<Value, String> {
    actions.send(&Request {
        op: ops::AGENT_MCP_REMOVE,
        args: json!({"name": name}),
    })
}

pub fn import_claude(actions: &Actions, user_home: &Path) -> Result<String, String> {
    let found = import::read(Source::Claude, user_home, None);
    if found.found.is_empty() {
        return Ok(t::settings::mcp_import_none().to_owned());
    }
    let (mut added, mut kept) = (0, 0);
    for args in import_calls(&found) {
        match set(actions, args) {
            Ok(_) => added += 1,
            Err(e) if e.contains(config::EXISTS) => kept += 1,
            Err(e) => return Err(e),
        }
    }
    Ok(t::settings::mcp_imported(
        &added.to_string(),
        &kept.to_string(),
        &import_needs(&found).to_string(),
    ))
}

#[cfg(test)]
#[path = "settings_agent_mcp_tests.rs"]
mod tests;
