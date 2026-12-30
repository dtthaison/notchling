use super::committed;
use crate::checks_mistakes_build::commit::{NotCommitted, Work};
use crate::checks_mistakes_build::{local_clone, Worktrees};
use crate::checks_ops::ChecksOps;
use crate::contract::BUSY;
use notchling_engine::delegate::outcome::from_json;
use notchling_locale as t;
use notchling_work::checks::upgrades::{job, Job, JobState, Jobs, Outcome, Row, Unread};
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;

const JUDGE_MS: i64 = 86_400_000;

pub(crate) struct Ended {
    pub project: String,
    pub job: &'static Job,
    pub branch: String,
    pub folder: PathBuf,
    pub base: Option<String>,
    pub code: i32,
    pub err: String,
    pub refused: bool,
    pub never_ran: bool,
    pub queued: bool,
    pub before: Option<Row>,
}

pub(crate) fn reason_for(job: &Job) -> String {
    format!("upgrade {}", job.id)
}

struct Built<'a> {
    project: &'a str,
    job: &'a Job,
    branch: &'a str,
    folder: &'a Path,
    base: Option<String>,
}

impl Built<'_> {
    fn judge(self, trees: &dyn Worktrees, code: i32, err: &str) -> Outcome {
        let work = Work {
            project: Path::new(self.project),
            folder: self.folder,
            branch: self.branch,
            base: self.base.as_deref(),
            message: &reason_for(self.job),
        };
        let saved = match code {
            0 => trees.commit(&work),
            _ => Ok(()),
        };
        let Err(not) = saved else {
            return committed(trees, self.project, self.folder, self.base, code, err);
        };
        let (error, again) = match not {
            NotCommitted::Refused(why) => (why, false),
            NotCommitted::Unread(why) => (t::settings::checks_upgrades_unread(&why), true),
            NotCommitted::Unsaved(why) => (t::settings::checks_upgrades_uncommitted(&why), true),
        };
        Outcome {
            code,
            head: trees.head(self.folder),
            error: Some(error),
            after: None,
            unread: again.then_some(Unread { base: self.base }),
        }
    }
}

pub(crate) fn caught<T>(run: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).ok()
}

impl Ended {
    pub fn hear(&mut self, (code, out, err): (i32, String, String)) {
        let typed = from_json(&out);
        let never_ran = code != 0 && typed.as_ref().is_some_and(|o| o.never_started());
        self.code = code;
        self.never_ran = never_ran;
        self.refused = code == BUSY || never_ran;
        let said = match typed {
            _ if !never_ran && !err.trim().is_empty() => err,
            Some(outcome) => outcome.error.unwrap_or_default(),
            None => out,
        };
        self.err = crate::search_redact::mask(said.trim_end());
    }

    pub fn save(
        &self,
        store: &Jobs,
        trees: &dyn Worktrees,
        clock: &dyn Fn() -> i64,
    ) -> Result<Row, String> {
        let built = Built {
            project: &self.project,
            job: self.job,
            branch: &self.branch,
            folder: &self.folder,
            base: self.base.clone(),
        };
        let judge = || built.judge(trees, self.code, &self.err);
        let outcome = caught(judge).unwrap_or_else(|| Outcome {
            code: -1,
            head: None,
            error: Some(t::settings::checks_upgrades_stopped().to_string()),
            after: None,
            unread: None,
        });
        store.finish(&self.project, self.job, &self.branch, outcome, clock())
    }

    fn left_by_refusal(&self, trees: &dyn Worktrees, clone: &Path) -> bool {
        let (branch, folder) = (&self.branch, &self.folder);
        if self.never_ran && self.base.is_some() && trees.head(folder) == self.base {
            return trees.discard(clone, branch, folder).is_err();
        }
        trees.remove(clone, branch, folder).is_err() && !trees.holds_work(clone, branch, folder)
    }

    fn still_running(&self, store: &Jobs) -> bool {
        store.read(Some(&self.project)).map_or(true, |rows| {
            rows.iter().any(|row| {
                row.state == JobState::Running
                    && row.builder.as_ref().map(|b| &b.branch) == Some(&self.branch)
            })
        })
    }
}

impl ChecksOps {
    fn unsaved(&self) -> MutexGuard<'_, Vec<Ended>> {
        self.upgrades
            .unsaved
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn save_end(
        &self,
        store: &Jobs,
        trees: &dyn Worktrees,
        ended: Ended,
    ) -> Result<Row, String> {
        let saved = ended.save(store, trees, &*self.clock);
        if saved.is_err() && ended.still_running(store) {
            self.unsaved().push(ended);
        }
        saved
    }

    pub(crate) fn job_ended(&self, store: &Jobs, trees: &dyn Worktrees, ended: Ended) {
        let (project, job, refused) = (ended.project.clone(), ended.job, ended.refused);
        if refused && ended.queued && !self.left_queue(&project, &job.id) {
            return self.wait_again(store, trees, ended);
        }
        let _ = self.save_end(store, trees, ended);
        if !refused {
            self.after_job_ended(&project, &job.id);
        }
    }

    fn wait_again(&self, store: &Jobs, trees: &dyn Worktrees, ended: Ended) {
        let (project, job, branch) = (&ended.project, ended.job, &ended.branch);
        let undone = store.undo_start(project, job, branch, ended.before.clone());
        if undone.is_err() && ended.still_running(store) {
            return self.unsaved().push(ended);
        }
        let left = local_clone(Path::new(project))
            .is_some_and(|clone| ended.left_by_refusal(trees, &clone));
        if let Some(queue) = &self.upgrades.setup_queue {
            let why = ended.err.lines().last().unwrap_or_default().to_string();
            let left = left.then(|| branch.clone());
            let _ = queue.put_back(project, &job.id, Some(why), left);
        }
    }

    pub fn sweep_all(&self) {
        caught(|| self.sweep());
        self.sweep_upgrades();
    }

    pub fn sweep_upgrades(&self) {
        caught(|| self.judge_again());
        caught(|| self.resume_setup_queues());
    }

    fn judge_again(&self) {
        let (Some(store), Some(launcher)) = (&self.upgrades.jobs, &self.mistakes.launcher) else {
            return;
        };
        let Some(trees) = launcher.worktrees.get() else {
            return;
        };
        let unsaved = std::mem::take(&mut *self.unsaved());
        for ended in unsaved {
            if ended.still_running(store) {
                self.job_ended(store, trees.as_ref(), ended);
            }
        }
        for row in store.rows(None).into_iter().filter(Row::to_judge) {
            let (Some(unread), Some(builder), Some(job)) = (row.unread, row.builder, job(&row.job))
            else {
                continue;
            };
            let built = Built {
                project: &row.project,
                job,
                branch: &builder.branch,
                folder: Path::new(&builder.folder),
                base: unread.base,
            };
            let mut outcome = built.judge(trees.as_ref(), 0, "");
            let now = (self.clock)();
            if outcome.unread.is_some() {
                if now - row.updated_ms < JUDGE_MS {
                    continue;
                }
                outcome = Outcome {
                    code: -1,
                    error: Some(t::settings::checks_upgrades_never_read().to_string()),
                    unread: None,
                    ..outcome
                };
            }
            let _ = store.judged(&row.project, job, &builder.branch, outcome, now);
        }
    }
}
