use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use super::actions::{
    action_key, level, new_grant, plan_ok, route, Action, ActionError, Ask, Class, Grant,
    Initiator, Payload, Route, State, Verdict, CARD_TIMEOUT_MS, DAY_MS,
};

pub const MAX_LEDGER_ROWS: usize = 20_000;
pub const MAX_GRANTS: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub at: i64,
    pub event: String,
    pub action: Action,
}

pub fn ledger_path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("actions")
        .join(organization)
        .join(format!("{bot}.jsonl"))
}

pub fn grants_path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("actions")
        .join(organization)
        .join(format!("{bot}.grants.json"))
}

pub struct Ledger {
    path: PathBuf,
    rows: Vec<Row>,
}

fn io_err(e: impl std::fmt::Display) -> ActionError {
    ActionError::Io(e.to_string())
}

impl Ledger {
    pub fn open(path: PathBuf) -> Result<Ledger, ActionError> {
        let file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Ledger {
                    path,
                    rows: Vec::new(),
                })
            }
            Err(e) => return Err(io_err(e)),
        };
        let mut rows = Vec::new();
        for line in io::BufReader::new(file).lines() {
            let line = line.map_err(io_err)?;
            if line.trim().is_empty() {
                continue;
            }
            rows.push(serde_json::from_str::<Row>(&line).map_err(io_err)?);
        }
        Ok(Ledger { path, rows })
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn append(&mut self, event: &str, action: &Action, at: i64) -> Result<(), ActionError> {
        if self.rows.len() >= MAX_LEDGER_ROWS {
            return Err(ActionError::Io("ledger_full".into()));
        }
        let row = Row {
            at,
            event: event.to_string(),
            action: action.clone(),
        };
        let mut line = serde_json::to_string(&row).map_err(io_err)?;
        line.push('\n');
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io_err)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(io_err)?;
        f.write_all(line.as_bytes()).map_err(io_err)?;
        f.sync_data().map_err(io_err)?;
        self.rows.push(row);
        Ok(())
    }

    pub fn current(&self) -> Vec<Action> {
        let mut order: Vec<String> = Vec::new();
        let mut latest: std::collections::HashMap<String, Action> = Default::default();
        for r in &self.rows {
            if !latest.contains_key(&r.action.id) {
                order.push(r.action.id.clone());
            }
            latest.insert(r.action.id.clone(), r.action.clone());
        }
        order
            .into_iter()
            .filter_map(|id| latest.remove(&id))
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<Action> {
        self.rows
            .iter()
            .rev()
            .find(|r| r.action.id == id)
            .map(|r| r.action.clone())
    }

    pub fn by_key(&self, key: &str) -> Option<Action> {
        self.rows
            .iter()
            .rev()
            .find(|r| r.action.key == key)
            .map(|r| r.action.clone())
    }

    pub fn went_out(&self, key: &str) -> bool {
        self.rows
            .iter()
            .any(|r| r.action.key == key && r.action.state.went_out())
    }

    pub fn decisions(&self) -> Vec<(i64, bool)> {
        self.rows
            .iter()
            .filter(|r| r.event == "decided")
            .map(|r| (r.at, r.action.state == State::Denied))
            .collect()
    }

    pub fn expire(&mut self, now: i64) -> Result<Vec<Action>, ActionError> {
        let due: Vec<Action> = self
            .current()
            .into_iter()
            .filter(|a| a.state == State::Pending && a.expires.is_some_and(|e| e <= now))
            .collect();
        let mut out = Vec::new();
        for mut a in due {
            a.state = State::Draft;
            a.why = "timed_out".into();
            a.expires = None;
            self.append("timed_out", &a, now)?;
            out.push(a);
        }
        Ok(out)
    }

    pub fn judged(
        &mut self,
        id: &str,
        verdict: Option<Verdict>,
        now: i64,
    ) -> Result<Action, ActionError> {
        let mut a = self.get(id).ok_or(ActionError::Unknown)?;
        a.judged = verdict.is_some();
        a.verdict = verdict;
        self.append("judged", &a, now)?;
        Ok(a)
    }
}

pub struct Grants {
    path: PathBuf,
    list: Vec<Grant>,
}

