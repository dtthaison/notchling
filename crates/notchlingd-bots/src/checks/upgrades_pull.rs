use crate::checks_lessons::off_error;
use crate::checks_mistakes::short_name;
use crate::checks_mistakes_build::{local_clone, no_clone, BASE, GIT_SECS};
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::{card_id, row_json};
use crate::delivery_ops::Projects;
use crate::delivery_propose::{refused, Proposer};
use crate::inbox_ops::{card_words, for_card, Responder, Why};
use notchling_engine::inbox::{
    Action, ActionId, Item, Kind, State as CardState, CHECKS_PULL_ID_PREFIX,
};
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::config::{sha256_hex, Loaded};
use notchling_work::checks::item_title;
use notchling_work::checks::ledger::Builder;
use notchling_work::checks::lessons::Off;
use notchling_work::checks::repo::repo_of;
use notchling_work::checks::setup_branch::{also_holds, at_work, open_pulls, pull_row, ready_on};
use notchling_work::checks::upgrades::{job, pullable, Job, JobState, Jobs, Row, ASK_MS};
use notchling_work::delivery::pull::{Failure, Opened};
use notchling_work::delivery::pull_tree::{TreeFile, TreePull, MAX_BYTES, MAX_FILES};
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, MutexGuard, Weak};

#[path = "upgrades_approval.rs"]
mod approval;

const NO_FILE: &str = "0000000000000000000000000000000000000000";

pub trait Pulls: Send + Sync {
    fn configuration(&self, clone: &Path, rev: &str) -> Result<Loaded, String>;
    fn changes(&self, clone: &Path, head: &str) -> Result<(String, Vec<TreeFile>), String>;
    fn open(&self, repo: &Repo, pull: &TreePull) -> Result<Opened, Failure>;
}

pub type MakeProposer = Arc<dyn Fn() -> Option<(Arc<dyn Proposer>, Projects)> + Send + Sync>;

pub struct BotPulls {
    pub make: MakeProposer,
}

impl Pulls for BotPulls {
    fn configuration(&self, clone: &Path, rev: &str) -> Result<Loaded, String> {
        approval::git_config(clone, rev)
    }

    fn changes(&self, clone: &Path, head: &str) -> Result<(String, Vec<TreeFile>), String> {
        git_changes(clone, head)
    }

    fn open(&self, repo: &Repo, pull: &TreePull) -> Result<Opened, Failure> {
        let (proposer, projects) = (self.make)().ok_or(Failure::Github("not_set_up"))?;
        let name = projects()
            .into_iter()
            .find(|(_, text)| Repo::parse(text).is_ok_and(|known| &known == repo))
            .map(|(name, _)| name)
            .ok_or(Failure::Github("no_bot_project"))?;
        proposer.open_tree(Some(&name), repo, pull)
    }
}

fn git_bytes(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    git_bytes_within(dir, args, std::time::Duration::from_secs(GIT_SECS))
}

