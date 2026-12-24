use super::revert_runner::listed;
use super::{short, Report, Train};
use notchling_work::delivery::config::Config;
use notchling_work::delivery::revert::{self, Revert, Seen};
use notchling_work::delivery::train::host::Reran;
use notchling_work::delivery::train::landed::{Look, Outcome};
use notchling_work::delivery::train::machine::State as TrainState;
use notchling_work::github::Repo;

const NO_RERUN: &str = "the check can't be run again";
const NO_RESULT: &str = "the check was run again and gave no result";
const UNSURE: &str = "it isn't known whether the check failed before the landing";
const BEFORE: &str = "the check failed before the landing too";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MainNow {
    Passes,
    Moving,
    Fails { busy: bool },
    Silent { busy: bool },
    Gone,
}

pub(super) fn timeout_of(config: &Config) -> u64 {
    u64::from(config.train.timeout_minutes) * 60
}

fn both(names: &[String], others: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| others.contains(name))
        .cloned()
        .collect()
}

fn without(names: &[String], others: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| !others.contains(name))
        .cloned()
        .collect()
}

impl Train {
    pub(super) fn look(
        &self,
        repo: &Repo,
        sha: &str,
        mark: u64,
        names: &[String],
    ) -> Result<Look, String> {
        self.host
            .look(repo, sha, mark, names)
            .map_err(|e| e.to_string())
    }

    fn let_go(&self, repo: &Repo, record: &Revert, seen: Seen) -> Result<bool, String> {
        self.note_revert(repo, &record.sha, |r| r.seen = seen)?;
        Ok(false)
    }

    fn main_passes(
        &self,
        repo: &Repo,
        record: &Revert,
        names: &[String],
        report: &mut Report,
    ) -> Result<bool, String> {
        report.notes.push(short(&format!(
            "revert: main passes {} again, so {} is not reverted",
            names.join(", "),
            listed(&record.prs)
        )));
        self.let_go(repo, record, Seen::Left)
    }

    pub(super) fn watch(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        record: &Revert,
        report: &mut Report,
    ) -> Result<bool, String> {
        let now = self.now();
        let required = &config.checks.train;
        let old = !record.failed_once() && !record.recent(now);
        if required.is_empty() || old {
            return self.let_go(repo, record, Seen::Left);
        }
        if !record.watch.wanted.is_empty() {
            return self.run_again(repo, config, state, record, report);
        }
        let asked = !record.watch.names.is_empty();
        let names = if asked { &record.watch.names } else { required };
        let look = self.look(repo, &record.sha, record.watch.mark, names)?;
        let late = record.overdue(now, timeout_of(config));
        let since = record.at.max(record.watch.asked_at);
        let Some(found) = look.settled(names, since, now) else {
            if late {
                return self.give_up(repo, config, state, record, report);
            }
            return Ok(record.failed_once());
        };
        let Outcome {
            passed,
            failed,
            mut cancelled,
            absent,
            ..
        } = found;
        if asked {
            cancelled.extend(absent);
        }
        let twice = both(&failed, &record.watch.once);
        if !twice.is_empty() {
            return self.judge_broken(repo, config, state, record, (twice, None), report);
        }
        if failed.is_empty() && cancelled.is_empty() {
            let seen = if passed.is_empty() {
                Seen::Left
            } else {
                Seen::Green
            };
            return self.let_go(repo, record, seen);
        }
        if failed.is_empty() && late {
            return self.give_up(repo, config, state, record, report);
        }
        self.note_revert(repo, &record.sha, |r| {
            if !failed.is_empty() && !r.failed_once() {
                r.watch.once_at = now;
            }
            r.watch.once.extend(failed.iter().cloned());
            r.watch.wanted = failed.into_iter().chain(cancelled).collect();
            r.watch.mark = look.last_id;
            r.seen = Seen::Rerun;
        })?;
        match self.revert_record(repo, &record.sha)? {
            Some(noted) => self.run_again(repo, config, state, &noted, report),
            None => Ok(false),
        }
    }

    fn run_again(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        record: &Revert,
        report: &mut Report,
    ) -> Result<bool, String> {
        let now = self.now();
        if !record.may_ask(now, timeout_of(config)) {
            return self.give_up(repo, config, state, record, report);
        }
        let wanted = &record.watch.wanted;
        let look = self.look(repo, &record.sha, record.watch.mark, wanted)?;
        if !wanted.iter().any(|name| look.again.contains(name)) {
            match self.main_now(repo, config, state, record, wanted)? {
                MainNow::Gone => return self.let_go(repo, record, Seen::Left),
                MainNow::Passes => return self.main_passes(repo, record, wanted, report),
                MainNow::Moving
                | MainNow::Fails { busy: true }
                | MainNow::Silent { busy: true } => return Ok(true),
                MainNow::Fails { busy: false } | MainNow::Silent { busy: false } => {}
            }
            let reran = self
                .host
                .rerun_since(repo, &record.sha, record.ground.mark, wanted)
                .map_err(|e| format!("the check on main was not run again: {e}"))?;
            if let Reran::Nothing(names) = reran {
                let failed = both(&names, &record.watch.once);
                if failed.is_empty() {
                    return self.give_up(repo, config, state, record, report);
                }
                let why = (failed, Some(NO_RERUN));
                return self.judge_broken(repo, config, state, record, why, report);
            }
        }
        self.note_revert(repo, &record.sha, |r| {
            r.watch.names = std::mem::take(&mut r.watch.wanted);
            r.watch.asked_at = now;
            r.watch.asks += 1;
        })?;
        Ok(true)
    }

