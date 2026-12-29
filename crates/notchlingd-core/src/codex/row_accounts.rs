use super::ID_PREFIX;
use crate::acting_ops::Room;
use notchling_locale::chat;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

const ACCOUNT: &str = "account";
const UNAVAILABLE: &str = "unavailable";
const LISTS: [&str; 2] = ["rows", "delegated"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinnedRows {
    pub revision: u64,
    pub accounts: HashMap<String, (String, String)>,
}

impl PinnedRows {
    pub fn mark(&self, row: &str, value: &mut Value) {
        let Some(fields) = value.as_object_mut() else {
            return;
        };
        if let Some((id, label)) = self.accounts.get(row) {
            fields.insert(ACCOUNT.to_string(), json!({"id": id, "label": label}));
        }
        if self.revision > 0 && row.starts_with(ID_PREFIX) {
            fields.insert("accountRevision".to_string(), json!(self.revision));
        }
    }
}

pub(super) fn unavailable_account() -> (String, String) {
    let label = chat::codex_menu_unavailable();
    (UNAVAILABLE.to_owned(), label.to_owned())
}

fn keep_account(row: &mut Value, mine: &HashSet<String>) {
    let Some(fields) = row.as_object_mut() else {
        return;
    };
    let is_mine = |account: &Value| {
        let id = account.get("id").and_then(Value::as_str);
        id.is_some_and(|id| mine.contains(id))
    };
    if fields.get(ACCOUNT).is_some_and(|account| !is_mine(account)) {
        fields.remove(ACCOUNT);
    }
}

pub fn keep_accounts(rows: &mut Value, mine: &HashSet<String>) {
    for row in rows.as_array_mut().into_iter().flatten() {
        keep_account(row, mine);
    }
}

fn names_an_account(data: &Value) -> bool {
    let lists = LISTS.iter().filter_map(|key| data.get(key)?.as_array());
    lists
        .flatten()
        .chain(data.get("row"))
        .any(|row| row.get(ACCOUNT).is_some())
}

pub fn publish_rows(room: &dyn Room, topic: &str, event: &str, data: &Value) {
    if !names_an_account(data) {
        return room.publish(topic, event, data);
    }
    let nobody = HashSet::new();
    let mut agents = data.clone();
    for key in LISTS {
        if let Some(rows) = agents.get_mut(key) {
            keep_accounts(rows, &nobody);
        }
    }
    if let Some(row) = agents.get_mut("row") {
        keep_account(row, &nobody);
    }
    room.publish_by_tier(topic, event, data, &agents);
}
