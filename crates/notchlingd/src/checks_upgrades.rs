use crate::checks_mistakes_build::{delegate_args_for, folder_for, local_clone, no_clone, BASE};
use crate::checks_ops::{project_path, ChecksOps};
use crate::inbox_ops::Responder;
use notchling_engine::checks::config::sha256_hex;
use notchling_engine::checks::ledger::{BuildState, Builder};
use notchling_engine::checks::repo::repo_of;
use notchling_engine::checks::scan_dir;
use notchling_engine::checks::upgrades::{
    branch_for, brief, fits, fitting, item_state, job, job_json, packages_for, Job, JobState, Jobs,
    Outcome, Row,
};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State as CardState};
use notchling_local_api::ApiError;
use notchling_locale as t;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

pub const CARD_PREFIX: &str = "checks-upgrade:";
pub const BRIEFS: &str = "checks/upgrade-briefs";
const CARD_DAYS_MS: i64 = 14 * 86_400_000;

#[derive(Default)]
pub struct Upgrades {
    pub(crate) jobs: Option<Arc<Jobs>>,
    pub(crate) data_dir: Option<PathBuf>,
}

impl Upgrades {
    pub fn new(data_dir: Option<&Path>) -> Upgrades {
        Upgrades {
            jobs: data_dir.map(|d| Arc::new(Jobs::new(d))),
            data_dir: data_dir.map(Path::to_path_buf),
        }
    }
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
        detail: t::inbox::upgrade_detail(&job.item, project, &job.size),
        created_ms: now_ms,
        expires_ms: Some(now_ms + CARD_DAYS_MS),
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

pub fn note_landed(data_dir: &Path, project: &str, members: &[(u64, String)], now_ms: i64) {
    let same = |row: &str| row == project || repo_of(Path::new(row)).as_deref() == Some(project);
    let _ = Jobs::new(data_dir).landed(&same, members, now_ms);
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
        "updatedMs": row.updated_ms,
    })
}

struct CardAnswer {
    ops: Weak<ChecksOps>,
    root: String,
    job: String,
}

impl Responder for CardAnswer {
    fn answered(&self, _item: &Item, action: ActionId) -> bool {
        let Some(ops) = self.ops.upgrade() else {
            return false;
        };
        let Some(job) = job(&self.job) else {
            return false;
        };
        match action {
            ActionId::Choice1 => ops.start_job(&self.root, job, None).is_ok(),
            ActionId::Choice2 => ops
                .upgrade_jobs()
                .and_then(|jobs| {
                    jobs.decline(&self.root, job, (ops.clock)())
                        .map_err(ApiError::bad_request)
                })
                .is_ok(),
            _ => false,
        }
    }
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim())),
        Some(_) => Err(ApiError::bad_request(format!("{key} is a string"))),
    }
}

fn job_arg(args: &Value, op: &str) -> Result<&'static Job, ApiError> {
    let id = text_arg(args, "job")?
        .ok_or_else(|| ApiError::bad_request(format!("{op} takes a job id")))?;
    job(id).ok_or_else(|| ApiError::bad_request(format!("no upgrade job {id}")))
}

fn root_arg(args: &Value, op: &str) -> Result<String, ApiError> {
    project_path(args)?
        .map(|p| p.display().to_string())
        .ok_or_else(|| {
            ApiError::bad_request(format!(
                "{op} takes {{\"path\": an absolute project folder}}"
            ))
        })
}

fn save_brief(data_dir: &Path, project: &str, job: &Job, text: &str) -> Result<PathBuf, String> {
    let dir = data_dir.join(BRIEFS);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = card_id(project, &job.id).replace(':', "-");
    let path = dir.join(format!("{name}.md"));
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(path)
}

impl ChecksOps {
    pub(crate) fn upgrade_jobs(&self) -> Result<&Arc<Jobs>, ApiError> {
        self.upgrades
            .jobs
            .as_ref()
            .ok_or_else(|| ApiError::internal("checks has no data folder"))
    }

    pub(crate) fn upgrades_list(&self, args: &Value) -> Result<Value, ApiError> {
        let store = self.upgrade_jobs()?;
        let Some(root) = project_path(args)? else {
            let runs: Vec<Value> = store.rows(None).iter().map(row_json).collect();
            return Ok(json!({"runs": runs}));
        };
        let project = root.display().to_string();
        let card = scan_dir(&root);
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
        Ok(json!({"project": project, "jobs": fit, "runs": runs}))
    }

