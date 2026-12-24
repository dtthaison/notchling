use super::revert_pass::Pass;
use super::revert_watch::{timeout_of, MainNow};
use super::{short, Report, Train};
use notchling_work::delivery::autonomy;
use notchling_work::delivery::config::Config;
use notchling_work::delivery::revert::{self, Revert, Seen};
use notchling_work::delivery::tier::Rules;
use notchling_work::delivery::train::checks::Checks;
use notchling_work::delivery::train::history;
use notchling_work::delivery::train::host::{Branched, HostError, RevertPullAsk};
use notchling_work::delivery::train::machine::{Observation, Phase, State as TrainState};
use notchling_work::delivery::train::queue::Pass as HoldPass;
use notchling_work::delivery::train::store;
use notchling_work::delivery::train::types::Member;
use notchling_work::github::Repo;

const TRIES: u32 = 3;
const CONFLICT: &str = "GitHub can't revert it: it conflicts with what landed since";
const PASSES_AGAIN: &str = "main passes these checks again";
const NOT_ON_MAIN: &str = "the landed commit is no longer on main";
const NO_ANSWER: &str = "main's newest commit has no result for these checks";

fn hashed(sha: &str) -> String {
    sha.chars().take(12).collect()
}

fn dropper(record: &Revert) -> String {
    format!(
        "delivery train, revert {} ({})",
        listed(&record.prs),
        hashed(&record.sha)
    )
}

pub(super) fn listed(prs: &[u64]) -> String {
    let all: Vec<String> = prs.iter().map(|n| format!("#{n}")).collect();
    all.join(" ")
}

fn reason_of(record: &Revert) -> String {
    format!(
        "main failed {} after {} landed",
        record.failed.join(", "),
        listed(&record.prs)
    )
}

fn by_hand(record: &Revert, why: &str, lowered: bool) -> String {
    let level = if lowered {
        "; Autonomy went down one level"
    } else {
        ""
    };
    format!("{}: a person has to look ({why}){level}", reason_of(record))
}

impl Train {
    pub(super) fn take_back(
        &self,
        repo: &Repo,
        config: &Config,
        state: &mut TrainState,
        report: &mut Report,
    ) -> Option<Pass> {
        if !revert::runs(config) {
            return None;
        }
        match self.look_back(repo, config, state, report) {
            Ok(pass) => pass,
            Err(error) => {
                report.notes.push(short(&format!("revert: {error}")));
                None
            }
        }
    }

    fn look_back(
        &self,
        repo: &Repo,
        config: &Config,
        state: &mut TrainState,
        report: &mut Report,
    ) -> Result<Option<Pass>, String> {
        let project = repo.full();
        let now = self.now();
        let records = revert::ready(self.data_dir(), &project)?;
        let open = |r: &Revert| r.seen == Seen::Broken && r.work.blocked.is_none();
        let held = store::load(self.data_dir(), &project)?
            .is_some_and(|kept| kept.holds.project.is_some());
        if !held || !records.iter().any(open) {
            self.watch_all(repo, config, state, &records, report);
        }
        let mut broken: Vec<Revert> = revert::ready(self.data_dir(), &project)?
            .into_iter()
            .filter(|r| r.wants_work(now))
            .collect();
        broken.sort_by_key(|r| {
            let old = !r.recent(now);
            let blocked = r.work.blocked.is_some();
            (r.work.told, blocked, old, !r.work.asked.is_empty())
        });
        let pass = match broken.first() {
            Some(record) => self.pursue(repo, config, state, record, report)?,
            None => None,
        };
        if pass.is_none() && state.holds.pass.is_some() {
            self.change_train(&project, state, |kept| kept.holds.pass = None)?;
        }
        Ok(pass)
    }

    fn watch_all(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        records: &[Revert],
        report: &mut Report,
    ) {
        for record in records.iter().filter(|r| r.undecided()) {
            let error = match self.watch(repo, config, state, record, report) {
                Ok(true) => return,
                Ok(false) => continue,
                Err(error) => error,
            };
            report.notes.push(short(&format!("revert: {error}")));
            if record.overdue(self.now(), timeout_of(config)) {
                if let Err(error) = self.give_up(repo, config, state, record, report) {
                    report.notes.push(short(&format!("revert: {error}")));
                }
            }
            return;
        }
    }

