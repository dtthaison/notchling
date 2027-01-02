use super::committed;
use crate::checks_asks::setup_queue::{Back, Kept};
use crate::checks_mistakes_build::commit::{NotCommitted, Work};
use crate::checks_mistakes_build::{local_clone, Worktrees};
use crate::checks_ops::ChecksOps;
use crate::contract::BUSY;
use notchling_engine::delegate::outcome::{from_json, Outcome as Said, NO_ROOM};
use notchling_locale as t;
use notchling_work::checks::config::sha256_hex;
use notchling_work::checks::upgrades::{job, Job, JobState, Jobs, Outcome, Row, Unread};
use std::path::{Path, PathBuf};
use std::sync::MutexGuard;

const JUDGE_MS: i64 = 86_400_000;
const LIMIT_TRIES: u32 = 3;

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
    pub at_limit: bool,
    pub queued: bool,
    pub marks: Option<String>,
    pub before: Option<Row>,
}

pub(crate) fn reason_for(job: &Job) -> String {
    format!("upgrade {}", job.id)
}

pub(crate) fn marks(folder: &Path) -> Option<String> {
    let mut seen = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(at) = folders.pop() {
        for entry in std::fs::read_dir(&at).ok()? {
            let entry = entry.ok()?;
            let (path, about) = (entry.path(), entry.metadata().ok()?);
            let (kind, mode) = (about.file_type(), about.permissions());
            let file = (!kind.is_dir()).then(|| (about.len(), about.modified().ok()));
            seen.push(format!("{path:?} {kind:?} {mode:?} {file:?}"));
            if kind.is_dir() {
                folders.push(path);
            }
        }
    }
    seen.sort_unstable();
    Some(sha256_hex(seen.join("\n").as_bytes()))
}

enum Left {
    Nothing,
    Leftover,
    Work,
}

struct Built<'a> {
    project: &'a str,
    job: &'a Job,
    branch: &'a str,
    folder: &'a Path,
    base: Option<String>,
    row: Option<&'a Row>,
}

