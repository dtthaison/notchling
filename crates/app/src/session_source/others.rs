use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notchling_engine::sessions::Agent;
use notchling_local_api::{ops, topics, Client, ClientError, ClientKind, ConnectOptions};
use serde_json::{json, Value};

use super::{Shared, SourceConfig};

const FIRST_LIST_WAIT: Duration = Duration::from_secs(1);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);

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

fn parsed<'a>(rows: impl Iterator<Item = &'a Value>) -> Vec<Agent> {
    rows.filter_map(|row| serde_json::from_value(row.clone()).ok())
        .collect()
}

pub(super) fn subscribe(client: &mut Client) -> Result<bool, ClientError> {
    match client.subscribe(&[topics::SESSIONS_OTHERS]) {
        Ok(_) => Ok(true),
        Err(ClientError::Api(_)) => Ok(false),
        Err(e) => Err(e),
    }
}

pub(super) struct FirstList {
    asked: Instant,
    answer: Receiver<Others>,
}

impl FirstList {
    pub fn ask(config: &SourceConfig, options: &ConnectOptions) -> FirstList {
        let (send, answer) = channel();
        let (socket, version) = (config.socket.clone(), config.version.clone());
        let options = *options;
        std::thread::spawn(move || {
            let args = json!({"tools": "others", "delegated": true});
            let listed = Client::connect_with(&socket, ClientKind::App, &version, &options)
                .and_then(|mut client| {
                    client.set_timeout(LIST_TIMEOUT);
                    client.call(ops::SESSIONS_LIST, args)
                });
            if let Ok(Value::Array(list)) = listed {
                let _ = send.send(Others::from_list(&list));
            }
        });
        FirstList {
            asked: Instant::now(),
            answer,
        }
    }

    pub fn soon(&self) -> Option<Others> {
        let left = FIRST_LIST_WAIT.saturating_sub(self.asked.elapsed());
        self.answer.recv_timeout(left).ok()
    }

    pub fn late(&self) -> Option<Others> {
        self.answer.try_recv().ok()
    }
}

impl Shared {
    pub(super) fn first_others(&self, list: Others) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.others.is_none() {
            state.others = Some(list);
            state.generation += 1;
        }
    }

    pub(super) fn set_others(&self, others: Option<Others>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.others != others {
            state.others = others;
            state.generation += 1;
        }
    }
}