    fn pursue(
        &self,
        repo: &Repo,
        config: &Config,
        state: &mut TrainState,
        found: &Revert,
        report: &mut Report,
    ) -> Result<Option<Pass>, String> {
        let project = repo.full();
        let now = self.now();
        let sha = found.sha.as_str();
        if found.recent(now) {
            self.hold_broken(repo, state, found)?;
        }
        if found.proven && !found.work.dropped {
            let level = autonomy::from_phase(config.phase);
            autonomy::drop_once(self.data_dir(), &project, level, &dropper(found), now)
                .map_err(|e| format!("Autonomy was not lowered: {e:?}"))?;
            self.note_revert(repo, sha, |r| r.work.dropped = true)?;
        }
        if found.proven && !found.work.logged {
            self.note_revert(repo, sha, |r| r.work.logged = true)?;
            let line = format!("main failed {} after it landed", found.failed.join(", "));
            if let Some(pr) = found.prs.first() {
                crate::checks_mistakes::note_ejected(self.data_dir(), &project, now, *pr, &line);
            }
        }
        let opened = self.open_revert(repo, config, state, sha, report);
        let Some(record) = self.revert_record(repo, sha)? else {
            return Ok(None);
        };
        self.tell_broken(repo, &record)?;
        if record.stuck(now, timeout_of(config)) {
            let hours = now.saturating_sub(record.broken_at) / 3600;
            let why = format!("the revert is not done after {hours} hours");
            self.tell_person(repo, &record, &why)?;
        }
        opened?;
        self.pass_for(repo, config, state, &record)
    }

    fn hold_broken(
        &self,
        repo: &Repo,
        state: &mut TrainState,
        record: &Revert,
    ) -> Result<(), String> {
        if record.work.held {
            return Ok(());
        }
        let project = repo.full();
        let reason = record
            .work
            .hold
            .clone()
            .unwrap_or_else(|| reason_of(record));
        let free =
            store::load(self.data_dir(), &project)?.is_none_or(|kept| kept.holds.project.is_none());
        if record.work.hold.is_none() {
            if !free {
                return Ok(());
            }
            self.note_revert(repo, &record.sha, |r| r.work.hold = Some(reason.clone()))?;
        }
        let mut ours = false;
        self.change_train(&project, state, |kept| {
            if kept.holds.project.is_none() {
                kept.hold_project(&reason);
                let stops = match &kept.phase {
                    Phase::Building { .. } | Phase::Testing(_) | Phase::Bisecting(_) => true,
                    Phase::Landing(landing) => landing.ground.is_none(),
                    Phase::Idle | Phase::Diagnosing(_) => false,
                };
                if stops {
                    kept.phase = Phase::Idle;
                }
            }
            ours = kept.holds.project.as_deref() == Some(reason.as_str());
        })?;
        if ours {
            history::held(
                self.data_dir(),
                &project,
                self.now(),
                record.prs.clone(),
                &reason,
            )?;
            if record.work.told {
                self.tell(|notices| notices.held(&project, &reason));
            }
        }
        self.note_revert(repo, &record.sha, |r| {
            r.work.held = ours;
            if !ours {
                r.work.hold = None;
            }
        })
    }