impl Built<'_> {
    fn off_base(&self) -> String {
        let base: String = self.base.iter().flat_map(|b| b.chars().take(7)).collect();
        let holds = self.row.map_or(&[][..], Row::holds);
        let jobs: Vec<&str> = holds.iter().map(|held| held.job.as_str()).collect();
        match jobs.is_empty() {
            true => t::settings::checks_upgrades_off_base(&base),
            false => t::settings::checks_upgrades_off_base_held(&base, &jobs.join(", ")),
        }
    }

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
            NotCommitted::OffBase => (self.off_base(), false),
            NotCommitted::Refused(why) => (why, false),
            NotCommitted::Unread(why) => (t::settings::checks_upgrades_unread(&why), true),
            NotCommitted::Unsaved(why) => (t::settings::checks_upgrades_uncommitted(&why), true),
        };
        Outcome {
            code,
            head: trees.head_in_place(work.project, self.folder),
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
        let says = |ask: fn(&Said) -> bool| code != 0 && typed.as_ref().is_some_and(ask);
        let no_start = says(Said::never_started);
        let no_room = says(|said| said.code.as_deref() == Some(NO_ROOM));
        self.code = code;
        self.never_ran = (code == BUSY || no_start) && self.as_it_was();
        self.at_limit = no_room && !self.never_ran;
        self.refused = code == BUSY || no_start || no_room;
        let said = match typed {
            _ if !(no_start || no_room) && !err.trim().is_empty() => err,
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
        let row = store.get(&self.project, &self.job.id);
        let built = Built {
            project: &self.project,
            job: self.job,
            branch: &self.branch,
            folder: &self.folder,
            base: self.base.clone(),
            row: row.as_ref(),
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

    fn as_it_was(&self) -> bool {
        self.marks.is_some() && marks(&self.folder) == self.marks
    }

    fn clear(&self, trees: &dyn Worktrees, clone: &Path) -> Left {
        let (branch, folder) = (&self.branch, &self.folder);
        let untouched = self.never_ran && self.as_it_was();
        let at_base = || self.base.is_some() && trees.head_in_place(clone, folder) == self.base;
        if untouched && at_base() {
            return match trees.discard(clone, branch, folder) {
                Ok(()) => Left::Nothing,
                Err(_) => Left::Leftover,
            };
        }
        match trees.remove(clone, branch, folder) {
            Ok(()) => Left::Nothing,
            Err(_) if untouched && !trees.holds_work(clone, branch, folder) => Left::Leftover,
            Err(_) => Left::Work,
        }
    }

    fn kept(&self) -> Kept {
        Kept {
            branch: self.branch.clone(),
            folder: self.folder.display().to_string(),
        }
    }

    fn give_up(&mut self, trees: &dyn Worktrees, mut kept: Vec<Kept>) {
        let clone = local_clone(Path::new(&self.project));
        if clone.is_none_or(|clone| trees.holds_work(&clone, &self.branch, &self.folder)) {
            kept.push(self.kept());
        }
        let tries = LIMIT_TRIES.to_string();
        let branches: Vec<String> = kept.into_iter().map(|k| k.branch).collect();
        self.err = match branches.is_empty() {
            true => t::settings::checks_upgrades_limit_tries(&tries),
            false => t::settings::checks_upgrades_limit_tries_kept(&tries, &branches.join(", ")),
        };
        self.refused = false;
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

    fn after_last_try(&self, ended: &Ended) -> Option<Vec<Kept>> {
        let queue = self.upgrades.setup_queue.as_ref()?;
        let waiting = queue.waiting(Some(&ended.project)).ok()?;
        let row = waiting.into_iter().find(|row| row.job == ended.job.id)?;
        (ended.at_limit && row.limit_tries + 1 >= LIMIT_TRIES).then_some(row.kept)
    }

    pub(crate) fn job_ended(&self, store: &Jobs, trees: &dyn Worktrees, mut ended: Ended) {
        let (project, job) = (ended.project.clone(), ended.job);
        if ended.refused && ended.queued && !self.left_queue(&project, &job.id) {
            match self.after_last_try(&ended) {
                Some(kept) => ended.give_up(trees, kept),
                None => return self.wait_again(store, trees, ended),
            }
        }
        let refused = ended.refused;
        if let Ok(row) = self.save_end(store, trees, ended) {
            self.drop_leftover(&row, &store.rows(None), &[]);
        }
        if refused {
            self.note_job_setup(&project, &job.id);
        } else {
            self.after_job_ended(&project, &job.id);
        }
    }

    fn wait_again(&self, store: &Jobs, trees: &dyn Worktrees, ended: Ended) {
        let (project, job, branch) = (&ended.project, ended.job, &ended.branch);
        let undone = store.undo_start(project, job, branch, ended.before.clone());
        if undone.is_err() && ended.still_running(store) {
            return self.unsaved().push(ended);
        }
        let left = local_clone(Path::new(project)).map(|clone| ended.clear(trees, &clone));
        if let Some(queue) = &self.upgrades.setup_queue {
            let why = ended.err.lines().last().unwrap_or_default().to_string();
            let back = Back {
                why: Some(why),
                leftover: matches!(left, Some(Left::Leftover)).then(|| branch.clone()),
                kept: matches!(left, Some(Left::Work)).then(|| ended.kept()),
                at_limit: ended.at_limit,
            };
            let _ = queue.give_back(project, &job.id, back);
        }
    }

    pub fn sweep_all(&self) {
        caught(|| self.sweep());
        self.sweep_upgrades();
    }

    pub fn sweep_upgrades(&self) {
        caught(|| self.judge_again());
        caught(|| self.resume_setup_queues());
        caught(|| self.note_setup_ends());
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
            let started_from = row.base.as_ref().and_then(|base| base.commit.clone());
            let (Some(unread), Some(builder), Some(job)) =
                (&row.unread, &row.builder, job(&row.job))
            else {
                continue;
            };
            let built = Built {
                project: &row.project,
                job,
                branch: &builder.branch,
                folder: Path::new(&builder.folder),
                base: started_from.or(unread.base.clone()),
                row: Some(&row),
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
            let judged = store.judged(&row.project, job, &builder.branch, outcome, now);
            if let Some(setup) = judged.ok().and_then(|judged| judged.setup) {
                self.note_setup_end(&setup);
            }
        }
    }
}
