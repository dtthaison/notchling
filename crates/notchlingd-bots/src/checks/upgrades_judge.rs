use super::committed;
use crate::checks_mistakes_build::Worktrees;
use crate::checks_ops::ChecksOps;
use notchling_locale as t;
use notchling_work::checks::upgrades::{job, Job, JobState, Jobs, Outcome, Row};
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
}

pub(crate) fn caught<T>(run: impl FnOnce() -> T) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).ok()
}

impl Ended {
    pub fn save(
        &self,
        store: &Jobs,
        trees: &dyn Worktrees,
        clock: &dyn Fn() -> i64,
    ) -> Result<Row, String> {
        let (folder, base) = (&self.folder, self.base.clone());
        let judge = || committed(trees, &self.project, folder, base, self.code, &self.err);
        let outcome = caught(judge).unwrap_or_else(|| Outcome {
            code: -1,
            head: None,
            error: Some(t::settings::checks_upgrades_stopped().to_string()),
            after: None,
            unread: None,
        });
        store.finish(&self.project, self.job, &self.branch, outcome, clock())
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
        let (project, job) = (ended.project.clone(), ended.job);
        let _ = self.save_end(store, trees, ended);
        self.after_job_ended(&project, &job.id);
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
            let folder = Path::new(&builder.folder);
            let mut outcome = committed(trees.as_ref(), &row.project, folder, unread.base, 0, "");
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
