use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notchling_engine::sessions::Agent;
use notchling_local_api::{ops, topics, Client, ClientError, ClientKind, ConnectOptions};
use serde_json::{json, Value};

use super::{Shared, SourceConfig};
use crate::tools::live::{parse_account_revision, parse_session_account, SessionAccount};

const FIRST_LIST_WAIT: Duration = Duration::from_secs(1);
const LIST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Others {
    pub rows: Arc<Vec<Agent>>,
    pub delegated: Arc<Vec<Agent>>,
    pub elsewhere: Arc<BTreeSet<String>>,
    pub failed: Arc<BTreeMap<String, String>>,
    pub went_on: Arc<BTreeSet<String>>,
    pub accounts: Arc<BTreeMap<String, SessionAccount>>,
    pub listed: Arc<BTreeSet<String>>,
    pub revisions: Arc<BTreeMap<String, u64>>,
}

impl Others {
    pub fn new(rows: Vec<Agent>, delegated: Vec<Agent>) -> Others {
        let listed = rows.iter().chain(delegated.iter());
        let listed = listed.map(|agent| agent.id.clone()).collect();
        Others {
            rows: Arc::new(rows),
            delegated: Arc::new(delegated),
            elsewhere: Arc::default(),
            failed: Arc::default(),
            went_on: Arc::default(),
            accounts: Arc::default(),
            listed: Arc::new(listed),
            revisions: Arc::default(),
        }
    }

    fn revision(&self, id: &str) -> u64 {
        self.revisions.get(id).copied().unwrap_or(0)
    }

    fn accounts_only(&self) -> Others {
        Others {
            accounts: self.accounts.clone(),
            listed: self.listed.clone(),
            ..Others::default()
        }
    }

    fn note_account(&mut self, id: &str, account: Option<&SessionAccount>) {
        Arc::make_mut(&mut self.listed).insert(id.to_owned());
        let accounts = Arc::make_mut(&mut self.accounts);
        match account {
            Some(account) => accounts.insert(id.to_owned(), account.clone()),
            None => accounts.remove(id),
        };
    }

    fn ids(&self) -> impl Iterator<Item = &str> {
        let both = self.rows.iter().chain(self.delegated.iter());
        both.map(|agent| agent.id.as_str())
    }

    fn marking<'a>(mut self, rows: impl Iterator<Item = &'a Value> + Clone) -> Others {
        self.elsewhere = Arc::new(flagged_ids(rows.clone(), "elsewhere"));
        self.went_on = Arc::new(flagged_ids(rows.clone(), "wentOn"));
        self.accounts = Arc::new(rows.clone().filter_map(row_account).collect());
        self.revisions = Arc::new(rows.clone().filter_map(row_revision).collect());
        self.failed = Arc::new(rows.filter_map(turn_failed).collect());
        self
    }

    pub fn from_event(data: &Value) -> Option<Others> {
        let rows = data.get("rows")?.as_array()?;
        let delegated = data.get("delegated").and_then(Value::as_array);
        let delegated = || delegated.into_iter().flatten();
        let others = Others::new(parsed(rows.iter()), parsed(delegated()));
        Some(others.marking(rows.iter().chain(delegated())))
    }

    fn from_list(list: &[Value]) -> Others {
        let marked = |row: &&Value| flagged(row, "delegated");
        Others::new(
            parsed(list.iter().filter(|row| !marked(row))),
            parsed(list.iter().filter(marked)),
        )
        .marking(list.iter())
    }
}

fn row_account(row: &Value) -> Option<(String, SessionAccount)> {
    let id = row.get("id")?.as_str()?;
    Some((id.to_owned(), parse_session_account(row)?))
}

fn row_revision(row: &Value) -> Option<(String, u64)> {
    let id = row.get("id")?.as_str()?;
    Some((id.to_owned(), parse_account_revision(row)))
}

fn turn_failed(row: &Value) -> Option<(String, String)> {
    let text = |key: &str| row.get(key).and_then(Value::as_str).map(str::to_owned);
    Some((text("id")?, text("turnFailed")?))
}

fn flagged(row: &Value, key: &str) -> bool {
    row.get(key).and_then(Value::as_bool) == Some(true)
}

fn flagged_ids<'a>(rows: impl Iterator<Item = &'a Value>, key: &str) -> BTreeSet<String> {
    ids_where(rows, |row| flagged(row, key))
}

fn ids_where<'a>(
    rows: impl Iterator<Item = &'a Value>,
    wanted: impl Fn(&Value) -> bool,
) -> BTreeSet<String> {
    rows.filter(|row| wanted(row))
        .filter_map(|row| row.get("id")?.as_str().map(str::to_owned))
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobMarks {
    pub over: BTreeSet<String>,
    pub unsure: BTreeSet<String>,
    pub continued: BTreeSet<String>,
}

impl JobMarks {
    pub(super) fn of(list: &Value) -> JobMarks {
        let rows = || list.as_array().into_iter().flatten();
        let marked = |key: &str| flagged_ids(rows(), key);
        JobMarks {
            over: marked("jobOver"),
            unsure: marked("jobUnsure"),
            continued: ids_where(rows(), |row| {
                row.get("jobContinued").is_some_and(Value::is_object)
            }),
        }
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
        let state = &mut *state;
        if state.others.is_none() {
            for id in list.listed.iter() {
                let revision = list.revision(id);
                if revision > state.tools.account_revision(id) {
                    state.tools.raise_account_revision(id, revision);
                    state.tools.accounts.remove(id);
                }
            }
            state.kept = None;
            state.others = Some(list);
            state.generation += 1;
        }
    }

    pub(super) fn keep_accounts(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let state = &mut *state;
        let mut kept = state
            .others
            .as_ref()
            .map(Others::accounts_only)
            .or_else(|| state.kept.take())
            .unwrap_or_default();
        for (id, account) in &state.tools.accounts {
            kept.note_account(id, account.as_ref());
        }
        state.kept = Some(kept);
    }

    pub(super) fn set_job_marks(&self, marks: JobMarks) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if *state.job_marks != marks {
            state.job_marks = Arc::new(marks);
            state.generation += 1;
        }
    }

    pub(super) fn set_others(&self, others: Option<Others>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let state = &mut *state;
        if state.others != others {
            if let (Some(was), Some(now)) = (&state.others, &others) {
                let had: BTreeSet<&str> = was.ids().collect();
                for id in now.ids().filter(|id| !had.contains(id)) {
                    state.tools.listed_again(id);
                }
            }
            if let Some(now) = &others {
                for id in now.ids() {
                    if state.tools.raise_account_revision(id, now.revision(id)) {
                        state.tools.accounts.remove(id);
                    } else if let Some(was) = state.others.as_ref() {
                        if was.listed.contains(id) {
                            let held = was.accounts.get(id).cloned();
                            state.tools.accounts.entry(id.to_owned()).or_insert(held);
                        }
                    }
                }
                state.kept = None;
            }
            for id in others.iter().flat_map(|now| now.went_on.iter()) {
                state.tools.went_on(id);
            }
            state.others = others;
            state.generation += 1;
        }
    }
}