    pub(crate) fn upgrades_start(&self, args: &Value) -> Result<Value, ApiError> {
        let op = "checks.upgrades.start";
        let root = root_arg(args, op)?;
        let job = job_arg(args, op)?;
        let card = scan_dir(Path::new(&root));
        let before = item_state(job, &card);
        if !fits(job, &card) {
            return Err(ApiError::bad_request(format!(
                "{} does not fit {root}: {} is {:?}",
                job.id, job.item, before
            )));
        }
        let now = (self.clock)();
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
            "not_now" | "not-now" => self
                .upgrade_jobs()?
                .decline(&root, job, (self.clock)())
                .map_err(ApiError::bad_request)?,
            _ => return Err(ApiError::bad_request("answer is one of start, not_now")),
        };
        if let Some(inbox) = self.gate.inbox.get() {
            inbox.withdraw(&card_id(&root, &job.id));
        }
        Ok(json!({"upgrade": row_json(&row)}))
    }

    pub(crate) fn start_job(
        &self,
        root: &str,
        job: &'static Job,
        tool: Option<&str>,
    ) -> Result<Row, ApiError> {
        let store = self.upgrade_jobs()?.clone();
        let launcher = self
            .mistakes
            .launcher
            .clone()
            .ok_or_else(|| ApiError::internal("no builder on this daemon"))?;
        let data_dir = self
            .upgrades
            .data_dir
            .clone()
            .ok_or_else(|| ApiError::internal("checks has no data folder"))?;
        let clone = match launcher.ready() {
            true => Some(
                local_clone(Path::new(root))
                    .ok_or_else(|| ApiError::bad_request(no_clone(root)))?,
            ),
            false => None,
        };
        let card = scan_dir(Path::new(root));
        let before = item_state(job, &card);
        if !fits(job, &card) {
            return Err(ApiError::bad_request(format!(
                "{} does not fit {root}: {} is {:?}",
                job.id, job.item, before
            )));
        }
        let pick = launcher.pick(tool);
        let now = (self.clock)();
        let row = store
            .start_with(root, job, before, now, |row| {
                let branch = match &row.builder {
                    Some(_) => format!("{}-{}", branch_for(&job.id), now / 1000),
                    None => branch_for(&job.id),
                };
                let (state, error) = match &pick {
                    Ok(_) => (BuildState::Running, None),
                    Err(e) => (BuildState::Failed, Some(e.clone())),
                };
                Builder {
                    tool: pick
                        .as_ref()
                        .map(|p| p.0.clone())
                        .unwrap_or_else(|_| tool.unwrap_or_default().to_string()),
                    folder: folder_for(&data_dir, &branch).display().to_string(),
                    branch,
                    started_ms: now,
                    state,
                    model: pick.as_ref().ok().map(|p| p.1.clone()),
                    code: None,
                    error,
                    head: None,
                    pull: None,
                }
            })
            .map_err(ApiError::bad_request)?;
        let (Ok(pick), Some(builder)) = (pick, row.builder.clone()) else {
            return Ok(row);
        };
        let map = crate::checks_mistakes::map_of(root);
        let text = brief(job, root, &packages_for(job, &card), map.as_deref());
        let fail = |error: String| {
            store.finish(
                root,
                job,
                &builder.branch,
                Outcome {
                    code: -1,
                    head: None,
                    error: Some(error),
                    after: None,
                },
                (self.clock)(),
            )
        };
        let saved = match save_brief(&data_dir, root, job, &text) {
            Ok(saved) => saved,
            Err(error) => return fail(error).map_err(ApiError::internal),
        };
        let (Some(runner), Some(worktrees), Some(clone)) = (
            launcher.runner.get().cloned(),
            launcher.worktrees.get().cloned(),
            clone,
        ) else {
            return fail("no delegate on this daemon".to_string()).map_err(ApiError::internal);
        };
        let folder = PathBuf::from(&builder.folder);
        if let Some(parent) = folder.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(error) = worktrees.add(&clone, &builder.branch, &folder, BASE) {
            return fail(error).map_err(ApiError::internal);
        }
        let args = delegate_args_for(&pick, &folder, &saved, format!("upgrade {}", job.id));
        let clock = self.clock.clone();
        let (project, branch) = (root.to_string(), builder.branch.clone());
        let handle = std::thread::spawn(move || {
            let (code, _, err) = runner.run(&args);
            let head = worktrees.head(&folder);
            let after = folder.is_dir().then(|| scan_dir(&folder));
            let _ = store.finish(
                &project,
                job,
                &branch,
                Outcome {
                    code,
                    head,
                    error: err.lines().last().map(|l| l.chars().take(300).collect()),
                    after,
                },
                clock(),
            );
        });
        launcher
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle);
        Ok(self
            .upgrade_jobs()?
            .get(root, &job.id)
            .filter(|r| r.state != JobState::Asked)
            .unwrap_or(row))
    }
}

#[cfg(test)]
#[path = "checks_upgrades_tests.rs"]
mod checks_upgrades_tests;