fn git_bytes_within(
    dir: &Path,
    args: &[&str],
    limit: std::time::Duration,
) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let until = std::time::Instant::now() + limit;
    if limit.is_zero() {
        return Err(t::inbox::upgrade_pull_timeout().into());
    }
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| t::inbox::upgrade_pull_git().to_string())?;
    let mut stdout = child.stdout.take().ok_or_else(t::inbox::upgrade_pull_git)?;
    let (send, recv) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let read = stdout
            .by_ref()
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut out);
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        let _ = send.send(read.map(|_| out));
    });
    let status = loop {
        match child
            .try_wait()
            .map_err(|_| t::inbox::upgrade_pull_git().to_string())?
        {
            Some(status) => break status,
            None if std::time::Instant::now() >= until => {
                let _ = child.kill();
                let _ = child.try_wait();
                return Err(t::inbox::upgrade_pull_timeout().to_string());
            }
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    };
    let left = until.saturating_duration_since(std::time::Instant::now());
    let out = recv
        .recv_timeout(left)
        .map_err(|_| t::inbox::upgrade_pull_timeout().to_string())?
        .map_err(|_| t::inbox::upgrade_pull_git().to_string())?;
    if !status.success() {
        return Err(t::inbox::upgrade_pull_git().to_string());
    }
    if out.len() > MAX_BYTES {
        return Err(t::inbox::upgrade_pull_large().to_string());
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawChange {
    pub path: String,
    pub mode: String,
    pub blob: Option<String>,
}

pub fn parse_raw(raw: &[u8]) -> Result<Vec<RawChange>, String> {
    let text = std::str::from_utf8(raw).map_err(|_| t::inbox::upgrade_pull_path().to_string())?;
    let mut parts = text.split('\0').filter(|p| !p.is_empty());
    let mut out = Vec::new();
    while let Some(meta) = parts.next() {
        let fields: Vec<&str> = meta.trim_start_matches(':').split(' ').collect();
        let [old_mode, new_mode, _, new_sha, status] = fields.as_slice() else {
            return Err(t::inbox::upgrade_pull_git().to_string());
        };
        let path = parts
            .next()
            .ok_or_else(|| t::inbox::upgrade_pull_git().to_string())?;
        let deleted = status.starts_with('D') || *new_sha == NO_FILE;
        out.push(RawChange {
            path: path.to_string(),
            mode: if deleted { old_mode } else { new_mode }.to_string(),
            blob: (!deleted).then(|| new_sha.to_string()),
        });
    }
    Ok(out)
}

fn is_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn git_changes(clone: &Path, head: &str) -> Result<(String, Vec<TreeFile>), String> {
    if !is_sha(head) {
        return Err(t::inbox::upgrade_pull_target().to_string());
    }
    let base = git_bytes(clone, &["merge-base", head, BASE])?;
    let base = String::from_utf8_lossy(&base).trim().to_string();
    if !is_sha(&base) {
        return Err(t::inbox::upgrade_pull_git().to_string());
    }
    let raw = git_bytes(
        clone,
        &[
            "diff",
            "--raw",
            "-z",
            "--no-renames",
            "--no-abbrev",
            &base,
            head,
        ],
    )?;
    let changes = parse_raw(&raw)?;
    if changes.len() > MAX_FILES {
        return Err(t::inbox::upgrade_pull_large().to_string());
    }
    let mut files = Vec::with_capacity(changes.len());
    let mut total = 0usize;
    for change in changes {
        let bytes = match &change.blob {
            Some(blob) if is_sha(blob) => {
                let bytes = git_bytes(clone, &["cat-file", "blob", blob])?;
                total += bytes.len();
                if total > MAX_BYTES {
                    return Err(t::inbox::upgrade_pull_large().to_string());
                }
                Some(bytes)
            }
            Some(_) => return Err(t::inbox::upgrade_pull_target().to_string()),
            None => None,
        };
        files.push(TreeFile {
            path: change.path,
            mode: change.mode,
            bytes,
        });
    }
    Ok((base, files))
}

pub fn pull_card_id(project: &str, job: &str) -> String {
    let hash = sha256_hex(format!("{project}\u{1f}{job}\u{1f}pull").as_bytes());
    format!("{CHECKS_PULL_ID_PREFIX}{}", &hash[..16])
}

pub fn pull_card(job: &Job, project: &str, branch: &str, files: usize, now_ms: i64) -> Item {
    Item {
        id: pull_card_id(project, &job.id),
        kind: Kind::Notice,
        title: t::inbox::upgrade_pull_title(&job.id),
        detail: t::inbox::upgrade_pull_detail(branch, project, &files.to_string()),
        created_ms: now_ms,
        expires_ms: Some(now_ms + ASK_MS),
        actions: vec![
            Action {
                id: ActionId::Choice1,
                label: t::inbox::upgrade_pull_open().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Choice2,
                label: t::inbox::upgrade_not_now().to_string(),
                primary: false,
            },
        ],
        state: CardState::Open,
        ..Default::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    head: String,
    lines: Vec<String>,
    notes: Vec<String>,
}

struct PullAnswer {
    ops: Weak<ChecksOps>,
    root: String,
    job: String,
    shown: Shown,
    why: Why,
}

impl Responder for PullAnswer {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        let Some(ops) = self.ops.upgrade() else {
            return self.why.refuse(t::inbox::refused_stopping());
        };
        let Some(job) = job(&self.job) else {
            return self.why.refuse(t::inbox::refused_gone());
        };
        match action {
            ActionId::Choice1 => match ops.open_pull(&self.root, job, Some(&self.shown)) {
                Ok(_) => true,
                Err(error) => self.why.refuse(card_words(&error)),
            },
            ActionId::Choice2 => true,
            _ => false,
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

pub(crate) struct Unrecorded {
    root: String,
    job: &'static Job,
    head: String,
    sets: Vec<String>,
    after: Loaded,
    opened: Opened,
}

impl Unrecorded {
    fn record(&self, jobs: &Jobs, now_ms: i64) -> Result<Row, ApiError> {
        let (sets, url) = (self.sets.clone(), &self.opened.url);
        let pull = (self.opened.number, url.as_str());
        let holds = |row: &Row| row.builder.as_ref().and_then(|b| b.pull) == Some(pull.0);
        jobs.opened(&self.root, self.job, &self.head, pull, sets, now_ms)
            .ok()
            .or_else(|| jobs.get(&self.root, &self.job.id).filter(holds))
            .ok_or_else(|| ApiError::bad_request(t::inbox::upgrade_pull_unsaved(url)))
    }
}

pub(super) struct Opens<'a> {
    ops: &'a ChecksOps,
    root: &'a str,
}

impl Drop for Opens<'_> {
    fn drop(&mut self) {
        let mut opening = self.ops.opening();
        if let Some(at) = opening.iter().position(|root| root == self.root) {
            opening.remove(at);
        }
    }
}

struct Ready {
    repo: Repo,
    row: Row,
    branch: String,
    clone: std::path::PathBuf,
    pulls: Arc<dyn Pulls>,
    shown: Shown,
}

impl Ready {
    fn card(&self, job: &Job, root: &str, files: usize, now_ms: i64) -> Item {
        let mut item = pull_card(job, root, &self.branch, files, now_ms);
        let mut detail = vec![item.detail];
        if self.shown.lines.len() > 1 {
            item.title = t::inbox::upgrade_pull_setup_title(self.shown.lines.len() as u64);
            detail.extend(self.shown.lines.iter().cloned());
        }
        detail.extend(self.shown.notes.iter().cloned());
        item.detail = detail.join("\n");
        item
    }

    fn words(&self, job: &Job) -> (String, String) {
        let lines = &self.shown.lines;
        let (title, body) = match lines.len() {
            0 | 1 => (
                t::inbox::upgrade_pull_name(&job.id),
                t::inbox::upgrade_pull_body(&job.id, item_title(&job.item).unwrap_or(&job.item)),
            ),
            jobs => (
                t::inbox::upgrade_pull_setup_name(jobs as u64),
                format!(
                    "{}\n\n- {}",
                    t::inbox::upgrade_pull_setup_body(),
                    lines.join("\n- ")
                ),
            ),
        };
        let mut parts = vec![body];
        parts.extend(self.shown.notes.iter().cloned());
        (title, parts.join("\n\n"))
    }
}

fn job_line(row: &Row) -> String {
    t::inbox::checks_setup_line(&row.job, item_title(&row.item).unwrap_or(&row.item))
}

fn notes(rows: &[Row], row: &Row) -> Vec<String> {
    let open = open_pulls(rows, row).into_iter();
    let same = open.map(|(number, jobs)| {
        t::inbox::upgrade_pull_also_open(&number.to_string(), &jobs.join(", "))
    });
    also_holds(rows, row).into_iter().chain(same).collect()
}

fn tip_of(rows: &[Row], pressed: &'static Job) -> &'static Job {
    let row = rows.iter().find(|row| row.job == pressed.id);
    let tip = row.and_then(|row| job(&pull_row(rows, row).job));
    tip.unwrap_or(pressed)
}

fn open_already(rows: &[Row], jobs: [&Job; 2]) -> Option<Row> {
    let open = |row: &&Row| row.setup.is_some() && row.ready() && row.pull().is_some();
    let of = |job: &Job| rows.iter().filter(open).find(|row| row.job == job.id);
    jobs.into_iter().find_map(of).cloned()
}

impl ChecksOps {
    pub fn link_pulls(&self, pulls: Arc<dyn Pulls>) {
        let _ = self.upgrades.pulls.set(pulls);
    }

    pub(super) fn setup_ended(&self, root: &str, rows: &[Row], job: &Job) -> Result<(), ApiError> {
        let row = rows.iter().find(|row| row.job == job.id);
        let setup = row.and_then(|row| row.setup.clone());
        let Some(setup) = setup.or_else(|| self.waits_in(root, &job.id)) else {
            return Ok(());
        };
        let waiting = match &self.upgrades.setup_queue {
            Some(queue) => queue.waiting(Some(root)).map_err(ApiError::internal)?,
            None => Vec::new(),
        };
        let busy = waiting.iter().any(|row| row.consent_id == setup) || at_work(rows, root, &setup);
        match busy {
            true => Err(ApiError::bad_request(
                t::settings::checks_upgrades_setup_busy(),
            )),
            false => Ok(()),
        }
    }

    pub(crate) fn close_pull_cards(&self, root: &str, job: &str, but: Option<&str>) {
        let (Some(inbox), Ok(jobs)) = (self.gate.inbox.get(), self.upgrade_jobs()) else {
            return;
        };
        let rows = jobs.rows(Some(root));
        let setup = rows.iter().find(|r| r.job == job).map(|r| r.setup.clone());
        let setup = setup.flatten();
        let same = rows
            .iter()
            .filter(|r| setup.is_some() && r.setup == setup && r.job != job);
        let ids = same.map(|r| r.job.as_str()).chain([job]);
        for id in ids.filter(|id| but != Some(*id)) {
            inbox.withdraw(&pull_card_id(root, id));
        }
    }

    fn none_off(&self, root: &str, rows: &[Row], jobs: [&Job; 2]) -> Result<(), ApiError> {
        let offs = self.lesson_offs(root).map_err(ApiError::internal)?;
        let tip = rows.iter().find(|row| row.job == jobs[1].id);
        let carried = tip.map(|tip| ready_on(rows, tip)).unwrap_or_default();
        let carried = carried.iter().filter_map(|row| job(&row.job));
        let landed = |job: &&Job| {
            let mut rows = rows.iter().filter(|row| row.state == JobState::Landed);
            rows.any(|row| row.job == job.id)
        };
        for job in jobs.into_iter().chain(carried).filter(|job| !landed(job)) {
            let this = |off: &&Off| off.lesson == job.id && off.holds(job);
            if let Some(off) = offs.iter().find(this) {
                return Err(off_error(job, off));
            }
        }
        Ok(())
    }

    fn ready_for_pull(&self, root: &str, rows: &[Row], job: &Job) -> Result<Ready, ApiError> {
        let pulls = self
            .upgrades
            .pulls
            .get()
            .cloned()
            .ok_or_else(|| ApiError::internal(t::settings::checks_upgrades_no_pulls()))?;
        let row = rows
            .iter()
            .find(|row| row.job == job.id)
            .ok_or_else(|| ApiError::bad_request(t::settings::checks_upgrades_not_filled()))?;
        let head = pullable(row).map_err(ApiError::bad_request)?;
        let branch = row
            .builder
            .as_ref()
            .map(|b| b.branch.clone())
            .unwrap_or_default();
        let clone = local_clone(Path::new(root)).ok_or_else(|| {
            let words = t::inbox::refused_no_clone(short_name(root));
            for_card(ApiError::bad_request(no_clone(root)), words)
        })?;
        let repo = repo_of(Path::new(root))
            .and_then(|text| Repo::parse(&text).ok())
            .ok_or_else(|| ApiError::bad_request(t::settings::checks_upgrades_no_remote()))?;
        Ok(Ready {
            repo,
            row: row.clone(),
            branch,
            clone,
            pulls,
            shown: Shown {
                head,
                lines: ready_on(rows, row).into_iter().map(job_line).collect(),
                notes: notes(rows, row),
            },
        })
    }

    pub(crate) fn upgrades_pull(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.upgrades.pull";
        let root = crate::checks_upgrades::root_arg(args, op)?;
        let pressed = crate::checks_upgrades::job_arg(args, op)?;
        let rows = self.upgrade_jobs()?.rows(Some(&root));
        let job = tip_of(&rows, pressed);
        if let Some(row) = open_already(&rows, [pressed, job]) {
            return Ok(json!({"upgrade": row_json(&row)}));
        }
        self.setup_ended(&root, &rows, pressed)?;
        self.none_off(&root, &rows, [pressed, job])?;
        let ready = self.ready_for_pull(&root, &rows, job)?;
        let (_, files) = ready
            .pulls
            .changes(&ready.clone, &ready.shown.head)
            .map_err(ApiError::bad_request)?;
        if files.is_empty() {
            return Err(ApiError::bad_request(
                t::settings::checks_upgrades_no_changes(),
            ));
        }
        let item = ready.card(job, &root, files.len(), (self.clock)());
        let id = item.id.clone();
        self.close_pull_cards(&root, &job.id, Some(&job.id));
        if let Some(inbox) = self.gate.inbox.get() {
            let kept = inbox.own_item(&id);
            if kept.is_some_and(|card| card.state != CardState::Open) {
                inbox.remove(&id);
            }
            inbox.raise(
                item,
                Some(Arc::new(PullAnswer {
                    ops: self.me.clone(),
                    root: root.clone(),
                    job: job.id.clone(),
                    shown: ready.shown.clone(),
                    why: Why::default(),
                })),
            );
        }
        Ok(json!({"upgrade": row_json(&ready.row), "card": id, "files": files.len()}))
    }

    fn unrecorded(&self) -> MutexGuard<'_, Vec<Unrecorded>> {
        self.upgrades
            .unrecorded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn opening(&self) -> MutexGuard<'_, Vec<String>> {
        let opening = self.upgrades.opening.lock();
        opening.unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn under_way(&self, root: &str, job: &str) -> bool {
        let starting = card_id(root, job);
        let opens = |held: &String| *held == root || *held == starting;
        let opening = self.opening().iter().any(opens);
        opening || self.unrecorded().iter().any(|pull| pull.root == root)
    }

    pub(super) fn opens<'a>(&'a self, root: &'a str) -> Opens<'a> {
        self.opening().push(root.to_string());
        Opens { ops: self, root }
    }

    pub(crate) fn pull_of(&self, rows: &[Row], row: &Row) -> Option<u64> {
        if row.pull().is_some() {
            return row.pull();
        }
        let kept = self.unrecorded();
        let mut kept = kept.iter().filter(|pull| pull.root == row.project);
        let holds = |pull: &&Unrecorded| {
            let of_pull = |r: &&Row| {
                let branch = r.builder.as_ref().map(|b| b.branch.as_str());
                r.job == pull.job.id && branch == Some(pull.opened.branch.as_str())
            };
            let tip = rows.iter().find(of_pull);
            tip.is_some_and(|tip| ready_on(rows, tip).iter().any(|r| r.job == row.job))
        };
        kept.find(holds).map(|pull| pull.opened.number)
    }

    fn record_again(&self, root: &str, job: &Job) -> Result<Option<Row>, ApiError> {
        let jobs = self.upgrade_jobs()?;
        let built = jobs.get(root, &job.id).and_then(|row| row.builder);
        let mut kept = self.unrecorded();
        let Some(at) = kept.iter().position(|pull| {
            let same_branch = |b: &Builder| b.branch == pull.opened.branch;
            pull.root == root && pull.job.id == job.id && built.as_ref().is_none_or(same_branch)
        }) else {
            return Ok(None);
        };
        let row = kept[at].record(jobs, (self.clock)())?;
        let pull = kept.remove(at);
        drop(kept);
        self.ask_changed_sets(&row, pull.after);
        Ok(Some(row))
    }

    pub(crate) fn open_pull(
        &self,
        root: &str,
        pressed: &'static Job,
        shown: Option<&Shown>,
    ) -> Result<Row, ApiError> {
        let _opens = self.opens(root);
        let rows = self.upgrade_jobs()?.rows(Some(root));
        let job = tip_of(&rows, pressed);
        let of_pressed = |row: Row| {
            let own = self.upgrade_jobs().ok()?.get(root, &pressed.id)?;
            (own.pull() == row.pull()).then_some(own)
        };
        for unrecorded in [job, pressed] {
            if let Some(row) = self.record_again(root, unrecorded)? {
                return Ok(of_pressed(row.clone()).unwrap_or(row));
            }
        }
        if let Some(row) = open_already(&rows, [pressed, job]) {
            return Ok(row);
        }
        self.setup_ended(root, &rows, pressed)?;
        self.none_off(root, &rows, [pressed, job])?;
        let ready = self.ready_for_pull(root, &rows, job)?;
        if ready.row.setup.is_some() && shown.is_some_and(|shown| *shown != ready.shown) {
            let words = t::inbox::refused_setup_changed();
            return Err(for_card(ApiError::bad_request(words), words));
        }
        let (parent, files) = ready
            .pulls
            .changes(&ready.clone, &ready.shown.head)
            .map_err(ApiError::bad_request)?;
        let config = |rev: &str| {
            ready
                .pulls
                .configuration(&ready.clone, rev)
                .map_err(ApiError::bad_request)
        };
        let after = config(&ready.shown.head)?;
        let names = approval::changed(&config(&parent)?, &after).map_err(ApiError::bad_request)?;
        let (title, mut body) = ready.words(job);
        if !names.is_empty() {
            body.push_str("\n\n");
            body.push_str(&t::inbox::upgrade_pull_sets(&names.join(", ")));
        }
        let opened = ready
            .pulls
            .open(
                &ready.repo,
                &TreePull {
                    branch: &ready.branch,
                    parent: &parent,
                    title: &title,
                    body: &body,
                    files: &files,
                },
            )
            .map_err(|failure| match failure {
                Failure::Unchanged => {
                    ApiError::bad_request(t::settings::checks_upgrades_no_changes())
                }
                other => refused(&other),
            })?;
        let pull = Unrecorded {
            root: root.to_string(),
            job,
            head: ready.shown.head,
            sets: names,
            after,
            opened,
        };
        match pull.record(self.upgrade_jobs()?, (self.clock)()) {
            Ok(row) => {
                self.ask_changed_sets(&row, pull.after);
                Ok(of_pressed(row.clone()).unwrap_or(row))
            }
            Err(error) => {
                self.unrecorded().push(pull);
                Err(error)
            }
        }
    }
}

#[cfg(test)]
#[path = "upgrades_pull_tests.rs"]
mod tests;
