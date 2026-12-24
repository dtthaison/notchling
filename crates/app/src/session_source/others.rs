use std::sync::Arc;
use std::time::Duration;

use notchling_engine::sessions::Agent;
use notchling_local_api::{ops, topics, Client, ClientError, CALL_TIMEOUT};
use serde_json::{json, Value};

use super::Shared;

pub(super) const FIRST_LIST_WAIT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Others {
    pub rows: Arc<Vec<Agent>>,
    pub delegated: Arc<Vec<Agent>>,
}

impl Others {
    pub fn new(rows: Vec<Agent>, delegated: Vec<Agent>) -> Others {
        Others {
            rows: Arc::new(rows),
            delegated: Arc::new(delegated),
        }
    }

    pub fn from_event(data: &Value) -> Option<Others> {
        let rows = data.get("rows")?.as_array()?;
        let delegated = data.get("delegated").and_then(Value::as_array);
        Some(Others::new(
            parsed(rows.iter()),
            parsed(delegated.into_iter().flatten()),
        ))
    }

    fn from_list(list: &[Value]) -> Others {
        let marked = |row: &&Value| row.get("delegated").and_then(Value::as_bool) == Some(true);
        Others::new(
            parsed(list.iter().filter(|row| !marked(row))),
            parsed(list.iter().filter(marked)),
        )
    }
}

fn counts(row: &Value) -> bool {
    let tool = row.get("tool").and_then(Value::as_str);
    row.get("node").is_none_or(Value::is_null)
        && tool.is_some_and(|tool| tool != "claude" && tool != "shell")
}

fn parsed<'a>(rows: impl Iterator<Item = &'a Value>) -> Vec<Agent> {
    rows.filter(|row| counts(row))
        .filter_map(|row| serde_json::from_value(row.clone()).ok())
        .collect()
}

pub(super) fn subscribe(client: &mut Client) -> Result<bool, ClientError> {
    match client.subscribe(&[topics::SESSIONS_OTHERS]) {
        Ok(_) => Ok(true),
        Err(ClientError::Api(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) fn first(client: &mut Client) -> Result<Option<Others>, ClientError> {
    let args = json!({"tools": "all", "delegated": true});
    client.set_timeout(FIRST_LIST_WAIT);
    let listed = client.call(ops::SESSIONS_LIST, args);
    client.set_timeout(CALL_TIMEOUT);
    match listed {
        Ok(Value::Array(list)) => Ok(Some(Others::from_list(&list))),
        Ok(_) | Err(ClientError::Api(_) | ClientError::Timeout) => Ok(None),
        Err(e) => Err(e),
    }
}

impl Shared {
    pub(super) fn set_others(&self, others: Option<Others>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.others != others {
            state.others = others;
            state.generation += 1;
        }
    }
}