impl Grants {
    pub fn open(path: PathBuf) -> Result<Grants, ActionError> {
        let list = match std::fs::read(&path) {
            Ok(b) => serde_json::from_slice(&b).map_err(io_err)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(io_err(e)),
        };
        Ok(Grants { path, list })
    }

    pub fn all(&self) -> &[Grant] {
        &self.list
    }

    pub fn live(&self, now: i64) -> Vec<Grant> {
        self.list.iter().filter(|g| g.live(now)).cloned().collect()
    }

    fn save(&self) -> Result<(), ActionError> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir).map_err(io_err)?;
        }
        let bytes = serde_json::to_vec_pretty(&self.list).map_err(io_err)?;
        super::home::write_atomic(&self.path, &bytes).map_err(io_err)
    }

    pub fn add(&mut self, grant: Grant, now: i64) -> Result<(), ActionError> {
        self.list.retain(|g| g.live(now) && g.id != grant.id);
        if self.list.len() >= MAX_GRANTS {
            return Err(ActionError::TooWide);
        }
        self.list.push(grant);
        self.save()
    }

    pub fn revoke(&mut self, id: &str) -> Result<Option<Grant>, ActionError> {
        let Some(pos) = self.list.iter().position(|g| g.id == id) else {
            return Ok(None);
        };
        let g = self.list.remove(pos);
        self.save()?;
        Ok(Some(g))
    }
}

pub trait Sender: Send + Sync {
    fn send(&self, action: &Action) -> Result<String, String>;
}

pub struct NoConnector;

impl Sender for NoConnector {
    fn send(&self, _action: &Action) -> Result<String, String> {
        Err("no_connector".into())
    }
}

#[derive(Clone, Debug)]
pub struct Proposal {
    pub id: String,
    pub run: String,
    pub tool: String,
    pub class: Class,
    pub target: String,
    pub payload: Payload,
    pub initiator: Initiator,
    pub tainted: bool,
    pub private: bool,
    pub chat: Option<String>,
    pub plan: String,
    pub writer: String,
    pub installed_at: i64,
}

pub fn propose(
    ledger: &mut Ledger,
    grants: &Grants,
    sender: &dyn Sender,
    p: Proposal,
    now: i64,
) -> Result<(Action, bool), ActionError> {
    if !super::actions::valid_tool(&p.tool) {
        return Err(ActionError::Tool);
    }
    if p.target.trim().is_empty() || p.target.chars().count() > super::actions::MAX_TARGET_CHARS {
        return Err(ActionError::Target);
    }
    plan_ok(p.class, &p.plan)?;
    let sha = p.payload.sha256();
    let key = action_key(&p.run, &p.tool, &sha);
    if let Some(known) = ledger.by_key(&key) {
        return Ok((known, true));
    }
    let lvl = level(p.installed_at, now);
    let live = grants.live(now);
    let r = route(&Ask {
        tool: &p.tool,
        class: p.class,
        target: &p.target,
        payload: &p.payload,
        initiator: p.initiator,
        level: lvl,
        tainted: p.tainted,
        private: p.private,
        chat: p.chat.as_deref(),
        grants: &live,
        now,
    });
    let mut a = Action {
        id: p.id,
        key,
        run: p.run,
        tool: p.tool,
        class: p.class,
        target: p.target,
        payload: p.payload,
        payload_sha256: sha,
        initiator: p.initiator,
        tainted: p.tainted,
        private: p.private,
        level: lvl,
        chat: p.chat,
        plan: p.plan,
        writer: p.writer,
        verdict: None,
        judged: false,
        state: State::Pending,
        why: String::new(),
        grant: None,
        at: now,
        expires: None,
        decided_at: None,
        answer: String::new(),
        receipt: String::new(),
    };
    match r {
        Route::Deny(why) => {
            let _ = why;
            return Err(ActionError::Unreadable);
        }
        Route::Draft(why) => {
            a.state = State::Draft;
            a.why = why.to_string();
            ledger.append("drafted", &a, now)?;
        }
        Route::Card => {
            a.state = State::Pending;
            a.expires = Some(now.saturating_add(CARD_TIMEOUT_MS));
            ledger.append("card", &a, now)?;
        }
        Route::Run => {
            a = execute(ledger, a, sender, now)?;
        }
        Route::RunGranted(g) => {
            a.grant = Some(g);
            a = execute(ledger, a, sender, now)?;
        }
    }
    Ok((a, false))
}

