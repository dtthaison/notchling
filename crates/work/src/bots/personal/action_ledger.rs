use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

use super::actions::{
    action_key, level, new_grant, plan_ok, route, Action, ActionError, Ask, Class, Grant,
    Initiator, Payload, Route, State, Verdict, CARD_TIMEOUT_MS, DAY_MS,
};

pub const MAX_LEDGER_ROWS: usize = 20_000;
pub const MAX_LEDGER_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_GRANTS: usize = 50;
pub const KEEP_CLOSED_MS: i64 = 90 * DAY_MS;
pub const HOUR_MS: i64 = 3_600_000;
pub const MAX_BYTES_AN_HOUR: usize = 4_000_000;

pub fn per_hour(initiator: Initiator) -> usize {
    if initiator == Initiator::Owner {
        240
    } else {
        60
    }
}

fn private_dir(path: &Path) -> Result<(), ActionError> {
    match path.parent() {
        Some(dir) => notchling_platform::files::ensure_private_dir(dir).map_err(io_err),
        None => Ok(()),
    }
}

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
    bytes: u64,
}

fn io_err(e: impl std::fmt::Display) -> ActionError {
    ActionError::Io(e.to_string())
}

#[cfg(unix)]
fn tighten(file: &std::fs::File) -> Result<(), ActionError> {
    use std::os::unix::fs::PermissionsExt;
    let mode = file.metadata().map_err(io_err)?.permissions().mode();
    if mode & 0o077 != 0 {
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(io_err)?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn tighten(_file: &std::fs::File) -> Result<(), ActionError> {
    Ok(())
}

impl Ledger {
    pub fn open(path: PathBuf) -> Result<Ledger, ActionError> {
        let file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Ledger {
                    path,
                    rows: Vec::new(),
                    bytes: 0,
                })
            }
            Err(e) => return Err(io_err(e)),
        };
        tighten(&file)?;
        let mut rows = Vec::new();
        let mut bytes = 0u64;
        for line in io::BufReader::new(file).lines() {
            let line = line.map_err(io_err)?;
            bytes += line.len() as u64 + 1;
            if line.trim().is_empty() {
                continue;
            }
            rows.push(serde_json::from_str::<Row>(&line).map_err(io_err)?);
        }
        Ok(Ledger { path, rows, bytes })
    }

    pub fn full(&self) -> bool {
        self.rows.len() >= MAX_LEDGER_ROWS || self.bytes >= MAX_LEDGER_BYTES
    }

    pub fn compact(&mut self, now: i64) -> Result<(), ActionError> {
        let keep: Vec<String> = self
            .current()
            .into_iter()
            .filter(|a| {
                a.state == State::Pending
                    || a.state.went_out()
                    || a.at.saturating_add(KEEP_CLOSED_MS) > now
            })
            .map(|a| a.id)
            .collect();
        let mut rows: Vec<Row> = Vec::new();
        for id in keep {
            if let Some(r) = self.rows.iter().rev().find(|r| r.action.id == id) {
                rows.push(r.clone());
            }
        }
        rows.sort_by_key(|r| r.at);
        let mut text = String::new();
        for r in &rows {
            text.push_str(&serde_json::to_string(r).map_err(io_err)?);
            text.push('\n');
        }
        private_dir(&self.path)?;
        let next = self.path.with_extension("jsonl.next");
        notchling_platform::files::write_private_no_follow(&next, text.as_bytes())
            .map_err(io_err)?;
        std::fs::rename(&next, &self.path).map_err(io_err)?;
        self.bytes = text.len() as u64;
        self.rows = rows;
        Ok(())
    }

    pub fn admit(
        &self,
        initiator: Initiator,
        payload: &Payload,
        now: i64,
    ) -> Result<(), ActionError> {
        let since = now.saturating_sub(HOUR_MS);
        let recent: Vec<Action> = self
            .current()
            .into_iter()
            .filter(|a| a.initiator == initiator && a.at > since)
            .collect();
        if recent.len() >= per_hour(initiator) {
            return Err(ActionError::RateLimited);
        }
        let size = |p: &Payload| serde_json::to_vec(p).map(|v| v.len()).unwrap_or(0);
        let used: usize = recent.iter().map(|a| size(&a.payload)).sum();
        if used.saturating_add(size(payload)) > MAX_BYTES_AN_HOUR {
            return Err(ActionError::RateLimited);
        }
        Ok(())
    }

    pub fn recover(&mut self, now: i64) -> Result<Vec<Action>, ActionError> {
        let stuck: Vec<Action> = self
            .current()
            .into_iter()
            .filter(|a| a.state == State::Sending)
            .collect();
        let mut out = Vec::new();
        for mut a in stuck {
            a.state = State::Failed;
            a.why = "unknown".into();
            self.append("unknown", &a, now)?;
            out.push(a);
        }
        Ok(out)
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn append(&mut self, event: &str, action: &Action, at: i64) -> Result<(), ActionError> {
        let row = Row {
            at,
            event: event.to_string(),
            action: action.clone(),
        };
        let mut line = serde_json::to_string(&row).map_err(io_err)?;
        line.push('\n');
        private_dir(&self.path)?;
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut f = options.open(&self.path).map_err(io_err)?;
        f.write_all(line.as_bytes()).map_err(io_err)?;
        f.sync_data().map_err(io_err)?;
        self.bytes += line.len() as u64;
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
        let Some(v) = verdict.filter(|v| v.payload_sha256 == a.payload_sha256) else {
            return Ok(a);
        };
        if !a.state.open() {
            return Ok(a);
        }
        a.judged = true;
        a.verdict = Some(v);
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
        private_dir(&self.path)?;
        let bytes = serde_json::to_vec_pretty(&self.list).map_err(io_err)?;
        let next = self.path.with_extension("json.next");
        notchling_platform::files::write_private_no_follow(&next, &bytes).map_err(io_err)?;
        std::fs::rename(&next, &self.path).map_err(io_err)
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
    pub floor: Class,
}

pub struct Begun {
    pub action: Action,
    pub replayed: bool,
    pub send: bool,
}

pub fn propose(
    ledger: &mut Ledger,
    grants: &Grants,
    sender: &dyn Sender,
    p: Proposal,
    now: i64,
) -> Result<(Action, bool), ActionError> {
    let b = propose_begin(ledger, grants, p, now)?;
    if !b.send {
        return Ok((b.action, b.replayed));
    }
    let result = sender.send(&b.action);
    Ok((finish(ledger, b.action, result, now)?, false))
}

pub fn propose_begin(
    ledger: &mut Ledger,
    grants: &Grants,
    p: Proposal,
    now: i64,
) -> Result<Begun, ActionError> {
    if !super::actions::valid_tool(&p.tool) {
        return Err(ActionError::Tool);
    }
    if p.class.rank() < p.floor.rank() {
        return Err(ActionError::ClassTooLow);
    }
    if !p.payload.readable() {
        return Err(ActionError::Unreadable);
    }
    if p.target.trim().is_empty()
        || p.target.chars().count() > super::actions::MAX_TARGET_CHARS
        || !p.payload.names_target(&p.target)
    {
        return Err(ActionError::Target);
    }
    plan_ok(p.class, &p.plan)?;
    let sha = p.payload.sha256();
    let key = action_key(&p.run, &p.tool, &sha);
    if let Some(known) = ledger.by_key(&key) {
        return Ok(Begun {
            action: known,
            replayed: true,
            send: false,
        });
    }
    if ledger.full() {
        ledger.compact(now)?;
        if ledger.full() {
            return Err(ActionError::Full);
        }
    }
    ledger.admit(p.initiator, &p.payload, now)?;
    let earlier = ledger.current();
    let earlier = earlier
        .iter()
        .filter(|a| !p.run.is_empty() && a.run == p.run);
    let (tainted, private) = earlier.fold((p.tainted, p.private), |(t, s), a| {
        (t || a.tainted, s || a.private)
    });
    let p = Proposal {
        tainted,
        private,
        ..p
    };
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
        attempt: 0,
    };
    let send = match r {
        Route::Deny("too_big") => return Err(ActionError::TooBig),
        Route::Deny(_) => return Err(ActionError::Unreadable),
        Route::Draft(why) => {
            a.state = State::Draft;
            a.why = why.to_string();
            ledger.append("drafted", &a, now)?;
            false
        }
        Route::Card => {
            a.state = State::Pending;
            a.expires = Some(now.saturating_add(CARD_TIMEOUT_MS));
            ledger.append("card", &a, now)?;
            false
        }
        Route::Run => {
            let (b, send) = begin(ledger, a, now)?;
            a = b;
            send
        }
        Route::RunGranted(g) => {
            a.grant = Some(g);
            let (b, send) = begin(ledger, a, now)?;
            a = b;
            send
        }
    };
    Ok(Begun {
        action: a,
        replayed: false,
        send,
    })
}

