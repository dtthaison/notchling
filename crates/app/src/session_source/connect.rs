use std::time::Duration;

use notchling_engine::sessions::Agent;
use notchling_local_api::{ops, topics, Client, ClientError, ClientKind, ConnectOptions};
use serde_json::Value;

use super::others::{self, FirstList, Others};
use super::recovery::Recovery;
use super::{held_change, now_ms, remote_codex, remote_shells, split_remote, SourceConfig};
use crate::chat::asks::{self, AskFeed};
use crate::chat::outbox::OutboxFeed;
use crate::chat::reload_feed::ReloadFeed;

#[derive(Default)]
pub(super) struct Rows {
    pub agents: Option<Vec<Agent>>,
    pub shells: Vec<Agent>,
    pub remote_codex: Vec<Agent>,
    pub job_marks: others::JobMarks,
}

pub(super) struct Connected {
    pub client: Client,
    pub pid: Option<u32>,
    pub rows: Rows,
    pub listed: bool,
    pub others: Option<Others>,
    pub first_others: Option<FirstList>,
    pub prompts: Option<Vec<Value>>,
    pub outbox: OutboxFeed,
    pub asks: AskFeed,
    pub reloads: ReloadFeed,
}

pub(super) fn list(client: &mut Client) -> Result<Option<Rows>, ClientError> {
    let args = serde_json::json!({"remote": ["shell", "codex"]});
    let listed = match client.call(ops::SESSIONS_LIST, args) {
        Ok(listed) => listed,
        Err(ClientError::Api(_)) => return Ok(None),
        Err(e) => return Err(e),
    };
    let job_marks = others::JobMarks::of(&listed);
    let (agents, shells, remote_codex) = split_remote(
        serde_json::from_value::<Vec<Agent>>(listed)
            .map_err(|e| ClientError::Protocol(e.to_string()))?,
    );
    Ok(Some(Rows {
        agents: Some(agents),
        shells,
        remote_codex,
        job_marks,
    }))
}

fn not_started(error: ClientError) -> ClientError {
    match error {
        ClientError::Timeout => ClientError::NotRunning(std::io::ErrorKind::TimedOut.into()),
        other => other,
    }
}

pub(super) fn connect(
    config: &SourceConfig,
    recovery: &mut Recovery,
) -> Result<Connected, ClientError> {
    let options = ConnectOptions {
        check_server: config.check_server,
        ..ConnectOptions::default()
    };
    let open = || Client::connect_with(&config.socket, ClientKind::App, &config.version, &options);
    let mut client = match open() {
        Err(ClientError::NotRunning(_)) if recovery.may_start(config) => {
            if let Some(start) = &config.start {
                let made = start(&config.socket);
                recovery.started(&made);
                made.map_err(not_started)?;
            }
            open()?
        }
        other => other?,
    };
    client.subscribe(&[topics::SESSIONS])?;
    let followed = match client.subscribe(&[topics::PROMPTS]) {
        Ok(_) => true,
        Err(ClientError::Api(_)) => false,
        Err(e) => return Err(e),
    };
    match client.subscribe(&[topics::TOOLS]) {
        Ok(_) | Err(ClientError::Api(_)) => {}
        Err(e) => return Err(e),
    }
    let reloading = match client.subscribe(&[topics::RELOADS]) {
        Ok(_) => true,
        Err(ClientError::Api(_)) => false,
        Err(e) => return Err(e),
    };
    match client.subscribe(&[topics::CHAT]) {
        Ok(_) | Err(ClientError::Api(_)) => {}
        Err(e) => return Err(e),
    }
    let outboxed = match client.subscribe(&[topics::OUTBOX]) {
        Ok(_) => true,
        Err(ClientError::Api(_)) => false,
        Err(e) => return Err(e),
    };
    let first_others = others::subscribe(&mut client)?.then(|| FirstList::ask(config, &options));
    let first = list(&mut client)?;
    let listed = first.is_some();
    let mut rows = first.unwrap_or_default();
    let mut outbox = OutboxFeed::default();
    if outboxed {
        match client.call(ops::OUTBOX_LIST, serde_json::json!({})) {
            Ok(Value::Array(list)) => outbox.seed(&list),
            Ok(_) | Err(ClientError::Api(_)) => {}
            Err(e) => return Err(e),
        }
    }
    let mut asks = asks::seed(&mut client)?;
    let mut prompts = match followed {
        true => match client.call(ops::PROMPTS_LIST, serde_json::json!({})) {
            Ok(Value::Array(list)) => Some(list),
            Ok(_) | Err(ClientError::Api(_)) => None,
            Err(e) => return Err(e),
        },
        false => None,
    };
    let mut reloads = match reloading {
        true => match client.call(ops::SESSION_RELOAD_STATE, serde_json::json!({"all": true})) {
            Ok(reply) => ReloadFeed::seed(&reply),
            Err(ClientError::Api(_)) => ReloadFeed::default(),
            Err(e) => return Err(e),
        },
        false => ReloadFeed::default(),
    };
    let mut others = first_others.as_ref().and_then(FirstList::soon);
    while let Some(event) = client.next_event(Duration::ZERO)? {
        match event.event.as_str() {
            topics::SESSIONS_CHANGED => {
                rows.job_marks = others::JobMarks::of(&event.data);
                if let Ok(newer) = serde_json::from_value(event.data) {
                    rows.agents = Some(newer);
                }
            }
            topics::SESSIONS_REMOTE_SHELL => {
                if let Ok(newer) = serde_json::from_value::<Vec<Agent>>(event.data) {
                    rows.shells = remote_shells(newer);
                }
            }
            topics::SESSIONS_REMOTE_CODEX => {
                if let Ok(newer) = serde_json::from_value::<Vec<Agent>>(event.data) {
                    rows.remote_codex = remote_codex(newer);
                }
            }
            topics::SESSIONS_OTHERS => {
                if let Some(newer) = Others::from_event(&event.data) {
                    others = Some(newer);
                }
            }
            topics::OUTBOX_CHANGED | topics::OUTBOX_REMOVED => {
                outbox.apply(&event, now_ms());
            }
            topics::ASK_CHANGED | topics::ASK_REMOVED => {
                asks.apply(&event.event, &event.data);
            }
            topics::RELOAD_CHANGED => {
                reloads.apply(&event.data);
            }
            _ => {
                if let Some(list) = &mut prompts {
                    held_change(list, &event);
                }
            }
        }
    }
    Ok(Connected {
        pid: client.server_pid(),
        client,
        rows,
        listed,
        others,
        first_others,
        prompts,
        outbox,
        asks,
        reloads,
    })
}
