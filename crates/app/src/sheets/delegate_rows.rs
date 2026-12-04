use notchling_engine::settings::keys::DELEGATE_CLAUDE_ACCOUNTS;
use notchling_locale as t;
use serde_json::{json, Value};

use super::settings::{value, Field, Row};

pub const KEY: &str = DELEGATE_CLAUDE_ACCOUNTS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub id: String,
    pub email: String,
    pub on: bool,
    pub first: bool,
    pub last: bool,
}

fn stored(read: &dyn Fn(&str) -> Option<Value>) -> Vec<String> {
    value(read, KEY)
        .and_then(|v| {
            v.as_array().map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_owned))
                    .collect()
            })
        })
        .unwrap_or_default()
}

pub fn lines(accounts: &[(String, String)], enabled: &[String]) -> Vec<Line> {
    let mut on: Vec<&(String, String)> = Vec::new();
    for id in enabled {
        if let Some(account) = accounts.iter().find(|(a, _)| a == id) {
            if !on.iter().any(|(a, _)| a == id) {
                on.push(account);
            }
        }
    }
    let count = on.len();
    let off = accounts
        .iter()
        .filter(|(id, _)| !on.iter().any(|(a, _)| a == id));
    on.iter()
        .copied()
        .enumerate()
        .map(|(i, account)| (account, true, i))
        .chain(off.map(|account| (account, false, 0)))
        .map(|((id, email), is_on, i)| Line {
            id: id.clone(),
            email: email.clone(),
            on: is_on,
            first: !is_on || i == 0,
            last: !is_on || i + 1 == count,
        })
        .collect()
}

pub fn row(read: &dyn Fn(&str) -> Option<Value>, accounts: &[(String, String)]) -> Option<Row> {
    (!accounts.is_empty()).then(|| Row {
        key: KEY,
        title: t::settings::delegate_claude_accounts(),
        field: Field::ClaudeAccounts(lines(accounts, &stored(read))),
    })
}

fn enabled(rows: &[Line]) -> Vec<String> {
    rows.iter().filter(|l| l.on).map(|l| l.id.clone()).collect()
}

pub fn toggle(rows: &[Line], id: &str) -> Vec<String> {
    let mut list = enabled(rows);
    match list.iter().position(|a| a == id) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(id.to_owned()),
    }
    list
}

pub fn move_row(rows: &[Line], id: &str, by: i32) -> Vec<String> {
    let mut list = enabled(rows);
    if let Some(at) = list.iter().position(|a| a == id) {
        let to = (at as i64 + i64::from(by)).clamp(0, list.len() as i64 - 1) as usize;
        let moved = list.remove(at);
        list.insert(to, moved);
    }
    list
}

pub fn change(rows: &[Line], option: &str) -> Option<(&'static str, Value)> {
    let (action, id) = option.split_once(':')?;
    let line = rows.iter().find(|l| l.id == id)?;
    match action {
        "toggle" => Some((KEY, json!(toggle(rows, id)))),
        "up" if line.on => Some((KEY, json!(move_row(rows, id, -1)))),
        "down" if line.on => Some((KEY, json!(move_row(rows, id, 1)))),
        _ => None,
    }
}

#[cfg(test)]
#[path = "delegate_rows_tests.rs"]
mod tests;
