use super::agent_target::AgentCli;
use super::options::Options;
use super::outcome::Outcome;
use notchling_platform::files;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FOLDER: &str = "delegations";
pub const DESCRIPTION_CHARS: usize = 80;
pub const STALE_AFTER_SECS: f64 = 24.0 * 3600.0;
pub const KEEP_SECS: f64 = 14.0 * 24.0 * 3600.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Ok,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Ended(End),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delegation {
    pub version: u32,
    pub parent_session: String,
    pub parent_cwd: String,
    pub tool: String,
    pub session: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub description: String,
    pub started: f64,
    pub ended: Option<f64>,
    pub outcome: Option<End>,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tried_accounts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attempt_accounts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_accounts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retried_on: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub timed_out: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub write: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commands_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub followup_of: Option<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub followups: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_started: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub needs_checks: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<KeptReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Earlier::is_empty")]
    pub earlier: Earlier,
    #[serde(default, skip_serializing_if = "is_false")]
    pub image: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_at_start: Option<PlanUse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_at_end: Option<PlanUse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_plans: Vec<PlanTime>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanTime {
    pub account: String,
    pub began: f64,
    pub ended: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<PlanUse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<PlanUse>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PlanUse {
    pub account: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_resets_at: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week_resets_at: Option<f64>,
    #[serde(skip_serializing_if = "is_false")]
    pub chat: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_at: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Earlier {
    #[serde(skip_serializing_if = "is_false")]
    pub wrote: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub unknown: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub heads: Vec<String>,
}

impl Earlier {
    fn is_empty(&self) -> bool {
        *self == Earlier::default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptReview {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    pub findings: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rounds: u32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub exhausted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub escalated_to: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub needs_person: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub approved: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<super::outcome::RoundNote>,
}

impl KeptReview {
    pub fn of(note: &super::outcome::ReviewNote) -> KeptReview {
        KeptReview {
            by: note.by.clone(),
            findings: note.findings.clone(),
            rounds: note.rounds,
            exhausted: note.exhausted,
            escalated_to: note.escalated_to.clone(),
            needs_person: note.needs_person,
            approved: note.approved,
            log: note.log.clone(),
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl Delegation {
    pub const VERSION: u32 = 1;

    pub fn new(
        parent_session: &str,
        parent_cwd: &str,
        options: &Options,
        now: f64,
        pid: u32,
    ) -> Delegation {
        Delegation {
            version: Delegation::VERSION,
            parent_session: parent_session.to_string(),
            parent_cwd: parent_cwd.to_string(),
            tool: options.tool.raw().to_string(),
            session: options.session.clone().filter(|s| plain_id(s)),
            model: options.model.clone(),
            effort: options.effort.clone(),
            description: describe(&options.prompt),
            started: now,
            ended: None,
            outcome: None,
            pid,
            account: None,
            account_label: None,
            tried_accounts: Vec::new(),
            attempt_accounts: Vec::new(),
            skipped_accounts: Vec::new(),
            retried_on: None,
            timed_out: false,
            folder: Some(options.folder.clone()),
            write: options.write,
            commands: options.commands.clone(),
            commands_from: None,
            followup_of: options.session.clone().filter(|s| plain_id(s)),
            followups: 0,
            last_started: None,
            reason: None,
            machine: None,
            dispatch: None,
            needs_checks: false,
            review: None,
            quiet_secs: None,
            branch: None,
            head: None,
            earlier: Earlier::default(),
            image: !options.write && options.out.is_some(),
            use_at_start: None,
            use_at_end: None,
            earlier_plans: Vec::new(),
        }
    }

    pub fn file_name(&self) -> String {
        match &self.session {
            Some(session) if plain_id(session) => format!("{}-{session}.json", self.tool),
            _ => match self.dispatch.as_deref().filter(|d| plain_id(d)) {
                Some(key) => format!("{}-remote-{key}.json", self.tool),
                None => format!("{}-pending-{}.json", self.tool, self.pid),
            },
        }
    }

    pub fn id(&self) -> String {
        format!(
            "{}-{}-{}",
            self.tool,
            self.pid,
            (self.started * 1000.0) as i64
        )
    }

    pub fn row_id(&self) -> Option<String> {
        let session = self.session.as_deref().filter(|s| plain_id(s))?;
        match self.tool.as_str() {
            "codex" => Some(format!("codex:{session}")),
            "agy" => Some(format!("agy:{session}")),
            "claude" => Some(session.to_string()),
            AgentCli::NAME => Some(format!("notchling:{session}")),
            _ => None,
        }
    }

    pub fn shown_account(&self) -> Option<&str> {
        self.account_label
            .as_deref()
            .or(self.account.as_deref())
            .filter(|a| !a.is_empty())
    }

    pub fn began(&self) -> f64 {
        self.last_started.unwrap_or(self.started)
    }

    pub fn on_plan_since(&self) -> f64 {
        let began = self.began();
        self.earlier_plans
            .last()
            .map_or(began, |left| left.ended.max(began))
    }

    pub(super) fn on_plan_until(&self, now: f64) -> f64 {
        let began = self.on_plan_since();
        self.ended.unwrap_or(match pid_alive(self.pid) {
            true => now.min(began + STALE_AFTER_SECS),
            false => began,
        })
    }

    pub(super) fn leave_plan(&mut self, account: Option<&str>, now: f64) {
        let (start, end) = (self.use_at_start.take(), self.use_at_end.take());
        let read = start.as_ref().map(|seen| seen.account.clone());
        let account = read.or_else(|| account.map(String::from));
        self.earlier_plans.push(PlanTime {
            account: account.unwrap_or_default(),
            began: self.on_plan_since(),
            ended: now,
            start,
            end,
        });
    }

    pub fn state(&self, now: f64, alive: &dyn Fn(u32) -> bool) -> State {
        if self.ended.is_some() {
            return State::Ended(self.outcome.unwrap_or(End::Ok));
        }
        if now - self.began() > STALE_AFTER_SECS || !alive(self.pid) {
            return State::Ended(End::Stopped);
        }
        State::Running
    }

    pub fn wrote(&self) -> bool {
        self.write || self.earlier.wrote
    }

    pub fn on_branch(&self, branch: &str) -> bool {
        self.branch.as_deref() == Some(branch) || self.earlier.branches.iter().any(|b| b == branch)
    }

    pub fn on_head(&self, head: &str) -> bool {
        self.head.as_deref() == Some(head) || self.earlier.heads.iter().any(|h| h == head)
    }

    pub fn writer_models(&self) -> impl Iterator<Item = &str> {
        self.model
            .as_deref()
            .filter(|_| self.write)
            .into_iter()
            .chain(self.earlier.models.iter().rev().map(String::as_str))
            .chain(
                self.review
                    .as_ref()
                    .and_then(|kept| kept.escalated_to.as_deref()),
            )
    }

    pub fn writer_unknown(&self) -> bool {
        self.earlier.unknown || (self.write && self.cut_short())
    }

    fn cut_short(&self) -> bool {
        self.ended.is_none() || self.timed_out || self.outcome == Some(End::Stopped)
    }

    pub fn also_on_branch(&mut self, branch: &str) {
        if !self.on_branch(branch) {
            keep(&mut self.earlier.branches, branch);
        }
    }

    fn set_model(&mut self, model: &str) {
        let old = self.model.replace(model.to_string());
        if let Some(old) = old.filter(|old| self.write && old != model) {
            keep(&mut self.earlier.models, &old);
        }
    }

    fn inherit(&mut self, old: &Delegation) {
        let mut before = old.clone();
        before.leave_plan(old.account.as_deref(), old.on_plan_until(self.started));
        self.earlier_plans = before.earlier_plans;
        let since = self.started - KEEP_SECS;
        self.earlier_plans
            .retain(|left| !left.account.is_empty() && left.ended >= since);
        self.earlier = old.earlier.clone();
        if old.write {
            self.earlier.wrote = true;
            let unnamed = old.model.as_deref().is_none_or(|m| m.trim().is_empty());
            self.earlier.unknown |= unnamed || old.cut_short();
        }
        for model in old.writer_models() {
            keep(&mut self.earlier.models, model);
        }
        if let Some(branch) = &old.branch {
            keep(&mut self.earlier.branches, branch);
        }
        if let Some(head) = &old.head {
            keep(&mut self.earlier.heads, head);
        }
    }
}

fn keep(list: &mut Vec<String>, value: &str) {
    if !value.trim().is_empty() && !list.iter().any(|kept| kept == value) {
        list.push(value.to_string());
    }
}

fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn describe(prompt: &str) -> String {
    let line = prompt
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.is_empty() {
        return "Delegated job".into();
    }
    if line.chars().count() <= DESCRIPTION_CHARS {
        return line.to_string();
    }
    let cut: String = line.chars().take(DESCRIPTION_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

pub fn write(dir: &Path, record: &Delegation) -> std::io::Result<()> {
    files::ensure_private_dir(dir).map_err(std::io::Error::other)?;
    let json = serde_json::to_vec_pretty(record).map_err(std::io::Error::other)?;
    files::write_private_no_follow(&dir.join(record.file_name()), &json)
        .map_err(std::io::Error::other)
}

fn read_one(path: &Path) -> Option<Delegation> {
    let data = std::fs::read(path).ok()?;
    serde_json::from_slice::<Delegation>(&data)
        .ok()
        .filter(|d| d.version <= Delegation::VERSION)
}

pub fn fold_followups(records: &[Delegation]) -> Vec<Cow<'_, Delegation>> {
    let mut roots: Vec<Cow<'_, Delegation>> = Vec::new();
    let mut by_session: HashMap<&str, usize> = HashMap::new();
    for r in records {
        let root = r
            .followup_of
            .as_deref()
            .and_then(|s| by_session.get(s))
            .copied();
        let Some(i) = root else {
            if let Some(session) = &r.session {
                by_session.insert(session, roots.len());
            }
            roots.push(Cow::Borrowed(r));
            continue;
        };
        let target = roots[i].to_mut();
        if r.session.is_some() {
            target.session = r.session.clone();
        }
        target.ended = r.ended;
        target.outcome = r.outcome;
        target.pid = r.pid;
        target.tried_accounts.clone_from(&r.tried_accounts);
        target.attempt_accounts.clone_from(&r.attempt_accounts);
        target.skipped_accounts.clone_from(&r.skipped_accounts);
        target.retried_on.clone_from(&r.retried_on);
        target.timed_out = r.timed_out;
        target.needs_checks = r.needs_checks;
        target.review.clone_from(&r.review);
        target.quiet_secs = r.quiet_secs;
        if r.model.is_some() {
            target.model = r.model.clone();
        }
        if r.effort.is_some() {
            target.effort = r.effort.clone();
        }
        target.followups += 1 + r.followups;
        target.last_started = Some(r.began());
        if r.account.is_some() {
            target.account = r.account.clone();
            target.account_label = r.account_label.clone();
        }
        if r.reason.is_some() {
            target.reason = r.reason.clone();
        }
        if !r.parent_cwd.is_empty() {
            target.parent_cwd = r.parent_cwd.clone();
        }
        if let Some(session) = &r.session {
            by_session.insert(session, i);
        }
    }
    roots
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Records {
    pub list: Vec<Delegation>,
    pub unread: bool,
}

pub fn read_checked(dir: &Path) -> Records {
    let mut found = Records::default();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            found.unread = e.kind() != std::io::ErrorKind::NotFound;
            return found;
        }
    };
    for entry in entries {
        let Ok(entry) = entry else {
            found.unread = true;
            continue;
        };
        if !entry.file_name().to_string_lossy().ends_with(".json") {
            continue;
        }
        match read_one(&entry.path()) {
            Some(record) => found.list.push(record),
            None => found.unread = true,
        }
    }
    found.list.sort_by(|a, b| {
        a.started
            .total_cmp(&b.started)
            .then_with(|| a.file_name().cmp(&b.file_name()))
    });
    found
}

pub fn read_all(dir: &Path) -> Vec<Delegation> {
    read_checked(dir).list
}

pub fn hidden_rows(records: &[Delegation]) -> Vec<String> {
    records.iter().filter_map(Delegation::row_id).collect()
}

pub const DROPPED_FILE: &str = "pruned-rows.txt";
pub const DROPPED_MAX: usize = 5_000;

pub fn dropped_rows(dir: &Path) -> Vec<String> {
    read_dropped(dir).unwrap_or_default()
}

fn read_dropped(dir: &Path) -> std::io::Result<Vec<String>> {
    let bytes = match std::fs::read(dir.join(DROPPED_FILE)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(String::from_utf8_lossy(&bytes)
        .lines()
        .filter(|line| line.split(':').all(plain_id))
        .map(str::to_owned)
        .collect())
}

fn remember_dropped(dir: &Path, rows: Vec<String>) -> std::io::Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let new: HashSet<&str> = rows.iter().map(String::as_str).collect();
    let mut all = read_dropped(dir)?;
    all.retain(|row| !new.contains(row.as_str()));
    all.extend(rows);
    let kept = all.split_off(all.len().saturating_sub(DROPPED_MAX));
    files::write_private_no_follow(&dir.join(DROPPED_FILE), kept.join("\n").as_bytes())
        .map_err(std::io::Error::other)
}

pub fn prune(dir: &Path, now: f64, alive: &dyn Fn(u32) -> bool) {
    let mut old = read_all(dir);
    old.retain(|r| now - r.began() > KEEP_SECS && r.state(now, alive) != State::Running);
    if remember_dropped(dir, hidden_rows(&old)).is_ok() {
        for record in old {
            let _ = std::fs::remove_file(dir.join(record.file_name()));
        }
    }
    prune_unreadable(dir, now);
}

fn prune_unreadable(dir: &Path, now: f64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().ends_with(".json") {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .is_some_and(|at| now - at.as_secs_f64() > KEEP_SECS);
        if old && read_one(&entry.path()).is_none() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(unix)]
pub fn pid_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 only checks that the process exists.
    let rc = unsafe { libc::kill(pid, 0) };
    rc == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
pub fn pid_alive(pid: u32) -> bool {
    pid != 0
}

pub struct Recorder {
    dir: PathBuf,
    record: Mutex<Delegation>,
}

impl Recorder {
    pub fn start(dir: &Path, mut record: Delegation, now: f64) -> Recorder {
        prune(dir, now, &pid_alive);
        let path = dir.join(record.file_name());
        match read_one(&path) {
            Some(old) => {
                if record.session.is_some()
                    && old.tool == record.tool
                    && old.session == record.session
                {
                    record.inherit(&old);
                    record.last_started = Some(record.started);
                    record.description = old.description;
                    record.started = old.started;
                    record.followups = old.followups + 1;
                }
            }
            None => {
                if record.session.is_some() && path.symlink_metadata().is_ok() {
                    record.earlier.wrote = true;
                    record.earlier.unknown = true;
                    record.branch = record.folder.as_deref().and_then(git_branch);
                }
            }
        }
        if record.write && record.branch.is_none() {
            record.branch = record.folder.as_deref().and_then(git_branch);
        }
        let recorder = Recorder {
            dir: dir.to_path_buf(),
            record: Mutex::new(record),
        };
        recorder.save(|_| {});
        recorder
    }

    pub(super) fn kept(&self) -> Delegation {
        let record = self.record.lock().unwrap_or_else(|e| e.into_inner());
        record.clone()
    }

    pub(super) fn save(&self, change: impl FnOnce(&mut Delegation)) {
        let mut record = self.record.lock().unwrap_or_else(|e| e.into_inner());
        let before = record.file_name();
        change(&mut record);
        let _ = write(&self.dir, &record);
        let after = record.file_name();
        if before != after {
            let _ = std::fs::remove_file(self.dir.join(before));
        }
    }

    pub fn session_known(&self, session: &str, model: Option<&str>, effort: Option<&str>) {
        if !plain_id(session) {
            return;
        }
        self.save(|r| {
            r.session = Some(session.to_string());
            if let Some(m) = model {
                r.set_model(m);
            }
            if let Some(e) = effort {
                r.effort = Some(e.to_string());
            }
        });
    }

    pub fn learned(&self, account: Option<&str>, model: Option<&str>, effort: Option<&str>) {
        self.save(|r| {
            if let Some(account) = account.filter(|a| !a.is_empty()) {
                r.account = Some(account.to_string());
            }
            if let Some(model) = model.filter(|m| !m.is_empty()) {
                r.set_model(model);
            }
            if let Some(effort) = effort.filter(|e| !e.is_empty()) {
                r.effort = Some(effort.to_string());
            }
        });
    }

    pub(super) fn drop_account(&self) {
        self.save(|r| (r.account, r.account_label) = (None, None));
    }

    pub(super) fn moves_to(&self, next: &super::options::Options) {
        self.save(|r| {
            r.tool = next.tool.raw().to_string();
            r.earlier.unknown |= r.write && r.model.is_none();
            match &next.model {
                Some(model) => r.set_model(model),
                None => r.model = None,
            }
            r.effort.clone_from(&next.effort);
            (r.session, r.account, r.account_label) = (None, None, None);
        });
    }

    pub fn stamp(&self, found: GitHead) {
        self.save(|r| {
            if let Some(old) = r.branch.take().filter(|b| found.branch.as_ref() != Some(b)) {
                keep(&mut r.earlier.branches, &old);
            }
            if let Some(old) = r.head.take().filter(|h| found.head.as_ref() != Some(h)) {
                keep(&mut r.earlier.heads, &old);
            }
            r.branch = found.branch;
            r.head = found.head;
        });
    }

    pub fn also_wrote(&self, model: Option<&str>) {
        self.save(|r| match model.filter(|m| !m.trim().is_empty()) {
            Some(model) => keep(&mut r.earlier.models, model),
            None => r.earlier.unknown = true,
        });
    }

    pub fn finish(&self, outcome: &Outcome, stopped: bool, now: f64) {
        let end = end_of(outcome, stopped);
        let unnamed = outcome.model.as_deref().is_none_or(|m| m.trim().is_empty());
        self.save(|r| {
            r.earlier.unknown |= r.write && unnamed;
            if let Some(session) = outcome.session.as_deref().filter(|s| plain_id(s)) {
                r.session = Some(session.to_string());
            }
            if let Some(model) = &outcome.model {
                r.set_model(model);
            }
            if outcome.effort.is_some() {
                r.effort = outcome.effort.clone();
            }
            r.tried_accounts.clone_from(&outcome.tried_accounts);
            r.attempt_accounts.clone_from(&outcome.attempt_accounts);
            r.skipped_accounts.clone_from(&outcome.skipped_accounts);
            r.retried_on.clone_from(&outcome.retried_on);
            r.timed_out = outcome.timed_out;
            r.quiet_secs = outcome.quiet_secs;
            if outcome.tool != super::options::Tool::Claude && outcome.account.is_some() {
                r.account.clone_from(&outcome.account);
            }
            r.image |= !r.write && !outcome.media.is_empty();
            r.needs_checks = end == End::Ok && outcome.needs_checks;
            r.review = outcome.review.as_ref().map(KeptReview::of);
            r.ended = Some(now);
            r.outcome = Some(end);
        });
    }
}

pub fn end_of(outcome: &Outcome, stopped: bool) -> End {
    if stopped {
        End::Stopped
    } else if outcome.error.is_some() || outcome.timed_out {
        End::Failed
    } else {
        End::Ok
    }
}

#[cfg(test)]
#[path = "record_tests.rs"]
mod tests;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitHead {
    pub branch: Option<String>,
    pub head: Option<String>,
}

pub fn git_head(folder: &str) -> GitHead {
    let run =
        |args: &[&str]| -> Option<String> { run_git(folder, args).filter(|text| !text.is_empty()) };
    let clean = run_git(folder, &["status", "--porcelain"]).is_some_and(|text| text.is_empty());
    GitHead {
        branch: git_branch(folder),
        head: clean.then(|| run(&["rev-parse", "HEAD"])).flatten(),
    }
}

pub fn git_branch(folder: &str) -> Option<String> {
    run_git(folder, &["symbolic-ref", "--quiet", "--short", "HEAD"]).filter(|text| !text.is_empty())
}

pub fn git_remotes(folder: &str) -> Vec<String> {
    run_git(
        folder,
        &["config", "--local", "--get-regexp", r"^remote\..*\.url$"],
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|line| line.split_once(' ').map(|(_, url)| url.trim().to_string()))
    .collect()
}

fn run_git(folder: &str, args: &[&str]) -> Option<String> {
    {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|out| out.status.success())?;
        Some(String::from_utf8(out.stdout).ok()?.trim().to_string())
    }
}
