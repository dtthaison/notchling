use notchling_agent::mcp::gate::{self, Refused};
use notchling_agent::mcp::import::{self, Import, Source};
use notchling_agent::mcp::mask;
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Map, Value};
use std::path::Path;

use crate::acting::Request;
use crate::actions::{Actions, SendFailure};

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
    value
        .split_inclusive(char::is_whitespace)
        .map(|piece| {
            let word = piece.trim_end();
            match word.strip_prefix("vault:") {
                Some(entry) => format!("${{vault:{entry}}}{}", &piece[word.len()..]),
                None => piece.to_owned(),
            }
        })
        .collect()
}

fn pair(word: &str) -> Option<(String, String)> {
    let (key, value) = word.split_once('=')?;
    let named = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    named.then(|| (key.to_owned(), as_reference(value)))
}

fn words_of(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut open = false;
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                open = true;
            }
            c if c.is_whitespace() && !quoted => {
                if open {
                    words.push(std::mem::take(&mut word));
                    open = false;
                }
            }
            c => {
                word.push(c);
                open = true;
            }
        }
    }
    if quoted {
        return None;
    }
    if open {
        words.push(word);
    }
    Some(words)
}

fn headers_of(rest: &[String]) -> Option<Map<String, Value>> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for word in rest {
        match pair(word) {
            Some(found) => headers.push(found),
            None => {
                let (_, value) = headers.last_mut()?;
                value.push(' ');
                value.push_str(&as_reference(word));
            }
        }
    }
    Some(headers.into_iter().map(|(k, v)| (k, json!(v))).collect())
}

pub fn parse_add(text: &str) -> Result<Value, String> {
    let bad = || t::settings::mcp_bad_text().to_owned();
    let words = words_of(text).ok_or_else(bad)?;
    let [name, first, rest @ ..] = words.as_slice() else {
        return Err(bad());
    };
    let mut server = Map::new();
    if first.starts_with("http://") || first.starts_with("https://") {
        let (helper, others) = helper_of(rest).ok_or_else(bad)?;
        let headers = headers_of(&others).ok_or_else(bad)?;
        server.insert("type".into(), json!("http"));
        server.insert("url".into(), json!(first));
        if !headers.is_empty() {
            server.insert("headers".into(), Value::Object(headers));
        }
        if let Some(helper) = helper {
            server.insert("headersHelper".into(), json!(helper));
        }
        if first.starts_with("http://") {
            server.insert("allowHttp".into(), json!(true));
        }
    } else {
        let all: Vec<&String> = std::iter::once(first).chain(rest.iter()).collect();
        let mut env = Map::new();
        let mut at = 0;
        while let Some((key, value)) = all.get(at).and_then(|w| pair(w)) {
            env.insert(key, json!(value));
            at += 1;
        }
        let Some((command, args)) = all[at..].split_first() else {
            return Err(bad());
        };
        server.insert("command".into(), json!(command));
        if !args.is_empty() {
            server.insert("args".into(), json!(args));
        }
        if !env.is_empty() {
            server.insert("env".into(), Value::Object(env));
        }
    }
    let server = Value::Object(server);
    if let Err(Refused::Secret) = gate::checked(name, &server) {
        return Err(t::settings::mcp_secret().to_owned());
    }
    Ok(json!({"name": name, "server": server}))
}

pub fn import_calls(found: &Import) -> Vec<Value> {
    found.found.iter().map(call_of).collect()
}

type Words<'a> = (Option<&'a str>, Vec<String>);

fn helper_of(rest: &[String]) -> Option<Words<'_>> {
    let mut helper = None;
    let mut others = Vec::new();
    let mut after = false;
    for word in rest {
        if let Some(command) = word.strip_prefix("headersHelper=") {
            if helper.replace(command).is_some() {
                return None;
            }
            after = true;
            continue;
        }
        if after && pair(word).is_none() {
            return None;
        }
        after = false;
        others.push(word.clone());
    }
    Some((helper, others))
}

fn call_of(found: &import::Found) -> Value {
    json!({"name": found.server.name, "server": found.server.to_json()})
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

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub added: usize,
    pub kept: usize,
    pub needs: usize,
    pub skipped: Vec<String>,
}

fn reason_of(failure: &SendFailure) -> Option<&str> {
    failure.data.as_ref()?.get("reason")?.as_str()
}

pub fn import_found(actions: &Actions, found: &Import) -> Result<Imported, String> {
    let mut done = Imported::default();
    for one in &found.found {
        if !gate::server_passes(&one.server) {
            done.skipped.push(mask::text(&one.server.name));
            continue;
        }
        let sent = actions.send_full(&Request {
            op: ops::AGENT_MCP_SET,
            args: call_of(one),
        });
        match sent {
            Ok(_) => {
                done.added += 1;
                done.needs += one.needs.len();
            }
            Err(e) => match reason_of(&e) {
                Some("exists") => done.kept += 1,
                Some("secret") => done.skipped.push(mask::text(&one.server.name)),
                _ => return Err(e.message),
            },
        }
    }
    Ok(done)
}

pub fn import_claude(actions: &Actions, user_home: &Path) -> Result<String, String> {
    let found = import::read(Source::Claude, user_home, None);
    if found.found.is_empty() {
        return Ok(t::settings::mcp_import_none().to_owned());
    }
    let done = import_found(actions, &found)?;
    let mut text = t::settings::mcp_imported(
        &done.added.to_string(),
        &done.kept.to_string(),
        &done.needs.to_string(),
    );
    if !done.skipped.is_empty() {
        text.push(' ');
        text.push_str(&t::settings::mcp_import_skipped(&done.skipped.join(", ")));
    }
    Ok(text)
}

#[cfg(test)]
#[path = "settings_agent_mcp_tests.rs"]
mod tests;
