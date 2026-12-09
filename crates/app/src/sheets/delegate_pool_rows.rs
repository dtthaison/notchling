use notchling_engine::settings::keys::{DELEGATE_AGY_ACCOUNTS, DELEGATE_CODEX_ACCOUNTS};
use notchling_locale as t;
use serde_json::{json, Value};

use super::settings::{value, Field, Row};

pub const CODEX: &str = DELEGATE_CODEX_ACCOUNTS;
pub const AGY: &str = DELEGATE_AGY_ACCOUNTS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoolLine {
    pub id: String,
    pub email: String,
    pub on: bool,
}

fn stored(read: &dyn Fn(&str) -> Option<Value>, key: &str) -> Vec<String> {
    value(read, key)
        .and_then(|v| {
            v.as_array().map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_owned))
                    .collect()
            })
        })
        .unwrap_or_default()
}

pub fn lines(accounts: &[(String, String)], enabled: &[String]) -> Vec<PoolLine> {
    accounts
        .iter()
        .map(|(id, email)| PoolLine {
            id: id.clone(),
            email: email.clone(),
            on: enabled.is_empty() || enabled.contains(id),
        })
        .collect()
}

pub fn row(
    read: &dyn Fn(&str) -> Option<Value>,
    accounts: &[(String, String)],
    key: &'static str,
) -> Option<Row> {
    let title = match key {
        CODEX => t::settings::delegate_codex_accounts(),
        AGY => t::settings::delegate_agy_accounts(),
        _ => return None,
    };
    (!accounts.is_empty()).then(|| Row {
        key,
        title,
        field: Field::PoolAccounts(lines(accounts, &stored(read, key))),
    })
}

pub fn toggle(rows: &[PoolLine], id: &str) -> Option<Vec<String>> {
    let line = rows.iter().find(|l| l.id == id)?;
    let list: Vec<String> = rows
        .iter()
        .filter(|l| (l.id == id) != l.on)
        .map(|l| l.id.clone())
        .collect();
    if list.is_empty() && line.on {
        return None;
    }
    Some(if list.len() == rows.len() {
        Vec::new()
    } else {
        list
    })
}

pub fn change(key: &'static str, rows: &[PoolLine], option: &str) -> Option<(&'static str, Value)> {
    let id = option.strip_prefix("toggle:")?;
    toggle(rows, id).map(|list| (key, json!(list)))
}

#[cfg(test)]
#[path = "delegate_pool_rows_tests.rs"]
mod tests;
