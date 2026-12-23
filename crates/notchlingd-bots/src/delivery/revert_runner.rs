use super::revert_pass::Pass;
use super::revert_watch::MainNow;
use super::{short, Report, Train};
use notchling_work::delivery::autonomy;
use notchling_work::delivery::config::Config;
use notchling_work::delivery::revert::{self, Revert, Seen};
use notchling_work::delivery::shadow::DAY;
use notchling_work::delivery::tier::Rules;
use notchling_work::delivery::train::history;
use notchling_work::delivery::train::host::{Branched, HostError, RevertPullAsk};
use notchling_work::delivery::train::machine::{Landing, Observation, Phase, State as TrainState};
use notchling_work::delivery::train::queue::Pass as HoldPass;
use notchling_work::delivery::train::store;
use notchling_work::delivery::train::types::Member;
use notchling_work::github::Repo;

const WINDOW: u64 = 2 * DAY;
const CONFLICT: &str = "GitHub can't revert it: it conflicts with what landed since";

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
        let busy = records.iter().any(|r| {
            r.seen == Seen::Broken && r.work.blocked.is_none() && now.saturating_sub(r.at) <= WINDOW
        });
        if !busy {
            for record in &records {
                let watched = matches!(record.seen, Seen::Watching | Seen::Rerun);
                let recent = now.saturating_sub(record.at) <= WINDOW;
                if !watched || !recent || record.members().is_empty() {
                    continue;
                }
                match self.watch(repo, config, record, report) {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(error) => report.notes.push(short(&format!("revert: {error}"))),
                }
            }
        }
        let mut broken: Vec<Revert> = revert::ready(self.data_dir(), &project)?
            .into_iter()
            .filter(|r| r.seen == Seen::Broken && r.wants_work(now, WINDOW))
            .collect();
        broken.sort_by_key(|r| (r.work.blocked.is_some(), now.saturating_sub(r.at) > WINDOW));
        match broken.into_iter().next() {
            Some(record) => self.pursue(repo, config, state, &record, report),
            None => Ok(None),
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
        if now.saturating_sub(found.at) <= WINDOW {
            self.hold_broken(repo, state, found)?;
        }
        if !found.work.dropped {
            let level = autonomy::from_phase(config.phase);
            autonomy::drop_once(self.data_dir(), &project, level, &dropper(found), now)
                .map_err(|e| format!("Autonomy was not lowered: {e:?}"))?;
            self.note_revert(repo, sha, |r| r.work.dropped = true)?;
        }
        if !found.work.logged {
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
                if matches!(
                    kept.phase,
                    Phase::Building { .. } | Phase::Testing(_) | Phase::Bisecting(_)
                ) {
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
        let host = |e: HostError| e.to_string();
        let Some(record) = self.revert_record(repo, sha)? else {
            return Ok(());
        };
        if record.work.blocked.is_some() {
            return Ok(());
        }
        if let Some(number) = record.work.number {
            return self.closed_by_hand(repo, config, state, &record, number);
        }
        if self.now().saturating_sub(record.at) > WINDOW {
            return self.block(repo, sha, "it landed more than 48 hours ago");
        }
        if record.work.head.is_none()
            && !self.host.on_main(repo, &config.branch, sha).map_err(host)?
        {
            return self.block(repo, sha, "the landed commit is no longer on main");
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
        if self.passes_now(repo, config, &record)? {
            report
                .notes
                .push("revert: main passes these checks again, so nothing is reverted".into());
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

    fn passes_now(&self, repo: &Repo, config: &Config, record: &Revert) -> Result<bool, String> {
        let now = self.main_now(repo, config, record, &record.failed)?;
        if now == MainNow::Passes {
            self.tell_person(repo, record, "main passes these checks again")?;
        }
        Ok(now != MainNow::NotPassing)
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
        if self.passes_now(repo, config, record)? {
            return Ok(None);
        }
        let member = Member {
            number,
            head: head.clone(),
        };
        let approved = match record.work.person {
            true => self.host.approved_by_person(repo, config, &member),
            false => None,
        };
        let granted = !record.work.person || approved == Some(true);
        if approved == Some(false) {
            self.tell_person(
                repo,
                record,
                &format!("the revert #{number} changes files that need the maintainer's approval"),
            )?;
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

    pub(super) fn revert_landing(
        &self,
        repo: &Repo,
        branch: &str,
        landing: &Landing,
        pass: Option<&Pass>,
    ) -> Result<Option<Observation>, HostError> {
        let Some(record) = self.undoes(repo, &landing.members) else {
            return Ok(None);
        };
        if record.seen != Seen::Broken {
            return Ok(None);
        }
        if self.host.main_tip(repo, branch)? == landing.sha {
            return Ok(Some(Observation::Landed));
        }
        let waits = pass.is_none() && record.work.blocked.is_none();
        Ok(waits.then(|| Observation::NotAllowed {
            reason: "the revert waits for the next look at main".to_string(),
        }))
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

    fn revert_record(&self, repo: &Repo, sha: &str) -> Result<Option<Revert>, String> {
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
