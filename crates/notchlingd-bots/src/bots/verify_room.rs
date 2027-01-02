use super::{key, JUDGE_FAILED, MAC, NO_PICK, REPRO_FAILED, TRIES, WRITER_LIMIT};
use super::{lock, revision, Candidate, Class, Outcome, Target, Trust, Verifier};
use crate::bots_first_asks::{on_job, OnJob};
use crate::bots_review::MAX_WALLS;
use crate::bots_review_ports::{held_reason, open_or_first, Pick};
use crate::bots_review_real::{DEFAULT_WAIT_MS, ROLE};
use notchling_engine::delegate::target::may_answer_outside_text;
use notchling_locale as t;
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::{classify_prompt, parse_classified};
use notchling_work::github::watch::{Rechecks, RepoWatch};
use notchling_work::github::Issue;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Waits {
    since: HashMap<String, (i64, String)>,
    for_writer: HashSet<(String, u64, String)>,
    limited_until: HashMap<String, i64>,
    writer_until: i64,
    walls: HashMap<(String, u64, String), u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unasked {
    Limit { answered: bool },
    Why(&'static str),
}

pub(super) fn on_bug(target: &Target, number: u64) -> OnJob {
    on_job(format!("bug {}#{number}", target.repo.full()))
}

fn waiting(target: &Target, issue: &Issue) -> (String, u64, String) {
    (target.repo.full(), issue.number, revision(issue))
}

fn hit() -> String {
    t::bots::review_held_hit().to_string()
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

    pub(super) fn no_room(
        &self,
        target: &Target,
        issue: &Issue,
        allowed: bool,
        asked: bool,
    ) -> bool {
        let _job = on_bug(target, issue.number);
        if !allowed && self.trust(target, issue) == Trust::Stranger.as_str() {
            return false;
        }
        let owed = lock(&self.waits)
            .for_writer
            .contains(&waiting(target, issue));
        let writer = owed.then(|| self.writer_held(asked)).flatten();
        self.wait(&target.project, self.judge_held(asked).or(writer))
    }

    fn resting(&self, tool: &str) -> bool {
        let now = self.now();
        let waits = lock(&self.waits);
        let until = waits.limited_until.get(tool);
        until.is_some_and(|until| now < *until)
    }

    fn judge_held(&self, asked: bool) -> Option<String> {
        let picks = self.judge_picks();
        if picks.is_empty() {
            let why = self.judge.refusals_of(&picks);
            return Some(why.unwrap_or_else(|| t::bots::review_held_no_model().to_string()));
        }
        let awake: Vec<&Pick> = picks
            .iter()
            .filter(|(tool, _, _)| asked || !self.resting(tool))
            .collect();
        if awake.iter().any(|pick| self.judge.allowed(pick).is_ok()) {
            return None;
        }
        if awake.len() == picks.len() {
            return held_reason(self.judge.as_ref(), &picks);
        }
        let rests = |pick: &Pick| self.resting(&pick.0).then(hit);
        let each = self.judge.refusals_resting(&picks, &rests);
        each.or_else(|| Some(hit()))
    }

    fn limited(
        &self,
        target: &Target,
        issue: &Issue,
        tool: &str,
        answered: bool,
    ) -> Option<VerdictRow> {
        let until = self.now() + DEFAULT_WAIT_MS;
        lock(&self.waits)
            .limited_until
            .insert(tool.to_string(), until);
        if answered && self.walled(target, issue) {
            self.free(&target.project);
            return Some(self.row(target, issue, Class::Other, Outcome::Failed, JUDGE_FAILED));
        }
        self.wait(&target.project, self.judge_held(false));
        None
    }

    pub(super) fn recheck_of(&self, target: &Target, number: u64) -> Option<Rechecks> {
        let saved = self.store.watch_state(&target.repo.full()).ok().flatten()?;
        RepoWatch::from_json(&saved).rechecks.get(&number).cloned()
    }

    pub(super) fn give_recheck_back(&self, target: &Target, number: u64, was: Option<Rechecks>) {
        let repo = target.repo.full();
        for _ in 0..TRIES {
            let Ok(Some(before)) = self.store.watch_state(&repo) else {
                return;
            };
            let mut watch = RepoWatch::from_json(&before);
            if watch.rechecks.get(&number) == was.as_ref() {
                return;
            }
            match &was {
                Some(was) => watch.rechecks.insert(number, was.clone()),
                None => watch.rechecks.remove(&number),
            };
            let saved = self
                .store
                .save_watch(&repo, Some(&before), &watch.to_json(), None);
            if saved.unwrap_or(false) {
                return;
            }
        }
    }

    fn walled(&self, target: &Target, issue: &Issue) -> bool {
        let owed = waiting(target, issue);
        let mut waits = lock(&self.waits);
        let walls = waits.walls.entry(owed.clone()).or_default();
        *walls += 1;
        let spent = *walls >= MAX_WALLS;
        if spent {
            waits.walls.remove(&owed);
        }
        spent
    }

    pub(super) fn writer_limited(&self, target: &Target, issue: &Issue) -> Option<VerdictRow> {
        if self.walled(target, issue) {
            return Some(self.row(target, issue, Class::Bug, Outcome::Failed, WRITER_LIMIT));
        }
        if self.reproducer.held().is_none() {
            let until = self.now() + DEFAULT_WAIT_MS;
            lock(&self.waits).writer_until = until;
        }
        None
    }

    fn writer_held(&self, asked: bool) -> Option<String> {
        self.reproducer.held().or_else(|| {
            let until = lock(&self.waits).writer_until;
            (!asked && self.now() < until).then(hit)
        })
    }

    fn asked_for(&self, target: &Target, issue: &Issue) -> bool {
        let flying = lock(&self.flying);
        let flight = flying.get(&key(&target.repo, issue.number));
        flight.is_some_and(|flight| flight.asked)
    }

    fn writer_waits(&self, target: &Target, issue: &Issue, asked: bool) -> bool {
        let why = self.writer_held(asked);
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
        let mut picks = self.judge_picks();
        picks.sort_by_cached_key(|(tool, _, _)| self.resting(tool));
        open_or_first(self.judge.as_ref(), picks)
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
        let _job = on_bug(target, issue.number);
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
        let unasked = |unasked: Unasked| match unasked {
            Unasked::Why(why) => failed(why),
            Unasked::Limit { answered } => self.limited(target, issue, &pick.0, answered),
        };
        let classified = match self.ask(&pick, &prompt, &cancel, parse_classified) {
            Ok(found) => found,
            Err(why) => return unasked(why),
        };
        let row = match classified.class {
            Class::Bug => match self.bug(target, issue, classified, others, &pick, &cancel) {
                Err(why) => return unasked(why),
                Ok(Some(row)) => row,
                Ok(None) if self.writer_waits(target, issue, self.asked_for(target, issue)) => {
                    return None
                }
                Ok(None) => {
                    let on = self
                        .store
                        .verify_settings(&target.project)
                        .map_or_else(|_| MAC.to_string(), |s| s.reproduce_on);
                    match self.reproduce(target, issue, on, allowed, &cancel) {
                        Some(row) => row,
                        None => {
                            self.writer_waits(target, issue, false);
                            return None;
                        }
                    }
                }
            },
            Class::Feature | Class::Enhancement => {
                match self.fit(target, issue, classified.class, &pick, &cancel) {
                    Ok(row) => row,
                    Err(why) => return unasked(why),
                }
            }
            Class::Other => self.row(target, issue, Class::Other, Outcome::Other, ""),
        };
        lock(&self.waits).walls.remove(&waiting(target, issue));
        Some(row)
    }
}
