use crate::checks_asks::setup_queue::{QueuedJob, SetupQueue};
use crate::checks_mistakes::short_name;
use crate::checks_mistakes_build::{
    delegate_args_for, folder_for, local_clone, no_clone, Worktrees, BASE,
};
use crate::checks_ops::{project_path, ChecksOps};
use crate::inbox_ops::{card_words, for_card, Responder, Why};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State as CardState};
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::item_title;
use notchling_work::checks::ledger::{BuildState, Builder};
use notchling_work::checks::model::Scorecard;
use notchling_work::checks::repo::repo_of;
use notchling_work::checks::reviewer::overlay;
use notchling_work::checks::upgrades::{
    branch_for, brief, fits, fitting, item_state, job, job_json, packages_for, startable, Job,
    JobState, Jobs, NotStarted, Outcome, Row, Unread, ASK_MS,
};
use notchling_work::checks::{scan, scan_dir, scan_with, NoSpawn};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

#[path = "upgrades_pull.rs"]
pub mod pull;

#[path = "upgrades_judge.rs"]
pub(crate) mod judge;

pub const CARD_PREFIX: &str = "checks-upgrade:";
pub const BRIEFS: &str = "checks/upgrade-briefs";

#[derive(Default)]
pub struct Upgrades {
    pub(crate) jobs: Option<Arc<Jobs>>,
    pub(crate) setup_queue: Option<Arc<SetupQueue>>,
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) asks: std::sync::OnceLock<Weak<crate::checks_asks::ChecksAsks>>,
    pub(crate) consent: std::sync::OnceLock<Weak<crate::consent_ops::ConsentOps>>,
    pub(crate) pulls: std::sync::OnceLock<Arc<dyn pull::Pulls>>,
    pub(crate) unsaved: std::sync::Mutex<Vec<judge::Ended>>,
    pub(crate) unrecorded: std::sync::Mutex<Vec<pull::Unrecorded>>,
}

impl Upgrades {
    pub fn new(data_dir: Option<&Path>) -> Upgrades {
        Upgrades {
            jobs: data_dir.map(|d| Arc::new(Jobs::new(d))),
            setup_queue: data_dir.map(|d| Arc::new(SetupQueue::new(d))),
            data_dir: data_dir.map(Path::to_path_buf),
            asks: std::sync::OnceLock::new(),
            consent: std::sync::OnceLock::new(),
            pulls: std::sync::OnceLock::new(),
            unsaved: std::sync::Mutex::default(),
            unrecorded: std::sync::Mutex::default(),
        }
    }
}

pub(crate) enum NoStart {
    Later {
        error: String,
        leftover: Option<String>,
    },
    Never(ApiError),
}

impl NoStart {
    fn worded(self, words: impl Into<String>) -> NoStart {
        match self {
            NoStart::Never(error) => NoStart::Never(for_card(error, words)),
            later => later,
        }
    }
}

impl From<NoStart> for ApiError {
    fn from(no: NoStart) -> ApiError {
        match no {
            NoStart::Later { error, .. } => ApiError::internal(error),
            NoStart::Never(error) => error,
        }
    }
}

pub(crate) fn job_taken(row: &Row, now_ms: i64) -> bool {
    matches!(
        row.state,
        JobState::Running | JobState::Filled | JobState::Landed
    ) || (row.state == JobState::Asked && now_ms - row.updated_ms < ASK_MS)
        || row.to_judge()
}

pub fn card_id(project: &str, job: &str) -> String {
    let hash = sha256_hex(format!("{project}\u{1f}{job}").as_bytes());
    format!("{CARD_PREFIX}{}", &hash[..16])
}