    fn judge_broken(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        record: &Revert,
        (failed, blocked): (Vec<String>, Option<&str>),
        report: &mut Report,
    ) -> Result<bool, String> {
        let own = without(&failed, &record.ground.failed);
        if own.is_empty() && self.base_is_watched(repo, record)? {
            report.notes.push(short(&format!(
                "revert: {} was failing before {} landed, so it is not reverted",
                failed.join(", "),
                listed(&record.prs)
            )));
            return self.let_go(repo, record, Seen::Left);
        }
        let sure = without(&own, &record.ground.unsure);
        let (failed, blocked) = if own.is_empty() {
            (failed, Some(BEFORE))
        } else if sure.is_empty() {
            (own, Some(blocked.unwrap_or(UNSURE)))
        } else {
            (sure, blocked)
        };
        match self.main_now(repo, config, state, record, &failed)? {
            MainNow::Gone => return self.let_go(repo, record, Seen::Left),
            MainNow::Passes => return self.main_passes(repo, record, &failed, report),
            MainNow::Moving if !record.overdue(self.now(), timeout_of(config)) => return Ok(true),
            MainNow::Moving | MainNow::Fails { .. } | MainNow::Silent { .. } => {}
        }
        self.broken(repo, record, failed, blocked)
    }

    fn base_is_watched(&self, repo: &Repo, record: &Revert) -> Result<bool, String> {
        let records = revert::ready(self.data_dir(), &repo.full())?;
        let undoes = |landing: &Revert| {
            let made = |r: &Revert| r.work.number.is_some_and(|n| landing.prs == [n]);
            records.iter().any(made)
        };
        Ok(records.iter().any(|r| {
            let settled = matches!(r.seen, Seen::Green | Seen::Reverted);
            r.sha == record.base && !settled && !undoes(r)
        }))
    }

    fn broken(
        &self,
        repo: &Repo,
        record: &Revert,
        failed: Vec<String>,
        blocked: Option<&str>,
    ) -> Result<bool, String> {
        let now = self.now();
        self.note_revert(repo, &record.sha, |r| {
            r.seen = Seen::Broken;
            r.failed = failed;
            r.broken_at = now;
            r.proven = blocked.is_none();
            r.work.blocked = blocked.map(str::to_string);
        })?;
        Ok(true)
    }

    pub(super) fn give_up(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        record: &Revert,
        report: &mut Report,
    ) -> Result<bool, String> {
        let once = &record.watch.once;
        let own = without(once, &record.ground.failed);
        let before = own.is_empty() && !once.is_empty() && !self.base_is_watched(repo, record)?;
        let (failed, why) = match before {
            true => (once.clone(), BEFORE),
            false => (own, NO_RESULT),
        };
        if failed.is_empty() {
            report.notes.push(short(&format!(
                "revert: the checks on main gave no result for {}",
                listed(&record.prs)
            )));
            return self.let_go(repo, record, Seen::Left);
        }
        match self.main_now(repo, config, state, record, &failed) {
            Ok(MainNow::Gone) => self.let_go(repo, record, Seen::Left),
            Ok(MainNow::Passes) => self.main_passes(repo, record, &failed, report),
            _ => self.broken(repo, record, failed, Some(why)),
        }
    }

    pub(super) fn tip_of(&self, repo: &Repo, config: &Config) -> Result<String, String> {
        self.host
            .main_tip(repo, &config.branch)
            .map_err(|e| e.to_string())
    }

    fn tip_since(&self, repo: &Repo, record: &Revert, tip: &str) -> Result<u64, String> {
        if record.watch.tip == tip {
            return Ok(record.watch.tip_at);
        }
        let now = self.now();
        self.note_revert(repo, &record.sha, |r| {
            r.watch.tip = tip.to_string();
            r.watch.tip_at = now;
        })?;
        Ok(now)
    }

    pub(super) fn main_now(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        record: &Revert,
        names: &[String],
    ) -> Result<MainNow, String> {
        let tip = self.tip_of(repo, config)?;
        let (mark, since) = if tip == record.sha {
            (record.ground.mark, record.at)
        } else {
            let on_main = self.host.on_main(repo, &config.branch, &record.sha);
            if !on_main.map_err(|e| e.to_string())? {
                return Ok(MainNow::Gone);
            }
            (state.mark_of(&tip), self.tip_since(repo, record, &tip)?)
        };
        let look = self.look(repo, &tip, mark, names)?;
        let busy = look.busy;
        Ok(match look.settled(names, since, self.now()) {
            None => MainNow::Moving,
            Some(found) if found.passed.len() == names.len() => MainNow::Passes,
            Some(found) if found.failed.is_empty() => MainNow::Silent { busy },
            Some(_) => MainNow::Fails { busy },
        })
    }
}
