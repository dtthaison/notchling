use crate::checks_mistakes::short_name;
use crate::checks_mistakes_build::{local_clone, no_clone, BASE, GIT_SECS};
use crate::checks_ops::ChecksOps;
use crate::checks_upgrades::row_json;
use crate::delivery_ops::Projects;
use crate::delivery_propose::{refused, Proposer};
use crate::inbox_ops::{card_words, for_card, Responder, Why};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State as CardState};
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::config::{sha256_hex, Loaded};
use notchling_work::checks::item_title;
use notchling_work::checks::ledger::Builder;
use notchling_work::checks::repo::repo_of;
use notchling_work::checks::upgrades::{job, pullable, Job, Jobs, Row, ASK_MS};
use notchling_work::delivery::pull::{Failure, Opened};
use notchling_work::delivery::pull_tree::{TreeFile, TreePull, MAX_BYTES, MAX_FILES};
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, MutexGuard, Weak};

#[path = "upgrades_approval.rs"]
mod approval;

pub const PULL_PREFIX: &str = "checks-upgrade-pull:";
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
    format!("{PULL_PREFIX}{}", &hash[..16])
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

struct PullAnswer {
    ops: Weak<ChecksOps>,
    root: String,
    job: String,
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
            ActionId::Choice1 => match ops.open_pull(&self.root, job) {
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

struct Ready {
    repo: Repo,
    row: Row,
    head: String,
    branch: String,
    clone: std::path::PathBuf,
    pulls: Arc<dyn Pulls>,
}

impl ChecksOps {
    pub fn link_pulls(&self, pulls: Arc<dyn Pulls>) {
        let _ = self.upgrades.pulls.set(pulls);
    }

    fn ready_for_pull(&self, root: &str, job: &Job) -> Result<Ready, ApiError> {
        let pulls = self
            .upgrades
            .pulls
            .get()
            .cloned()
            .ok_or_else(|| ApiError::internal(t::settings::checks_upgrades_no_pulls()))?;
        let row = self
            .upgrade_jobs()?
            .get(root, &job.id)
            .ok_or_else(|| ApiError::bad_request(t::settings::checks_upgrades_not_filled()))?;
        let head = pullable(&row).map_err(ApiError::bad_request)?;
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
            row,
            head,
            branch,
            clone,
            pulls,
        })
    }

    pub(crate) fn upgrades_pull(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.upgrades.pull";
        let root = crate::checks_upgrades::root_arg(args, op)?;
        let job = crate::checks_upgrades::job_arg(args, op)?;
        let ready = self.ready_for_pull(&root, job)?;
        let (_, files) = ready
            .pulls
            .changes(&ready.clone, &ready.head)
            .map_err(ApiError::bad_request)?;
        if files.is_empty() {
            return Err(ApiError::bad_request(
                t::settings::checks_upgrades_no_changes(),
            ));
        }
        let item = pull_card(job, &root, &ready.branch, files.len(), (self.clock)());
        let id = item.id.clone();
        if let Some(inbox) = self.gate.inbox.get() {
            inbox.raise(
                item,
                Some(Arc::new(PullAnswer {
                    ops: self.me.clone(),
                    root: root.clone(),
                    job: job.id.clone(),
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

    pub(crate) fn open_pull(&self, root: &str, job: &'static Job) -> Result<Row, ApiError> {
        if let Some(row) = self.record_again(root, job)? {
            return Ok(row);
        }
        let ready = self.ready_for_pull(root, job)?;
        let (parent, files) = ready
            .pulls
            .changes(&ready.clone, &ready.head)
            .map_err(ApiError::bad_request)?;
        let title = t::inbox::upgrade_pull_name(&job.id);
        let config = |rev: &str| {
            ready
                .pulls
                .configuration(&ready.clone, rev)
                .map_err(ApiError::bad_request)
        };
        let after = config(&ready.head)?;
        let names = approval::changed(&config(&parent)?, &after).map_err(ApiError::bad_request)?;
        let mut body =
            t::inbox::upgrade_pull_body(&job.id, item_title(&job.item).unwrap_or(&job.item));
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
            head: ready.head,
            sets: names,
            after,
            opened,
        };
        match pull.record(self.upgrade_jobs()?, (self.clock)()) {
            Ok(row) => {
                self.ask_changed_sets(&row, pull.after);
                Ok(row)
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