pub fn execute(
    ledger: &mut Ledger,
    mut a: Action,
    sender: &dyn Sender,
    now: i64,
) -> Result<Action, ActionError> {
    if ledger.went_out(&a.key) {
        return ledger.by_key(&a.key).ok_or(ActionError::Unknown);
    }
    a.state = State::Sending;
    a.expires = None;
    ledger.append("sending", &a, now)?;
    match sender.send(&a) {
        Ok(receipt) => {
            a.state = if a.class.needs_plan() {
                State::Sent
            } else {
                State::Done
            };
            a.receipt = receipt.chars().take(200).collect();
            ledger.append("sent", &a, now)?;
        }
        Err(why) => {
            a.state = State::Failed;
            a.why = why.chars().take(80).collect();
            ledger.append("failed", &a, now)?;
        }
    }
    Ok(a)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    AllowOnce,
    AllowChat,
    Always { target: String, until: i64 },
    Edit { payload: Payload },
    Deny,
}

impl Answer {
    pub fn as_str(&self) -> &'static str {
        match self {
            Answer::AllowOnce => "allow_once",
            Answer::AllowChat => "allow_chat",
            Answer::Always { .. } => "always",
            Answer::Edit { .. } => "edit",
            Answer::Deny => "deny",
        }
    }
}

pub struct Decided {
    pub action: Action,
    pub grant: Option<Grant>,
    pub pause: bool,
}

pub fn decide(
    ledger: &mut Ledger,
    grants: &mut Grants,
    sender: &dyn Sender,
    id: &str,
    answer: Answer,
    grant_id: &str,
    now: i64,
) -> Result<Decided, ActionError> {
    let mut a = ledger.get(id).ok_or(ActionError::Unknown)?;
    if !a.state.open() {
        return Err(ActionError::NotOpen);
    }
    let mut made = None;
    match &answer {
        Answer::Edit { payload } => {
            if !payload.readable() {
                return Err(ActionError::Unreadable);
            }
            a.payload = payload.clone();
            a.payload_sha256 = payload.sha256();
            a.key = action_key(&a.run, &a.tool, &a.payload_sha256);
            if ledger.went_out(&a.key) {
                return Err(ActionError::NotOpen);
            }
            a.verdict = None;
            a.judged = false;
            ledger.append("edited", &a, now)?;
            return Ok(Decided {
                action: a,
                grant: None,
                pause: false,
            });
        }
        Answer::Deny => {
            a.state = State::Denied;
            a.decided_at = Some(now);
            a.answer = answer.as_str().into();
            a.expires = None;
            ledger.append("decided", &a, now)?;
            let pause = super::actions::denials_pause(&ledger.decisions(), now);
            return Ok(Decided {
                action: a,
                grant: None,
                pause,
            });
        }
        Answer::AllowChat => {
            if let Some(chat) = a.chat.clone() {
                let until = now.saturating_add(DAY_MS);
                let g = new_grant(
                    grant_id,
                    &a.tool,
                    a.class,
                    &a.target,
                    until,
                    Some(&chat),
                    now,
                )?;
                grants.add(g.clone(), now)?;
                made = Some(g);
            }
        }
        Answer::Always { target, until } => {
            let g = new_grant(grant_id, &a.tool, a.class, target, *until, None, now)?;
            if !super::actions::pattern_matches(&g.target, &a.target) {
                return Err(ActionError::Target);
            }
            grants.add(g.clone(), now)?;
            made = Some(g);
        }
        Answer::AllowOnce => {}
    }
    a.decided_at = Some(now);
    a.answer = answer.as_str().into();
    a.grant = made.as_ref().map(|g| g.id.clone()).or(a.grant);
    ledger.append("decided", &a, now)?;
    let a = execute(ledger, a, sender, now)?;
    Ok(Decided {
        action: a,
        grant: made,
        pause: false,
    })
}