    fn open_revert(
        &self,
        repo: &Repo,
        config: &Config,
        state: &mut TrainState,
        sha: &str,
        report: &mut Report,
    ) -> Result<(), String> {
        let Some(record) = self.revert_record(repo, sha)? else {
            return Ok(());
        };
        if record.work.blocked.is_some() {
            return Ok(());
        }
        if let Some(number) = record.work.number {
            return self.closed_by_hand(repo, config, state, &record, number);
        }
        if !record.recent(self.now()) {
            return self.block(repo, sha, "it landed more than 48 hours ago");
        }
        for member in record.members() {
            match self.host.approved_by_person(repo, config, &member) {
                Some(false) => {}
                Some(true) => {
                    let why = format!("a person approved #{}", member.number);
                    return self.block(repo, sha, &why);
                }
                None => return Err("GitHub did not say who approved the landing".to_string()),
            }
        }
        if !self.still_fails(repo, config, state, &record)? {
            report
                .notes
                .push("revert: main doesn't fail these checks now, so nothing is reverted".into());
            return Ok(());
        }
        let undo = match &record.work.undo {
            Some(made) => made.clone(),
            None => {
                let made = self
                    .host
                    .revert_commit(repo, sha, &record.base)
                    .map_err(|e| self.refused(repo, sha, e))?;
                self.note_revert(repo, sha, |r| r.work.undo = Some(made.clone()))?;
                made
            }
        };
        let start = match &record.work.start {
            Some(tip) => tip.clone(),
            None => {
                let tip = self.tip_of(repo, config)?;
                self.note_revert(repo, sha, |r| r.work.start = Some(tip.clone()))?;
                tip
            }
        };
        let name = revert::branch_of(&record.prs);
        let head = match &record.work.head {
            Some(head) => head.clone(),
            None => {
                let made = self
                    .host
                    .revert_branch(repo, &name, sha, &start, &undo)
                    .map_err(|e| self.refused(repo, sha, e))?;
                let Branched::Head(head) = made else {
                    return self.block(repo, sha, CONFLICT);
                };
                self.note_revert(repo, sha, |r| r.work.head = Some(head.clone()))?;
                head
            }
        };
        let title = format!("Revert {}: {}", listed(&record.prs), reason_of(&record));
        let body = format!(
            "The merge train takes this landing back: {}.\n\nIt returns the files to {}. It lands once its checks pass.",
            reason_of(&record),
            hashed(&record.base)
        );
        let pull = self
            .host
            .revert_pull(
                repo,
                &RevertPullAsk {
                    name: &name,
                    into: &config.branch,
                    head: &head,
                    title: &title,
                    body: &body,
                },
            )
            .map_err(|e| self.refused(repo, sha, e))?;
        let rules = Rules::from_text(self.config_text(repo)?.1.as_deref());
        let person = pull.cut || pull.paths.iter().any(|p| rules.needs_person(p));
        self.note_revert(repo, sha, |r| {
            r.work.number = Some(pull.number);
            r.work.person = person;
        })
    }

    fn refused(&self, repo: &Repo, sha: &str, error: HostError) -> String {
        let text = error.to_string();
        if matches!(error, HostError::Refused(_)) {
            if let Ok(Some(record)) = self.revert_record(repo, sha) {
                let _ = self.tell_person(repo, &record, &text);
            }
        }
        text
    }

    fn closed_by_hand(
        &self,
        repo: &Repo,
        config: &Config,
        state: &mut TrainState,
        record: &Revert,
        number: u64,
    ) -> Result<(), String> {
        use notchling_work::delivery::shadow::End;
        if let Phase::Landing(landing) = &state.phase {
            if landing.members.iter().any(|m| m.number == number) {
                return Ok(());
            }
        }
        match self
            .host
            .pull_end(repo, number)
            .map_err(|e| e.to_string())?
        {
            End::Open => Ok(()),
            End::Closed => {
                let why = format!("the revert pull request #{number} was closed");
                self.block(repo, &record.sha, &why)
            }
            End::Merged => {
                let tip = self.tip_of(repo, config)?;
                self.taken_back(repo, state, record, &tip);
                Ok(())
            }
        }
    }

    fn still_fails(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        record: &Revert,
    ) -> Result<bool, String> {
        let (why, done) = match self.main_now(repo, config, state, record, &record.failed)? {
            MainNow::Fails { .. } => return Ok(true),
            MainNow::Moving => return Ok(false),
            MainNow::Silent { .. } => (NO_ANSWER, false),
            MainNow::Passes => (PASSES_AGAIN, true),
            MainNow::Gone => (NOT_ON_MAIN, true),
        };
        let why = match record.work.number {
            Some(number) => format!("{why}; close the revert #{number} if you don't need it"),
            None => why.to_string(),
        };
        if done {
            self.block(repo, &record.sha, &why)?;
        }
        self.tell_person(repo, record, &why)?;
        Ok(false)
    }

