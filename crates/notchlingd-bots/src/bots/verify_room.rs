use super::{lock, revision, Candidate, Class, Outcome, Target, Trust, Verifier};
use super::{MAC, NO_PICK, REPRO_FAILED};
use crate::bots_review_ports::{held_reason, open_or_first, Pick};
use crate::bots_review_real::ROLE;
use notchling_engine::delegate::target::may_answer_outside_text;
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::{classify_prompt, parse_classified};
use notchling_work::github::Issue;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Waits {
    since: HashMap<String, (i64, String)>,
    for_writer: HashSet<(String, u64, String)>,
}

fn waiting(target: &Target, issue: &Issue) -> (String, u64, String) {
    (target.repo.full(), issue.number, revision(issue))
}

impl Verifier {
    pub(crate) fn held(&self, project: &str) -> Option<(i64, String)> {
        lock(&self.waits).since.get(project).cloned()
    }

    pub(crate) fn free(&self, project: &str) {
        lock(&self.waits).since.remove(project);
    }

    fn wait(&self, project: &str, why: Option<String>) -> bool {
        let Some(why) = why else {
            self.free(project);
            return false;
        };
        let now = self.now();
        let mut waits = lock(&self.waits);
        let held = waits.since.entry(project.to_string());
        held.or_insert((now, String::new())).1 = why;
        true
    }

    pub(super) fn no_room(&self, target: &Target, issue: &Issue, allowed: bool) -> bool {
        if !allowed && self.trust(target, issue) == Trust::Stranger.as_str() {
            return false;
        }
        let owed = lock(&self.waits)
            .for_writer
            .contains(&waiting(target, issue));
        let writer = owed.then(|| self.reproducer.held()).flatten();
        let judge = held_reason(self.judge.as_ref(), &self.judge_picks());
        self.wait(&target.project, judge.or(writer))
    }

    fn writer_waits(&self, target: &Target, issue: &Issue) -> bool {
        let why = self.reproducer.held();
        let owed = waiting(target, issue);
        if why.is_some() {
            lock(&self.waits).for_writer.insert(owed);
        } else {
            lock(&self.waits).for_writer.remove(&owed);
        }
        self.wait(&target.project, why)
    }

    fn outsider(&self, target: &Target, issue: &Issue) -> VerdictRow {
        let on = self
            .store
            .verify_settings(&target.project)
            .map_or_else(|_| MAC.to_string(), |s| s.reproduce_on);
        let ask = lock(&self.stranger_ask).clone();
        if let Some(ask) = ask {
            let cap = super::settings_cap(&self.store, &target.project, "cards");
            ask.ask(target, issue, &on, cap);
        }
        self.row(target, issue, Class::Other, Outcome::NeedsMaintainer, "")
    }

    fn judge_picks(&self) -> Vec<Pick> {
        let picks = self.judge.picks(ROLE).into_iter();
        picks
            .filter(|(tool, _, _)| may_answer_outside_text(tool))
            .collect()
    }

    pub(crate) fn judge_pick(&self) -> Option<Pick> {
        open_or_first(self.judge.as_ref(), self.judge_picks())
    }

    pub(crate) fn judge_refusals(&self) -> Option<String> {
        self.judge.refusals_of(&self.judge_picks())
    }

    pub(super) fn verify_as(
        &self,
        target: &Target,
        issue: &Issue,
        others: &[Candidate],
        allowed: bool,
    ) -> Option<VerdictRow> {
        let cancel = self.token(&target.repo, issue.number);
        let failed = |why| Some(self.row(target, issue, Class::Other, Outcome::Failed, why));
        if cancel.is_cancelled() {
            return failed(REPRO_FAILED);
        }
        if !allowed && self.trust(target, issue) == Trust::Stranger.as_str() {
            return Some(self.outsider(target, issue));
        }
        let Some(pick) = self.judge_pick() else {
            return failed(NO_PICK);
        };
        let prompt = classify_prompt(issue.title.expose(), issue.body.expose());
        let classified = match self.ask(&pick, &prompt, &cancel, parse_classified) {
            Ok(found) => found,
            Err(why) => return failed(why),
        };
        let row = match classified.class {
            Class::Bug => match self.bug(target, issue, classified, others, &pick, &cancel) {
                Some(row) => row,
                None if self.writer_waits(target, issue) => return None,
                None => {
                    let on = self
                        .store
                        .verify_settings(&target.project)
                        .map_or_else(|_| MAC.to_string(), |s| s.reproduce_on);
                    self.reproduce(target, issue, on, allowed, &cancel)
                }
            },
            Class::Feature | Class::Enhancement => {
                self.fit(target, issue, classified.class, &pick, &cancel)
            }
            Class::Other => self.row(target, issue, Class::Other, Outcome::Other, ""),
        };
        Some(row)
    }
}
