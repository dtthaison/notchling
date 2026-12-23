use super::revert_runner::listed;
use super::{short, Report, Train};
use notchling_work::delivery::config::Config;
use notchling_work::delivery::revert::{Revert, Seen};
use notchling_work::delivery::train::checks::{judge, CheckRun, CheckState, Checks};
use notchling_work::delivery::train::history::{self, Kind};
use notchling_work::delivery::train::host::{HostError, Reran};
use notchling_work::github::Repo;

const NO_RERUN: &str = "the check can't be run again";
const NO_RESULT: &str = "the check was run again and gave no result";
const MOVING: [CheckState; 2] = [CheckState::Queued, CheckState::Running];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MainNow {
    Passes,
    TooNew,
    NotPassing,
}

fn without_cancelled(runs: &[CheckRun]) -> Vec<CheckRun> {
    let mut runs = runs.to_vec();
    for run in &mut runs {
        if run.state == CheckState::Cancelled {
            run.state = CheckState::Running;
        }
    }
    runs
}

fn any_is(runs: &[CheckRun], names: &[String], wanted: &[CheckState]) -> bool {
    runs.iter()
        .any(|run| names.contains(&run.name) && wanted.contains(&run.state))
}

fn run_twice(runs: &[CheckRun], names: &[String]) -> bool {
    let again = |name: &String| runs.iter().any(|r| r.name == *name && r.attempt > 1);
    names.iter().all(again) && !any_is(runs, names, &MOVING)
}

impl Train {
    fn runs_of(&self, repo: &Repo, sha: &str) -> Result<Vec<CheckRun>, String> {
        self.host.checks(repo, sha).map_err(|e| e.to_string())
    }

    fn settled(&self, config: &Config, since: u64) -> bool {
        let settle = u64::from(config.train.timeout_minutes) * 60;
        self.now().saturating_sub(since) >= settle
    }

    fn still_on_main(&self, repo: &Repo, config: &Config, record: &Revert) -> Result<bool, String> {
        self.host
            .on_main(repo, &config.branch, &record.sha)
            .map_err(|e| e.to_string())
    }

    fn let_go(&self, repo: &Repo, record: &Revert, seen: Seen) -> Result<bool, String> {
        self.note_revert(repo, &record.sha, |r| r.seen = seen)?;
        Ok(false)
    }

    pub(super) fn watch(
        &self,
        repo: &Repo,
        config: &Config,
        record: &Revert,
        report: &mut Report,
    ) -> Result<bool, String> {
        let required = &config.checks.train;
        if required.is_empty() {
            return Ok(false);
        }
        let runs = self.runs_of(repo, &record.sha)?;
        match judge(
            required,
            &without_cancelled(&runs),
            0,
            u32::MAX,
            &record.rerun,
        ) {
            Checks::Green if self.settled(config, record.at) => {
                self.let_go(repo, record, Seen::Green)
            }
            Checks::Green => Ok(false),
            Checks::Failed(names) => {
                if !self.still_on_main(repo, config, record)? {
                    return self.let_go(repo, record, Seen::Left);
                }
                let again: Vec<String> = names
                    .iter()
                    .filter(|n| record.rerun.contains(n))
                    .cloned()
                    .collect();
                if again.is_empty() {
                    return self.run_again(repo, config, record, names, report);
                }
                self.judge_broken(repo, config, record, (again, None), report)
            }
            Checks::Pending | Checks::TimedOut(_) if !record.rerun.is_empty() => {
                let late = self.settled(config, record.rerun_at);
                if late || run_twice(&runs, &record.rerun) {
                    return self.second_look(repo, config, record, late, report);
                }
                Ok(false)
            }
            Checks::Pending | Checks::TimedOut(_) => {
                if !any_is(&runs, required, &MOVING) && self.settled(config, record.at) {
                    return self.let_go(repo, record, Seen::Left);
                }
                Ok(false)
            }
        }
    }