pub fn begin(ledger: &mut Ledger, mut a: Action, now: i64) -> Result<(Action, bool), ActionError> {
    if ledger.went_out(&a.key) {
        return Ok((ledger.by_key(&a.key).ok_or(ActionError::Unknown)?, false));
    }
    a.state = State::Sending;
    a.expires = None;
    ledger.append("sending", &a, now)?;
    Ok((a, true))
}

pub fn finish(
    ledger: &mut Ledger,
    mut a: Action,
    result: Result<String, String>,
    now: i64,
) -> Result<Action, ActionError> {
    match result {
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

pub fn execute(
    ledger: &mut Ledger,
    a: Action,
    sender: &dyn Sender,
    now: i64,
) -> Result<Action, ActionError> {
    let (a, send) = begin(ledger, a, now)?;
    if !send {
        return Ok(a);
    }
    let result = sender.send(&a);
    finish(ledger, a, result, now)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    AllowOnce,
    AllowChat,
    Always { target: String, until: i64 },
    Edit { payload: Payload },
    Deny,
    Retry,
}

impl Answer {
    pub fn as_str(&self) -> &'static str {
        match self {
            Answer::AllowOnce => "allow_once",
            Answer::AllowChat => "allow_chat",
            Answer::Always { .. } => "always",
            Answer::Edit { .. } => "edit",
            Answer::Deny => "deny",
            Answer::Retry => "retry",
        }
    }

    pub fn allows(&self) -> bool {
        matches!(
            self,
            Answer::AllowOnce | Answer::AllowChat | Answer::Always { .. } | Answer::Retry
        )
    }
}

pub struct Decided {
    pub action: Action,
    pub grant: Option<Grant>,
    pub pause: bool,
    pub send: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn decide(
    ledger: &mut Ledger,
    grants: &mut Grants,
    sender: &dyn Sender,
    id: &str,
    answer: Answer,
    seen: Option<&str>,
    grant_id: &str,
    now: i64,
) -> Result<Decided, ActionError> {
    let mut d = decide_begin(ledger, grants, id, answer, seen, grant_id, now)?;
    if d.send {
        let result = sender.send(&d.action);
        d.action = finish(ledger, d.action, result, now)?;
        d.send = false;
    }
    Ok(d)
}

pub fn decide_begin(
    ledger: &mut Ledger,
    grants: &mut Grants,
    id: &str,
    answer: Answer,
    seen: Option<&str>,
    grant_id: &str,
    now: i64,
) -> Result<Decided, ActionError> {
    let mut a = ledger.get(id).ok_or(ActionError::Unknown)?;
    let stale = seen.is_some_and(|s| s != a.payload_sha256);
    if answer != Answer::Deny && (stale || (answer.allows() && seen.is_none())) {
        return Err(ActionError::Stale);
    }
    if answer == Answer::Retry {
        if a.state != State::Failed {
            return Err(ActionError::NotOpen);
        }
        if !a.payload.fits_card() {
            return Err(ActionError::TooBig);
        }
        a.attempt = a.attempt.saturating_add(1);
        a.key = action_key(
            &format!("{}#{}", a.run, a.attempt),
            &a.tool,
            &a.payload_sha256,
        );
        a.why = String::new();
        a.receipt = String::new();
        a.decided_at = Some(now);
        a.answer = answer.as_str().into();
        ledger.append("decided", &a, now)?;
        let (a, send) = begin(ledger, a, now)?;
        return Ok(Decided {
            action: a,
            grant: None,
            pause: false,
            send,
        });
    }
    if !a.state.open() {
        return Err(ActionError::NotOpen);
    }
    let mut made = None;
    match &answer {
        Answer::Edit { payload } => {
            if !payload.readable() {
                return Err(ActionError::Unreadable);
            }
            if !a.payload.same_frame(payload) {
                return Err(ActionError::EditScope);
            }
            if !payload.fits_card() {
                return Err(ActionError::TooBig);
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
                send: false,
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
                send: false,
            });
        }
        _ => {}
    }
    if a.why == "timed_out" || a.expires.is_some_and(|e| e <= now) {
        return Err(ActionError::Expired);
    }
    if !a.payload.fits_card() {
        return Err(ActionError::TooBig);
    }
    match &answer {
        Answer::AllowChat => {
            let chat = a.chat.clone().ok_or(ActionError::NoChat)?;
            let until = now.saturating_add(DAY_MS);
            let mut g = new_grant(
                grant_id,
                &a.tool,
                a.class,
                &a.target,
                until,
                Some(&chat),
                now,
            )?;
            g.marks = Some(a.marks().marks());
            grants.add(g.clone(), now)?;
            made = Some(g);
        }
        Answer::Always { target, until } => {
            let mut g = new_grant(grant_id, &a.tool, a.class, target, *until, None, now)?;
            let recipients = a.payload.recipients();
            if !super::actions::pattern_matches(&g.target, &a.target)
                || !recipients
                    .iter()
                    .all(|r| super::actions::pattern_matches(&g.target, r.trim()))
            {
                return Err(ActionError::Target);
            }
            g.marks = Some(a.marks().marks());
            grants.add(g.clone(), now)?;
            made = Some(g);
        }
        _ => {}
    }
    a.decided_at = Some(now);
    a.answer = answer.as_str().into();
    a.grant = made.as_ref().map(|g| g.id.clone()).or(a.grant);
    ledger.append("decided", &a, now)?;
    let (a, send) = begin(ledger, a, now)?;
    Ok(Decided {
        action: a,
        grant: made,
        pause: false,
        send,
    })
}