pub fn card_item(job: &Job, project: &str, now_ms: i64) -> Item {
    Item {
        id: card_id(project, &job.id),
        kind: Kind::Notice,
        title: t::inbox::upgrade_title(&job.id),
        detail: t::inbox::upgrade_detail(
            item_title(&job.item).unwrap_or(&job.item),
            project,
            &job.size,
        ),
        created_ms: now_ms,
        expires_ms: Some(now_ms + ASK_MS),
        actions: vec![
            Action {
                id: ActionId::Choice1,
                label: t::inbox::upgrade_start().to_string(),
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

pub fn note_landed(
    data_dir: &Path,
    project: &str,
    members: &[(u64, String)],
    now_ms: i64,
) -> Vec<Row> {
    let same = |row: &str| row == project || repo_of(Path::new(row)).as_deref() == Some(project);
    Jobs::new(data_dir)
        .landed(&same, members, now_ms)
        .unwrap_or_default()
}

pub fn row_json(row: &Row) -> Value {
    json!({
        "project": row.project,
        "job": row.job,
        "item": row.item,
        "state": row.state.as_str(),
        "before": row.before,
        "after": row.after,
        "card": row.card,
        "builder": row.builder,
        "error": row.error,
        "pullUrl": row.pull_url,
        "updatedMs": row.updated_ms,
    })
}

struct CardAnswer {
    ops: Weak<ChecksOps>,
    root: String,
    job: String,
    why: Why,
}

impl Responder for CardAnswer {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        let Some(ops) = self.ops.upgrade() else {
            return self.why.refuse(t::inbox::refused_stopping());
        };
        let Some(job) = job(&self.job) else {
            return self.why.refuse(t::inbox::refused_gone());
        };
        let done = match action {
            ActionId::Choice1 => ops.start_job(&self.root, job, None).map(drop),
            ActionId::Choice2 => ops.dismiss_job(&self.root, job),
            _ => return false,
        };
        match done {
            Ok(()) => true,
            Err(error) => self.why.refuse(card_words(&error)),
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim())),
        Some(_) => Err(ApiError::bad_request(format!("{key} is a string"))),
    }
}

pub(crate) fn job_arg(args: &Value, op: &str) -> Result<&'static Job, ApiError> {
    let id = text_arg(args, "job")?
        .ok_or_else(|| ApiError::bad_request(t::settings::checks_upgrades_needs_job(op)))?;
    job(id).ok_or_else(|| ApiError::bad_request(t::settings::checks_upgrades_unknown(id)))
}

pub(crate) fn root_arg(args: &Value, op: &str) -> Result<String, ApiError> {
    project_path(args)?
        .map(|p| p.display().to_string())
        .ok_or_else(|| {
            ApiError::bad_request(format!(
                "{op} takes {{\"path\": an absolute project folder}}"
            ))
        })
}

pub fn project_key(root: &str) -> String {
    sha256_hex(root.as_bytes())[..8].to_string()
}

pub fn committed(
    worktrees: &dyn Worktrees,
    project: &str,
    folder: &Path,
    base: Option<String>,
    code: i32,
    err: &str,
) -> Outcome {
    let head = worktrees.head_in_place(Path::new(project), folder);
    let refused = |head: Option<String>, error: &str| Outcome {
        code,
        head,
        error: Some(error.to_string()),
        after: None,
        unread: None,
    };
    let unread = |head: Option<String>, why: &str| Outcome {
        unread: Some(Unread { base: base.clone() }),
        ..refused(head, &t::settings::checks_upgrades_unread(why))
    };
    if code != 0 {
        let last = err.lines().last().map(|l| l.chars().take(300).collect());
        return Outcome {
            code,
            head,
            error: last,
            after: None,
            unread: None,
        };
    }
    if head.is_none() && folder.is_dir() {
        return unread(head, "git rev-parse HEAD failed");
    }
    let Some(sha) = head.clone().filter(|h| base.as_ref() != Some(h)) else {
        return refused(head, t::settings::checks_upgrades_no_commit());
    };
    match worktrees.changed(folder) {
        Err(why) => return unread(head, &why),
        Ok(true) => return refused(head, t::settings::checks_upgrades_dirty()),
        Ok(false) => {}
    }
    let Some(tree) = worktrees.tree(folder, &sha) else {
        return refused(head, t::settings::checks_upgrades_no_commit());
    };
    let after = scan(project, tree.as_ref(), &NoSpawn);
    if let Some(why) = tree.failed() {
        return unread(head, &why);
    }
    Outcome {
        code,
        head,
        error: None,
        after: Some(after),
        unread: None,
    }
}

fn clear_attempt(trees: &dyn Worktrees, clone: &Path, old: &Builder) {
    let folder = Path::new(&old.folder);
    if !trees.holds_work(clone, &old.branch, folder) {
        let _ = trees.remove(clone, &old.branch, folder);
    }
}

fn save_brief(data_dir: &Path, project: &str, job: &Job, text: &str) -> Result<PathBuf, String> {
    let dir = data_dir.join(BRIEFS);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = card_id(project, &job.id).replace(':', "-");
    let path = dir.join(format!("{name}.md"));
    let tmp = path.with_extension("md.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

impl ChecksOps {
    pub(crate) fn upgrade_jobs(&self) -> Result<&Arc<Jobs>, ApiError> {
        self.upgrades
            .jobs
            .as_ref()
            .ok_or_else(|| ApiError::internal(t::settings::checks_upgrades_no_data()))
    }

    pub(crate) fn base_card(&self, root: &Path) -> Result<Scorecard, String> {
        let trees = self
            .mistakes
            .launcher
            .as_ref()
            .and_then(|l| l.worktrees.get().cloned());
        let project = root.display().to_string();
        let inputs = self.scan_inputs(root);
        let Some(files) = trees
            .zip(local_clone(root))
            .and_then(|(trees, clone)| trees.tree(&clone, BASE))
        else {
            return Ok(overlay(&scan_dir(root), &inputs));
        };
        let card = scan_with(&project, files.as_ref(), &NoSpawn, &inputs);
        match files.failed() {
            Some(why) => Err(t::settings::checks_read_failed(&why)),
            None => Ok(card),
        }
    }

    fn waiting_rows(&self, store: &Jobs, project: Option<&str>) -> Result<Vec<Value>, ApiError> {
        let Some(queue) = &self.upgrades.setup_queue else {
            return Ok(Vec::new());
        };
        let rows = queue.waiting(project).map_err(ApiError::internal)?;
        Ok(rows
            .into_iter()
            .filter(|r| {
                !store
                    .get(&r.project, &r.job)
                    .is_some_and(|job| job.state == JobState::Running)
            })
            .map(|r| {
                let mut out = json!({
                    "project": r.project,
                    "job": r.job,
                    "item": job(&r.job).map(|j| j.item.as_str()),
                    "rev": r.rev,
                    "briefHash": r.brief_hash,
                    "consentId": r.consent_id,
                    "queuedMs": r.queued_ms,
                    "state": "waiting",
                });
                if !self.acting_on() {
                    out["waitsFor"] = json!("sessions");
                }
                if let Some(why) = r.error {
                    out["error"] = json!(why);
                }
                out
            })
            .collect())
    }

    fn with_setups(&self, mut reply: Value, project: Option<&str>) -> Result<Value, ApiError> {
        let setups = self.setups(project).map_err(ApiError::internal)?;
        if !setups.is_empty() {
            reply["setups"] = setups.iter().map(|setup| setup.json()).collect();
        }
        Ok(reply)
    }

    pub(crate) fn upgrades_list(&self, args: &Value) -> Result<Value, ApiError> {
        let store = self.upgrade_jobs()?;
        let Some(root) = project_path(args)? else {
            let runs: Vec<Value> = store.rows(None).iter().map(row_json).collect();
            let waiting = self.waiting_rows(store, None)?;
            return self.with_setups(json!({"runs": runs, "waiting": waiting}), None);
        };
        let project = root.display().to_string();
        let _ = store.expire_asked((self.clock)());
        let card = self.base_card(&root).map_err(ApiError::internal)?;
        let fit: Vec<Value> = fitting(&card)
            .into_iter()
            .map(|job| {
                let mut out = job_json(job);
                out["itemState"] = json!(item_state(job, &card));
                out["packages"] = json!(packages_for(job, &card));
                out
            })
            .collect();
        let runs: Vec<Value> = store.rows(Some(&project)).iter().map(row_json).collect();
        let waiting = self.waiting_rows(store, Some(&project))?;
        let reply = json!({"project": project, "jobs": fit, "runs": runs, "waiting": waiting});
        self.with_setups(reply, Some(&project))
    }

    pub(crate) fn upgrades_start(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.upgrades.start";
        let root = root_arg(args, op)?;
        let job = job_arg(args, op)?;
        let card = self
            .base_card(Path::new(&root))
            .map_err(ApiError::internal)?;
        let before = item_state(job, &card);
        if !fits(job, &card) {
            return Err(ApiError::bad_request(t::settings::checks_upgrades_no_fit(
                &job.id,
            )));
        }
        let now = (self.clock)();
        let _ = self.upgrade_jobs()?.expire_asked(now);
        let row = self
            .upgrade_jobs()?
            .ask(&root, job, before, now)
            .map_err(ApiError::bad_request)?;
        let item = card_item(job, &root, now);
        let id = item.id.clone();
        if let Some(inbox) = self.gate.inbox.get() {
            inbox.raise(
                item,
                Some(Arc::new(CardAnswer {
                    ops: self.me.clone(),
                    root: root.clone(),
                    job: job.id.clone(),
                    why: Why::default(),
                })),
            );
        }
        let row = self
            .upgrade_jobs()?
            .set_card(&root, job, &id)
            .unwrap_or(row);
        Ok(json!({"upgrade": row_json(&row), "card": id}))
    }

    pub(crate) fn upgrades_answer(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.upgrades.answer";
        let root = root_arg(args, op)?;
        let job = job_arg(args, op)?;
        let answer = text_arg(args, "answer")?.unwrap_or("");
        let row = match answer {
            "start" => self.start_job(&root, job, text_arg(args, "tool")?)?,
            "not_now" | "not-now" => self.decline_job(&root, job)?,
            "open" => self.open_pull(&root, job)?,
            _ => return Err(ApiError::bad_request(t::settings::checks_upgrades_answer())),
        };
        if let Some(inbox) = self.gate.inbox.get() {
            inbox.withdraw(&card_id(&root, &job.id));
            if answer == "open" {
                inbox.withdraw(&pull::pull_card_id(&root, &job.id));
            }
        }
        Ok(json!({"upgrade": row_json(&row)}))
    }

    pub(crate) fn decline_job(&self, root: &str, job: &'static Job) -> Result<Row, ApiError> {
        let jobs = self.upgrades.jobs.as_ref();
        let unread = jobs
            .and_then(|jobs| jobs.get(root, &job.id))
            .is_some_and(|row| row.to_judge());
        let waited = match &self.upgrades.setup_queue {
            Some(queue) => queue.take(root, &job.id).map_err(ApiError::internal)?,
            None => None,
        };
        let declined = self.upgrade_jobs()?.decline(root, job, (self.clock)());
        if let Some(waited) = &waited {
            self.claim_for_setup(waited);
        }
        let row = declined.map_err(ApiError::bad_request)?;
        if waited.is_some() || unread {
            self.note_job_setup(root, &job.id);
        }
        let trees = self
            .mistakes
            .launcher
            .as_ref()
            .and_then(|l| l.worktrees.get().cloned());
        let made = row
            .builder
            .as_ref()
            .zip(trees)
            .zip(local_clone(Path::new(root)));
        if let Some(((builder, trees), clone)) = made {
            clear_attempt(trees.as_ref(), &clone, builder);
        }
        Ok(row)
    }

    fn dismiss_job(&self, root: &str, job: &'static Job) -> Result<(), ApiError> {
        let kept = self
            .upgrade_jobs()
            .ok()
            .and_then(|jobs| jobs.get(root, &job.id));
        let words = match kept.map(|row| row.state) {
            Some(JobState::Filled | JobState::Landed) => return Ok(()),
            Some(JobState::Running) => t::inbox::refused_building(),
            _ => t::inbox::refused_not_saved(),
        };
        let declined = self.decline_job(root, job).map(drop);
        declined.map_err(|error| for_card(error, words))
    }

    fn left_queue(&self, root: &str, job: &str) -> bool {
        self.upgrades
            .setup_queue
            .as_ref()
            .and_then(|queue| queue.queued_jobs(root).ok())
            .is_some_and(|waiting| !waiting.contains(job))
    }

    pub(crate) fn start_job(
        &self,
        root: &str,
        job: &'static Job,
        tool: Option<&str>,
    ) -> Result<Row, ApiError> {
        Ok(self.begin_job(root, job, tool, None)?)
    }

    pub(crate) fn begin_job(
        &self,
        root: &str,
        job: &'static Job,
        tool: Option<&str>,
        queued: Option<&QueuedJob>,
    ) -> Result<Row, NoStart> {
        let missing = |what: &str| NoStart::Later {
            error: what.to_string(),
            leftover: None,
        };
        let (Some(store), Some(data_dir)) =
            (self.upgrades.jobs.clone(), self.upgrades.data_dir.clone())
        else {
            return Err(missing(t::settings::checks_upgrades_no_data()));
        };
        let Some(launcher) = self.mistakes.launcher.clone() else {
            return Err(missing(t::settings::checks_upgrades_no_builder()));
        };
        let now = (self.clock)();
        let _ = store.expire_asked(now);
        let refuse = |error: String| {
            let _ = store.refuse(root, job, &error, now);
            NoStart::Never(ApiError::bad_request(error))
        };
        let later = |error: String, leftover: Option<String>| match queued {
            Some(_) => NoStart::Later { error, leftover },
            None => refuse(error),
        };
        let previous = match store.read(Some(root)) {
            Ok(rows) => rows.into_iter().find(|row| row.job == job.id),
            Err(why) if queued.is_some() => return Err(later(why, None)),
            Err(_) => None,
        };
        if let Some(previous) = &previous {
            startable(previous).map_err(|e| NoStart::Never(ApiError::bad_request(e)))?;
        }
        let (Some(runner), Some(worktrees)) = (
            launcher.runner.get().cloned(),
            launcher.worktrees.get().cloned(),
        ) else {
            return Err(later(
                t::settings::checks_upgrades_no_delegate().to_string(),
                None,
            ));
        };
        let name = short_name(root);
        let clone = local_clone(Path::new(root))
            .ok_or_else(|| refuse(no_clone(root)).worded(t::inbox::refused_no_clone(name)))?;
        let pick = launcher.pick_with_room(tool).map_err(|why| {
            let stopped = match launcher.turned_off() {
                true => refuse(why),
                false => later(why, None),
            };
            stopped.worded(t::inbox::refused_no_tool())
        })?;
        let old = previous.as_ref().and_then(|r| r.builder.as_ref());
        if let Some(old) = old {
            clear_attempt(worktrees.as_ref(), &clone, old);
        }
        let place =
            |branch: &str| folder_for(&data_dir, &format!("{}-{branch}", project_key(root)));
        let leftover = queued
            .and_then(|q| q.leftover.as_deref())
            .filter(|left| old.is_none_or(|b| b.branch != *left));
        if let Some(left) = leftover {
            worktrees
                .undo_add(&clone, left, &place(left))
                .map_err(|e| {
                    later(format!("git worktree remove {left} failed: {e}"), None)
                        .worded(t::inbox::refused_worktree(name))
                })?;
        }
        let mut branch = branch_for(&job.id);
        if old.is_some() || place(&branch).exists() || worktrees.branch_exists(&clone, &branch) {
            branch = format!("{branch}-{now}");
        }
        let folder = place(&branch);
        if let (Some(_), Some(queue)) = (queued, &self.upgrades.setup_queue) {
            queue
                .set_branch(root, &job.id, &branch)
                .map_err(|e| later(e, None).worded(t::inbox::refused_not_saved()))?;
        }
        if let Some(parent) = folder.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        worktrees.add(&clone, &branch, &folder, BASE).map_err(|e| {
            let stopped = match e.no_base {
                true => refuse(e.why),
                false => later(e.why, e.left.then(|| branch.clone())),
            };
            stopped.worded(t::inbox::refused_worktree(name))
        })?;
        let base = worktrees.head(&folder);
        let card = overlay(&scan_dir(&folder), &self.scan_inputs(Path::new(root)));
        let before = item_state(job, &card);
        if !fits(job, &card) {
            let _ = worktrees.discard(&clone, &branch, &folder);
            return Err(refuse(t::settings::checks_upgrades_on_base(
                item_title(&job.item).unwrap_or(&job.item),
            )));
        }
        let map = crate::checks_mistakes::map_of(root);
        let text = brief(job, root, &packages_for(job, &card), map.as_deref());
        if let Some(queued) = queued {
            if sha256_hex(text.as_bytes()) != queued.brief_hash {
                let _ = worktrees.discard(&clone, &branch, &folder);
                return Err(refuse(
                    "the job brief changed since the card was shown".to_string(),
                ));
            }
        }
        let undo = || {
            let gone = worktrees.discard(&clone, &branch, &folder);
            gone.is_err().then(|| branch.clone())
        };
        if queued.is_some() && self.left_queue(root, &job.id) {
            undo();
            let error = ApiError::bad_request(t::settings::checks_upgrades_put_off());
            return Err(NoStart::Never(error));
        }
        let saved = save_brief(&data_dir, root, job, &text)
            .map_err(|e| later(e, undo()).worded(t::inbox::refused_brief()))?;
        let marks = judge::marks(&folder);
        let put_off = |row: &Row| {
            let since = previous.as_ref() != Some(row);
            row.state == JobState::Declined && since
        };
        let row = store
            .start_with(root, job, before, now, put_off, |_| Builder {
                tool: pick.0.clone(),
                folder: folder.display().to_string(),
                branch: branch.clone(),
                started_ms: now,
                state: BuildState::Running,
                model: Some(pick.1.clone()),
                code: None,
                error: None,
                head: None,
                pull: None,
            })
            .map_err(|e| match (undo(), e) {
                (left, NotStarted::Store(why)) => {
                    later(why, left).worded(t::inbox::refused_not_saved())
                }
                (_, NotStarted::Refused(why)) => NoStart::Never(ApiError::bad_request(why)),
            })?;
        if let Some(queued) = queued {
            self.claim_for_setup(queued);
        }
        let mut args = delegate_args_for(&pick, &folder, &saved, judge::reason_for(job));
        args.push("--json".to_string());
        let clock = self.clock.clone();
        let weak_ops = self.me.clone();
        let mut ended = judge::Ended {
            project: root.to_string(),
            job,
            branch: branch.clone(),
            folder: folder.clone(),
            base,
            code: -1,
            err: t::settings::checks_upgrades_stopped().to_string(),
            refused: false,
            never_ran: false,
            at_limit: false,
            marks,
            queued: queued.is_some(),
            before: previous,
        };
        let handle = std::thread::spawn(move || {
            if let Some(said) = judge::caught(|| runner.run(&args)) {
                if said.0 != 0 || !runner.stopped() {
                    ended.hear(said);
                }
            }
            match weak_ops.upgrade() {
                Some(ops) => ops.job_ended(&store, worktrees.as_ref(), ended),
                None => {
                    let _ = ended.save(&store, worktrees.as_ref(), &*clock);
                }
            }
        });
        launcher
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle);
        let latest = self.upgrades.jobs.as_ref();
        Ok(latest
            .and_then(|store| store.get(root, &job.id))
            .filter(|r| r.state != JobState::Asked)
            .unwrap_or(row))
    }
}

#[cfg(test)]
#[path = "upgrades_tests.rs"]
mod checks_upgrades_tests;