    fn run_again(
        &self,
        repo: &Repo,
        config: &Config,
        record: &Revert,
        names: Vec<String>,
        report: &mut Report,
    ) -> Result<bool, String> {
        match self
            .host
            .rerun(repo, &record.sha, &names)
            .map_err(|e| format!("the check on main was not run again: {e}"))?
        {
            Reran::Started => {
                let now = self.now();
                self.note_revert(repo, &record.sha, |r| {
                    r.rerun.extend(names);
                    r.rerun_at = now;
                    r.seen = Seen::Rerun;
                })?;
                Ok(false)
            }
            Reran::Nothing(failed) => {
                self.judge_broken(repo, config, record, (failed, Some(NO_RERUN)), report)
            }
        }
    }

    fn second_look(
        &self,
        repo: &Repo,
        config: &Config,
        record: &Revert,
        late: bool,
        report: &mut Report,
    ) -> Result<bool, String> {
        let tip = self.tip_of(repo, config)?;
        if tip == record.sha {
            if !late {
                return Ok(false);
            }
            let failed = record.rerun.clone();
            return self.judge_broken(repo, config, record, (failed, Some(NO_RESULT)), report);
        }
        if !self.still_on_main(repo, config, record)? {
            return self.let_go(repo, record, Seen::Left);
        }
        let runs = without_cancelled(&self.runs_of(repo, &tip)?);
        match judge(&record.rerun, &runs, 0, u32::MAX, &[]) {
            Checks::Failed(names) => self.judge_broken(repo, config, record, (names, None), report),
            Checks::Green if late => self.let_go(repo, record, Seen::Left),
            _ => Ok(false),
        }
    }

    fn judge_broken(
        &self,
        repo: &Repo,
        config: &Config,
        record: &Revert,
        (failed, blocked): (Vec<String>, Option<&str>),
        report: &mut Report,
    ) -> Result<bool, String> {
        let before = self.runs_of(repo, &record.base)?;
        if any_is(&before, &failed, &[CheckState::Failure]) {
            report.notes.push(short(&format!(
                "revert: {} was failing before {} landed, so it is not reverted",
                failed.join(", "),
                listed(&record.prs)
            )));
            return self.let_go(repo, record, Seen::Left);
        }
        if any_is(&before, &failed, &MOVING) {
            return Ok(true);
        }
        match self.main_now(repo, config, record, &failed)? {
            MainNow::TooNew => return Ok(false),
            MainNow::Passes => {
                report.notes.push(short(&format!(
                    "revert: main passes {} again, so {} is not reverted",
                    failed.join(", "),
                    listed(&record.prs)
                )));
                return self.let_go(repo, record, Seen::Left);
            }
            MainNow::NotPassing => {}
        }
        self.note_revert(repo, &record.sha, |r| {
            r.seen = Seen::Broken;
            r.failed = failed;
            r.work.blocked = blocked.map(str::to_string);
        })?;
        Ok(true)
    }

    pub(super) fn tip_of(&self, repo: &Repo, config: &Config) -> Result<String, String> {
        self.host
            .main_tip(repo, &config.branch)
            .map_err(|e: HostError| e.to_string())
    }

    pub(super) fn main_now(
        &self,
        repo: &Repo,
        config: &Config,
        record: &Revert,
        failed: &[String],
    ) -> Result<MainNow, String> {
        let tip = self.tip_of(repo, config)?;
        if tip == record.sha {
            return Ok(MainNow::NotPassing);
        }
        let runs = without_cancelled(&self.runs_of(repo, &tip)?);
        if judge(failed, &runs, 0, u32::MAX, &[]) != Checks::Green {
            return Ok(MainNow::NotPassing);
        }
        let too_new = history::load(self.data_dir(), Some(&repo.full()))?
            .iter()
            .any(|e| {
                e.kind == Kind::Landed
                    && e.sha.as_deref() == Some(tip.as_str())
                    && !self.settled(config, e.at)
            });
        Ok(if too_new {
            MainNow::TooNew
        } else {
            MainNow::Passes
        })
    }
}
