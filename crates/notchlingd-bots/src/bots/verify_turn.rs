use super::head::HeadVerdict;
use super::room::on_bug;
use super::stranger::Approval;
use super::{key, lock, revision, Class, Hold, Outcome, Place, Refusal, Target, Verifier};
use super::{GITHUB_FAILED, NO_PICK, TRIES};
use crate::github_watch::verdicts_key;
use notchling_work::github::watch::RepoWatch;
use notchling_work::github::Issue;

const NO_ROOM: &str = "limit_reached";

pub(super) enum Why {
    Asked,
    Approved(Box<Approval>),
    Head,
    Watched { recheck: bool },
}

impl Verifier {
    pub(super) fn enqueue(
        &self,
        target: &Target,
        issue: Issue,
        why: Why,
        hold: Hold,
        done: impl FnOnce(HeadVerdict) + Send + 'static,
    ) -> Place {
        let first = !matches!(why, Why::Watched { .. });
        let key = key(&target.repo, issue.number);
        let me = self.me.clone();
        let own = target.clone();
        let job = Box::new(move || {
            let found = me.upgrade().map_or(HeadVerdict::Busy, |verifier| {
                verifier.take_turn(&own, &issue, why)
            });
            drop(hold);
            done(found);
        });
        if self.line.add(&target.project, key, first, job) {
            Place::Now
        } else {
            Place::Queued
        }
    }

    fn take_turn(&self, target: &Target, queued: &Issue, why: Why) -> HeadVerdict {
        let _job = on_bug(target, queued.number);
        let grant = match &why {
            Why::Approved(grant) => Some(grant),
            _ => None,
        };
        let ticket = grant.and_then(|g| g.ticket.as_ref());
        let unused = |found: HeadVerdict| {
            if let Some((id, value)) = ticket {
                self.give_back(id, value);
            }
            found
        };
        let stopped = || self.token(&target.repo, queued.number).is_cancelled();
        if stopped() {
            return unused(HeadVerdict::Busy);
        }
        let Some(target) = &self.still_wanted(target, queued.number) else {
            return unused(HeadVerdict::Busy);
        };
        let read = self.fetch(target, queued.number).map(|issue| {
            let others = self.others(target, issue.number);
            match why {
                Why::Watched { recheck: true } => (self.with_comments(target, issue), others),
                _ => (issue, others),
            }
        });
        if stopped() {
            return unused(HeadVerdict::Busy);
        }
        let unseen = || {
            let row = self.store.verdict(&target.repo.full(), queued.number);
            self.asked(target, queued.number) && row.is_ok_and(|row| row.is_none())
        };
        let (issue, others) = match read {
            Ok(found) => found,
            Err(Refusal::NotOpen) => {
                if let Some((id, value)) = ticket {
                    let _ = self.store.dismiss_ask(id, value);
                }
                return HeadVerdict::Gone;
            }
            Err(_) => {
                let watched = matches!(why, Why::Watched { .. });
                if matches!(why, Why::Asked) || (watched && unseen()) {
                    self.did_not_run(target, queued, GITHUB_FAILED);
                }
                return unused(HeadVerdict::Failed);
            }
        };
        let same = revision(&issue) == revision(queued);
        if matches!(why, Why::Watched { .. }) {
            if !same {
                self.follow_edit(target, queued, &issue);
            }
            if self.no_room(target, &issue, false, false) {
                return HeadVerdict::Busy;
            }
            let row = self.judge_as(target, &issue, others, false);
            return row.map_or(HeadVerdict::Busy, |row| HeadVerdict::Row(Box::new(row)));
        }
        if grant.is_some_and(|g| same && !g.valid(self, target, &issue)) {
            return unused(HeadVerdict::Busy);
        }
        let waits = || {
            if matches!(why, Why::Asked) && unseen() {
                let none = self.judge_pick().is_none();
                self.did_not_run(target, queued, if none { NO_PICK } else { NO_ROOM });
            }
            unused(HeadVerdict::Busy)
        };
        let allowed = grant.is_some() && same;
        let asked = matches!(why, Why::Asked | Why::Approved(_));
        let at = self.now();
        let rechecked = self.recheck_of(target, issue.number);
        if self.no_room(target, &issue, allowed, asked)
            || !(0..TRIES).any(|_| self.admit(target, &issue, None, ticket).is_ok())
        {
            return waits();
        }
        let Some(row) = self.judge_as(target, &issue, others, allowed) else {
            let who = verdicts_key(&target.project);
            let _ = self.store.give_quota(&who, "verdicts", at);
            self.give_recheck_back(target, issue.number, rechecked);
            return waits();
        };
        let unavailable = row.outcome == Outcome::Unverified.as_str() && self.reproducer.ready();
        let found = HeadVerdict::Row(Box::new(row));
        if same && unavailable {
            unused(found)
        } else {
            found
        }
    }

    fn did_not_run(&self, target: &Target, queued: &Issue, why: &str) {
        let mut row = self.row(target, queued, Class::Other, Outcome::Failed, why);
        row.issue_hash.clear();
        self.keep(target, row);
    }

    fn asked(&self, target: &Target, number: u64) -> bool {
        lock(&self.flying)
            .get(&key(&target.repo, number))
            .is_some_and(|flight| flight.asked)
    }

    fn still_wanted(&self, target: &Target, number: u64) -> Option<Target> {
        let now = if self.asked(target, number) {
            self.pick(Some(&target.project)).ok()
        } else {
            let mut all = self.targets().into_iter();
            all.find(|now| now.project == target.project)
        };
        now.filter(|now| now.repo == target.repo)
    }

    fn follow_edit(&self, target: &Target, queued: &Issue, issue: &Issue) {
        let repo = target.repo.full();
        for _ in 0..TRIES {
            let Ok(Some(before)) = self.store.watch_state(&repo) else {
                return;
            };
            let mut watch = RepoWatch::from_json(&before);
            let Some(pending) = watch.pending.get_mut(&issue.number) else {
                return;
            };
            if pending.started_ms.is_none() || pending.revision != revision(queued) {
                return;
            }
            pending.revision = revision(issue);
            let saved = self
                .store
                .save_watch(&repo, Some(&before), &watch.to_json(), None);
            if saved.unwrap_or(false) {
                return;
            }
        }
    }
}

#[cfg(test)]
#[path = "verify_turn_tests.rs"]
pub(crate) mod tests;