    pub(super) fn needs_a_person(
        &self,
        repo: &Repo,
        config: &Config,
        members: &[Member],
        pass: Option<&Pass>,
    ) -> Result<Vec<u64>, String> {
        let records = match revert::ready(self.data_dir(), &repo.full()) {
            Err(error) if revert::runs(config) => return Err(error),
            found => found.unwrap_or_default(),
        };
        let made = |number: u64| records.iter().any(|r| r.work.number == Some(number));
        Ok(members
            .iter()
            .filter(|m| made(m.number) && !pass.is_some_and(|p| p.allows(m)))
            .filter(|m| self.host.approved_by_person(repo, config, m) != Some(true))
            .map(|m| m.number)
            .collect())
    }

    fn pass_for(
        &self,
        repo: &Repo,
        config: &Config,
        state: &mut TrainState,
        record: &Revert,
    ) -> Result<Option<Pass>, String> {
        let (Some(number), Some(head)) = (record.work.number, record.work.head.clone()) else {
            return Ok(None);
        };
        if record.seen != Seen::Broken || record.work.blocked.is_some() {
            return Ok(None);
        }
        if !self.still_fails(repo, config, state, record)? {
            return Ok(None);
        }
        let member = Member {
            number,
            head: head.clone(),
        };
        let person = record.work.person || !record.recent(self.now());
        let approved = match person {
            true => self.host.approved_by_person(repo, config, &member),
            false => None,
        };
        let granted = !person || approved == Some(true);
        if approved == Some(false) {
            let why = match record.work.person {
                true => "changes files that need the maintainer's approval",
                false => "is still open after 48 hours, so it needs a person's approval",
            };
            self.tell_person(repo, record, &format!("the revert #{number} {why}"))?;
        }
        let project = repo.full();
        let hold = record
            .work
            .hold
            .clone()
            .map(|reason| HoldPass { number, reason });
        self.change_train(&project, state, |kept| {
            kept.holds.pass = hold;
            kept.priority.insert(number);
        })?;
        let level_ok = self.revert_may_land(repo, record);
        if !level_ok {
            self.tell_person(
                repo,
                record,
                &format!("the revert #{number} can't merge by itself while merging is off or Autonomy is Ask"),
            )?;
        }
        Ok(Some(Pass {
            number,
            head,
            granted,
            level_ok,
        }))
    }

    fn revert_may_land(&self, repo: &Repo, record: &Revert) -> bool {
        let project = repo.full();
        if !self.merge_switch(&project).is_on() {
            return false;
        }
        match autonomy::local(self.data_dir(), &project) {
            Ok(Some(entry)) => entry.level != autonomy::Level::Ask || entry.by == dropper(record),
            Ok(None) | Err(_) => false,
        }
    }

    fn lowered(&self, repo: &Repo, record: &Revert) -> bool {
        autonomy::local(self.data_dir(), &repo.full())
            .is_ok_and(|kept| kept.is_some_and(|entry| entry.by == dropper(record)))
    }

    fn tell_broken(&self, repo: &Repo, record: &Revert) -> Result<(), String> {
        if let Some(why) = record.work.blocked.clone() {
            return self.tell_person(repo, record, &why);
        }
        if record.work.told || record.seen != Seen::Broken {
            return Ok(());
        }
        self.note_revert(repo, &record.sha, |r| r.work.told = true)?;
        let project = repo.full();
        let (reason, lowered) = (reason_of(record), self.lowered(repo, record));
        self.tell(|notices| notices.broken(&project, &reason, lowered));
        Ok(())
    }

    fn tell_person(&self, repo: &Repo, record: &Revert, why: &str) -> Result<(), String> {
        let Some(fresh) = self.revert_record(repo, &record.sha)? else {
            return Ok(());
        };
        if fresh.work.asked.iter().any(|told| told == why) {
            return Ok(());
        }
        self.note_revert(repo, &record.sha, |r| {
            r.work.asked.push(why.to_string());
            r.work.told = true;
        })?;
        let project = repo.full();
        let reason = by_hand(&fresh, why, self.lowered(repo, &fresh));
        self.tell(|notices| notices.held(&project, &reason));
        Ok(())
    }

    fn block(&self, repo: &Repo, sha: &str, why: &str) -> Result<(), String> {
        self.note_revert(repo, sha, |r| r.work.blocked = Some(why.to_string()))
    }

    pub(super) fn revert_ejected(&self, repo: &Repo, number: u64, reason: &str) {
        let Ok(records) = revert::ready(self.data_dir(), &repo.full()) else {
            return;
        };
        let Some(record) = records
            .iter()
            .find(|r| r.seen == Seen::Broken && r.work.number == Some(number))
        else {
            return;
        };
        let why = format!("the revert #{number} was sent back: {reason}");
        if self.block(repo, &record.sha, &why).is_ok() {
            let _ = self.tell_person(repo, record, &why);
        }
    }

    pub(super) fn undoes(&self, repo: &Repo, members: &[Member]) -> Option<Revert> {
        let [only] = members else {
            return None;
        };
        revert::ready(self.data_dir(), &repo.full())
            .ok()?
            .into_iter()
            .find(|r| {
                r.work.number == Some(only.number) && r.work.head.as_deref() == Some(&only.head)
            })
    }

    pub(super) fn revert_is_open(&self, repo: &Repo, members: &[Member]) -> bool {
        self.undoes(repo, members)
            .is_some_and(|record| record.seen == Seen::Broken && record.work.blocked.is_none())
    }

    pub(super) fn revert_late(&self, repo: &Repo, phase: &Phase, observed: &Observation) {
        let Phase::Testing(run) = phase else {
            return;
        };
        let (Observation::Checks { result, .. } | Observation::Retried { result, .. }) = observed
        else {
            return;
        };
        if !matches!(result, Checks::TimedOut(_)) || !self.revert_is_open(repo, &run.members) {
            return;
        }
        let Some(record) = self.undoes(repo, &run.members) else {
            return;
        };
        let late = record.work.late + 1;
        let _ = self.note_revert(repo, &record.sha, |r| r.work.late = late);
        let number = record.work.number.unwrap_or_default();
        let mut why = format!("the checks of the revert #{number} didn't finish in time");
        if late >= TRIES {
            why = format!("{why} {late} times");
            let _ = self.block(repo, &record.sha, &why);
        }
        let _ = self.tell_person(repo, &record, &why);
    }

    pub(super) fn taken_back(
        &self,
        repo: &Repo,
        state: &mut TrainState,
        record: &Revert,
        sha: &str,
    ) {
        let project = repo.full();
        if record.seen == Seen::Reverted {
            return;
        }
        let mut lifted = false;
        let held = record.work.hold.clone().filter(|_| record.work.held);
        let changed = self.change_train(&project, state, |kept| {
            if held.is_some() && kept.holds.project == held {
                kept.resume_project();
                lifted = true;
            }
            kept.holds.pass = None;
        });
        if changed.is_err() {
            return;
        }
        if lifted {
            let _ = history::resumed(self.data_dir(), &project, self.now(), record.prs.clone());
        }
        if self
            .note_revert(repo, &record.sha, |r| r.seen = Seen::Reverted)
            .is_err()
        {
            return;
        }
        let number = record.work.number.unwrap_or_default();
        self.tell(|notices| notices.reverted(&project, number, &record.prs, sha));
    }

    pub(super) fn revert_record(&self, repo: &Repo, sha: &str) -> Result<Option<Revert>, String> {
        Ok(revert::ready(self.data_dir(), &repo.full())?
            .into_iter()
            .find(|r| r.sha == sha))
    }

    pub(super) fn note_revert(
        &self,
        repo: &Repo,
        sha: &str,
        change: impl FnOnce(&mut Revert),
    ) -> Result<(), String> {
        revert::change(self.data_dir(), &repo.full(), sha, change)
    }

    fn change_train(
        &self,
        project: &str,
        state: &mut TrainState,
        change: impl FnOnce(&mut TrainState),
    ) -> Result<(), String> {
        let mine = state.clone();
        *state = store::modify(self.data_dir(), project, |kept| {
            let mut next = kept.unwrap_or(mine);
            change(&mut next);
            Ok(next)
        })?;
        Ok(())
    }
}
