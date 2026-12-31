use super::{Flavor, Flow, Next};
use crate::bots_build_ci::{wait_ci, CiWait};
use crate::bots_build_gates::scope_gate;
use crate::bots_build_notices::Told;
use crate::bots_build_ports::{
    BuildItem, CheckKind, CheckLock, CheckRequest, CheckResult, CheckTest, CheckV1, ChecksResult,
    ModelPick, PublishAction, PublishRequest, PublishResult, StepReviewRequest, WriteCtl,
    WriteRequest,
};
use crate::bots_recipe::RecipeOutcome;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_work::bots::build_caps::{
    checks_spent, docs_only, may_write, next_fix, FixStep, CI_FIX_ROUNDS, REVIEW_FIX_ROUNDS,
    WRITER_RUN_S,
};
use notchling_work::bots::build_state::BuildState;
use notchling_work::bots::check_job::MAX_FIRST_JOB;
use notchling_work::bots::machine::{FIX_ATTEMPTS, STEP_UPS};
use notchling_work::bots::preflight::STUCK;
use notchling_work::bots::proof::{ProofCheck, ProofRepro, ProofReview, Repro};
use notchling_work::bots::publish::Failure as PublishFailure;
use notchling_work::bots::{Detail, ItemEvent, State, WorkItem};
use std::path::PathBuf;

pub const READY_LABEL: &str = "notchling:ready";
const CHECK_TIMEOUT_S: u64 = 900;
const FEEDBACK_MAX: usize = 2_000;

fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-').chars().take(40).collect()
}

fn clipped(text: &str) -> String {
    text.chars().take(FEEDBACK_MAX).collect()
}

fn check_manifest(
    item: &BuildItem,
    state: &BuildState,
    attempt: u32,
    kinds: Vec<CheckKind>,
    test: Option<&CheckTest>,
) -> CheckV1 {
    let head = state.head_sha.clone().unwrap_or_default();
    let base = state
        .base_sha
        .clone()
        .unwrap_or_else(|| "origin/main".to_string());
    let identity = serde_json::json!([item.organization, item.item, head, base, attempt, kinds]);
    let digest = sha256_hex(identity.to_string().as_bytes());
    let repro = kinds.contains(&CheckKind::ReproMain) || kinds.contains(&CheckKind::ReproBranch);
    CheckV1 {
        job: digest[..MAX_FIRST_JOB].to_string(),
        sha: head,
        base,
        kinds,
        test: test.filter(|_| repro).cloned(),
        timeout_s: CHECK_TIMEOUT_S,
        lock: CheckLock {
            cargo: None,
            r#pub: None,
        },
    }
}

impl Flow {
    fn branch_of(&self, item: &WorkItem) -> String {
        self.bs
            .branch
            .clone()
            .unwrap_or_else(|| format!("agent/{}-{}", self.issue, slug(&item.title)))
    }

    fn pick_for(&self, mode: Detail) -> ModelPick {
        if mode == Detail::StepUp {
            self.picks.step_up.clone()
        } else {
            self.picks.writer.clone()
        }
    }

    pub(super) fn stuck(&self) -> Next {
        let in_building = self.item().is_some_and(|i| i.state == State::Building);
        let event = if in_building {
            ItemEvent::FixFailed {
                attempt: FIX_ATTEMPTS + STEP_UPS,
            }
        } else {
            ItemEvent::Stop
        };
        if self.apply(event) {
            let _ = self.send(PublishAction::Label {
                number: self.issue,
                label: STUCK.to_string(),
            });
            if let Some(item) = self.item() {
                self.parts.notices.told(&item, Told::Stuck);
            }
        }
        Next::Done(RecipeOutcome::Blocked)
    }

    fn send(&self, action: PublishAction) -> Result<PublishResult, RecipeOutcome> {
        let (state, step) = match self.item() {
            Some(i) if i.state == State::Building => (State::Building, Detail::Fixing),
            _ => (State::Review, Detail::Publishing),
        };
        self.send_as(state, step, action)
    }

    fn send_as(
        &self,
        state: State,
        step: Detail,
        action: PublishAction,
    ) -> Result<PublishResult, RecipeOutcome> {
        self.parts
            .publish
            .publish(PublishRequest {
                item: self.build_item(),
                repo: self.repo.clone(),
                state,
                attempt: self.attempt(),
                step,
                ordinal: None,
                action,
            })
            .map_err(|failure| {
                if failure.reason == PublishFailure::Busy.reason() {
                    self.ctx.keep_reason("Another build is publishing.");
                    RecipeOutcome::Pass
                } else {
                    self.ctx.failed(failure.reason)
                }
            })
    }

    pub(super) fn fail_round(&mut self, failing: &str, exhausted: Option<Detail>) -> Next {
        match next_fix(self.bs.fix_rounds, self.bs.step_ups, self.bs.writer_runs) {
            FixStep::Fix => {
                self.bs.fix_rounds += 1;
                self.save();
                self.feedback = vec![clipped(failing)];
                self.step(Detail::Fixing);
                Next::Continue
            }
            FixStep::StepUp => {
                self.feedback = vec![clipped(failing)];
                self.step(Detail::StepUp);
                Next::Continue
            }
            FixStep::Stuck => match exhausted {
                Some(detail) => self.needs_you(detail),
                None => self.stuck(),
            },
        }
    }

    pub(super) fn write_round(&mut self, item: &WorkItem, mode: Detail) -> Next {
        let step_up = mode == Detail::StepUp;
        if !step_up && !may_write(self.bs.writer_runs) {
            return self.stuck();
        }
        let pick = self.pick_for(mode);
        if let Some(next) = self.gated(item, &pick) {
            return next;
        }
        if step_up {
            self.bs.step_ups += 1;
        } else {
            self.bs.writer_runs += 1;
        }
        let branch = self.branch_of(item);
        self.bs.branch = Some(branch.clone());
        self.save();
        let step = if mode == Detail::Writing {
            Detail::Writing
        } else {
            mode
        };
        let request = WriteRequest {
            item: self.build_item(),
            repo: self.repo.clone(),
            branch,
            base: self
                .bs
                .base_sha
                .clone()
                .unwrap_or_else(|| "origin/main".to_string()),
            head: self.bs.head_sha.clone(),
            spec: item.spec.clone().unwrap_or_default(),
            pick: pick.clone(),
            step,
            feedback: self.feedback.clone(),
            timeout_s: WRITER_RUN_S,
        };
        let bind = |session: &str, tool: &str, pid: Option<u32>| self.ctx.bind(session, tool, pid);
        let ctl = WriteCtl {
            cancel: &self.cancel,
            bind: &bind,
        };
        let wrote = match self.parts.write.write_run(request, &ctl) {
            Ok(wrote) => wrote,
            Err(failure) => return self.write_failed(step_up, failure.reason),
        };
        self.feedback.clear();
        self.bs.worktree = Some(wrote.worktree.to_string_lossy().into_owned());
        self.bs.head_sha = Some(wrote.head.clone());
        if let Some(base) = self.bs.base_sha.clone() {
            self.proof.base = base;
        }
        self.proof.head = wrote.head;
        self.proof.commits.extend(wrote.commits);
        self.proof.writer = notchling_work::bots::proof::ProofWriter {
            tool: pick.tool,
            model: pick.model,
            effort: pick.effort,
            runs: self.bs.writer_runs,
            step_up: self.bs.step_ups > 0,
        };
        if wrote.test.is_some() {
            self.test = wrote.test;
        }
        self.save();
        self.save_proof();
        let next = if self.flavor == Flavor::Bug {
            Detail::CheckingRepro
        } else {
            Detail::Checking
        };
        self.step(next);
        Next::Continue
    }

    fn write_failed(&mut self, step_up: bool, reason: &str) -> Next {
        match reason {
            "cancelled" => {
                self.give_back(step_up);
                Next::Done(RecipeOutcome::Failed)
            }
            "limit" => {
                self.give_back(step_up);
                self.park_for(Detail::Limit)
            }
            _ => self.fail_round("writer", None),
        }
    }

    fn give_back(&mut self, step_up: bool) {
        if step_up {
            self.bs.step_ups = self.bs.step_ups.saturating_sub(1);
        } else {
            self.bs.writer_runs = self.bs.writer_runs.saturating_sub(1);
        }
        self.save();
    }

    fn clone_path(&self) -> PathBuf {
        let name = self.repo.replace('/', "-").to_ascii_lowercase();
        self.parts
            .clones
            .join(&self.ctx.instance.organization)
            .join(format!("{name}.git"))
    }

    fn run_checks(
        &mut self,
        kinds: Vec<CheckKind>,
    ) -> Result<(String, notchling_work::bots::proof::ResultV1), Next> {
        loop {
            if checks_spent(self.bs.check_ms) {
                return Err(self.stuck());
            }
            let item = self.build_item();
            let attempt = self.attempt();
            let manifest =
                check_manifest(&item, &self.bs, attempt, kinds.clone(), self.test.as_ref());
            let request = CheckRequest {
                item,
                repo: self.repo.clone(),
                clone: self.clone_path(),
                attempt,
                manifest,
                only: None,
            };
            match self.parts.checks.check(request) {
                Ok(ChecksResult::Completed { node, result, .. }) => {
                    let ms: u64 = result.steps.iter().map(|s| s.ms).sum();
                    self.bs.check_ms = self.bs.check_ms.saturating_add(ms);
                    self.save();
                    return Ok((node, result));
                }
                Ok(ChecksResult::Lost) => {
                    self.lost += 1;
                    if self.lost > crate::bots_build_ports::LOST_CHECK_RETRIES {
                        return Err(self.park_for(Detail::NoMachine));
                    }
                }
                Ok(ChecksResult::NoMachine) => return Err(self.park_for(Detail::NoMachine)),
                Err(_) => return Err(Next::Done(RecipeOutcome::Failed)),
            }
        }
    }

    fn park_for(&self, detail: Detail) -> Next {
        if let Some(item) = self.item() {
            let until = self.ctx.clock.now_ms() + crate::bots_build_budget::BUDGET_PARK_MS;
            crate::bots_build_budget::park(&self.ctx, &item, detail, until, &*self.parts.notices);
        }
        Next::Done(RecipeOutcome::Pass)
    }

    pub(super) fn check_repro(&mut self) -> Next {
        let Some(test) = self.test.clone() else {
            return self.fail_round("repro_unclear", Some(Detail::ReproUnclear));
        };
        let _ = test;
        let (node, result) =
            match self.run_checks(vec![CheckKind::ReproMain, CheckKind::ReproBranch]) {
                Ok(done) => done,
                Err(next) => return next,
            };
        let Some(repro) = result.repro.clone() else {
            return self.fail_round("repro_unclear", Some(Detail::ReproUnclear));
        };
        let log_of = |name: &str| {
            result
                .steps
                .iter()
                .find(|s| s.name == name)
                .map(|s| s.log.clone())
                .unwrap_or_default()
        };
        let base = self.bs.base_sha.clone().unwrap_or_default();
        let head = self.bs.head_sha.clone().unwrap_or_default();
        self.proof.repro = Some(Repro {
            main: ProofRepro {
                sha: base,
                result: repro.main,
                log: log_of("repro_main"),
            },
            branch: ProofRepro {
                sha: head,
                result: repro.branch,
                log: log_of("repro_branch"),
            },
        });
        self.proof.checks.push(ProofCheck {
            kind: CheckKind::ReproMain,
            node,
            result: if repro.main == CheckResult::Fail && repro.branch == CheckResult::Pass {
                CheckResult::Pass
            } else {
                CheckResult::Fail
            },
            ms: result.steps.iter().map(|s| s.ms).sum(),
            log: log_of("repro_branch"),
        });
        self.save_proof();
        if repro.main != CheckResult::Fail {
            return self.fail_round("repro_unclear", Some(Detail::ReproUnclear));
        }
        if repro.branch != CheckResult::Pass {
            return self.fail_round("repro_branch", None);
        }
        self.step(Detail::Checking);
        Next::Continue
    }

    pub(super) fn check_full(&mut self) -> Next {
        let worktree = PathBuf::from(self.bs.worktree.clone().unwrap_or_default());
        let base = self
            .bs
            .base_sha
            .clone()
            .unwrap_or_else(|| "origin/main".to_string());
        let head = self.bs.head_sha.clone().unwrap_or_default();
        let Ok(stat) = self.parts.diffs.stat(&worktree, &base, &head) else {
            return Next::Done(RecipeOutcome::Failed);
        };
        self.proof.scope = notchling_work::bots::proof::ProofScope {
            files: stat.files,
            lines: stat.lines,
        };
        if let Err(detail) = scope_gate(&stat, &self.spec) {
            self.proof.zone = notchling_work::bots::proof::ProofZone {
                result: CheckResult::Fail,
                protected: stat.protected.clone(),
            };
            self.save_proof();
            return self.needs_you(detail);
        }
        self.proof.zone = notchling_work::bots::proof::ProofZone {
            result: CheckResult::Pass,
            protected: stat.protected.clone(),
        };
        let skip = self.flavor == Flavor::Docs && docs_only(&stat.paths);
        if !skip {
            let kind = if self.flavor == Flavor::Docs {
                CheckKind::Docs
            } else {
                CheckKind::Full
            };
            let mut kinds = vec![kind];
            if stat.paths.iter().any(|p| p.starts_with("apps/flutter/")) {
                kinds.push(CheckKind::Flutter);
            }
            let (node, result) = match self.run_checks(kinds) {
                Ok(done) => done,
                Err(next) => return next,
            };
            let failing = result
                .steps
                .iter()
                .find(|s| matches!(s.result, CheckResult::Fail | CheckResult::Timeout));
            self.proof.checks.push(ProofCheck {
                kind,
                node,
                result: failing.map_or(CheckResult::Pass, |s| s.result),
                ms: result.steps.iter().map(|s| s.ms).sum(),
                log: failing
                    .or(result.steps.last())
                    .map(|s| s.log.clone())
                    .unwrap_or_default(),
            });
            self.save_proof();
            if let Some(step) = failing {
                let name = step.name.clone();
                return self.fail_round(&name, None);
            }
        }
        if !self.apply(ItemEvent::BuildPassed) {
            return Next::Done(RecipeOutcome::Failed);
        }
        let reviewed = self.proof.review.head == head;
        if self.bs.pr.is_some() && reviewed {
            self.step(Detail::Publishing);
        } else if self.bs.pr.is_some() || self.bs.review_rounds > 0 {
            self.step(Detail::ReReviewing);
        }
        Next::Continue
    }

    pub(super) fn reviewing(&mut self, item: &WorkItem) -> Next {
        match item.detail.as_deref().and_then(Detail::parse) {
            Some(Detail::Publishing) => self.publish_step(item),
            Some(Detail::Ci) => self.ci_step(),
            _ => self.review_step(item),
        }
    }

    fn review_step(&mut self, item: &WorkItem) -> Next {
        let worktree = PathBuf::from(self.bs.worktree.clone().unwrap_or_default());
        let base = self
            .bs
            .base_sha
            .clone()
            .unwrap_or_else(|| "origin/main".to_string());
        let head = self.bs.head_sha.clone().unwrap_or_default();
        let Ok(stat) = self.parts.diffs.stat(&worktree, &base, &head) else {
            return Next::Done(RecipeOutcome::Failed);
        };
        let reviewed = match self.parts.review.review_run(
            StepReviewRequest {
                item: self.build_item(),
                base,
                head: head.clone(),
                diff: stat.diff,
                spec: item.spec.clone().unwrap_or_default(),
                checks: self.proof.checks.clone(),
                writer: super::writer_of(&self.proof),
            },
            &self.cancel,
        ) {
            Ok(done) => done,
            Err(failure) => return self.review_failed(item, failure.reason),
        };
        use notchling_work::bots::proof::ReviewVerdict;
        let changes = reviewed.verdict == ReviewVerdict::Changes;
        self.proof.review = ProofReview {
            head,
            model: reviewed.pick.model.clone(),
            verdict: reviewed.verdict,
            rounds: self.bs.review_rounds + u32::from(changes),
            findings: reviewed.findings,
        };
        self.save_proof();
        if !changes {
            self.step(Detail::Publishing);
            return Next::Continue;
        }
        if self.bs.review_rounds >= REVIEW_FIX_ROUNDS {
            return self.needs_you(Detail::ReviewSplit);
        }
        self.bs.review_rounds += 1;
        self.save();
        self.feedback = reviewed.notes.iter().map(|o| clipped(o)).collect();
        self.save_resume();
        self.apply(ItemEvent::ReviewChanges);
        Next::Continue
    }

    fn review_waits(&self) -> bool {
        let now = self.ctx.clock.now_ms();
        super::review_capped(&self.ctx.store, &self.ctx.instance.project, now)
            || self
                .parts
                .review
                .held(&super::writer_of(&self.proof))
                .is_some()
    }

    fn review_failed(&self, item: &WorkItem, reason: &str) -> Next {
        match reason {
            "limit" | "capped" | "no_pick" if self.review_waits() => {
                Next::Done(RecipeOutcome::Pass)
            }
            "limit" | "capped" | "no_pick" => {
                let until = self.ctx.clock.now_ms() + crate::bots_build_budget::BUDGET_PARK_MS;
                crate::bots_build_budget::park(
                    &self.ctx,
                    item,
                    Detail::Budget,
                    until,
                    &*self.parts.notices,
                );
                Next::Done(RecipeOutcome::Pass)
            }
            "unparsable" | "walled" => self.needs_you(Detail::ReviewSplit),
            _ => Next::Done(RecipeOutcome::Failed),
        }
    }

    fn publish_step(&mut self, item: &WorkItem) -> Next {
        let head = self.bs.head_sha.clone().unwrap_or_default();
        let branch = self.branch_of(item);
        let pushed = self.send_as(
            State::Review,
            Detail::Publishing,
            PublishAction::Push {
                clone: self.clone_path(),
                branch: branch.clone(),
                sha: head,
            },
        );
        if let Err(outcome) = pushed {
            return Next::Done(outcome);
        }
        let opened = self.send_as(
            State::Review,
            Detail::Publishing,
            PublishAction::DraftPr {
                branch,
                title: item.title.clone(),
                proof: Box::new(self.proof.clone()),
            },
        );
        let opened = match opened {
            Ok(opened) => opened,
            Err(outcome) => return Next::Done(outcome),
        };
        if self.bs.pr.is_none() {
            let Some(number) = opened.number.and_then(|n| i64::try_from(n).ok()) else {
                return Next::Done(RecipeOutcome::Failed);
            };
            self.bs.pr = Some(number);
            self.save();
        }
        self.step(Detail::Ci);
        Next::Continue
    }

    fn ci_step(&mut self) -> Next {
        let head = self.bs.head_sha.clone().unwrap_or_default();
        let wait = wait_ci(
            &*self.parts.ci,
            &self.repo,
            &head,
            &self.cancel,
            self.parts.timing.ci_poll,
            self.parts.timing.ci_limit,
        );
        match wait {
            CiWait::Green => self.finish_green(),
            CiWait::Red(names) => {
                if self.bs.ci_rounds >= CI_FIX_ROUNDS {
                    return self.needs_you(Detail::CiRed);
                }
                self.bs.ci_rounds += 1;
                self.save();
                self.feedback = names.iter().map(|n| clipped(n)).collect();
                self.save_resume();
                self.apply(ItemEvent::ReviewChanges);
                Next::Continue
            }
            CiWait::Timeout | CiWait::Cancelled | CiWait::Failed => {
                Next::Done(RecipeOutcome::Failed)
            }
        }
    }

    fn finish_green(&mut self) -> Next {
        let Some(number) = self.bs.pr.and_then(|n| u64::try_from(n).ok()) else {
            return Next::Done(RecipeOutcome::Failed);
        };
        let body = notchling_locale::bots::build_status_ready().to_string();
        let sent = [
            PublishAction::Ready { number },
            PublishAction::Label {
                number,
                label: READY_LABEL.to_string(),
            },
            PublishAction::Comment {
                number: self.issue,
                body,
            },
        ];
        for action in sent {
            if let Err(outcome) = self.send_as(State::Review, Detail::Ci, action) {
                return Next::Done(outcome);
            }
        }
        self.apply(ItemEvent::ReviewMerge);
        Next::Done(RecipeOutcome::Pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots_build_ports::TestKind;

    #[test]
    fn repro_and_full_checks_have_distinct_safe_jobs_and_valid_manifests() {
        let item = BuildItem {
            organization: "org".into(),
            project: "p".into(),
            item: "item:測".repeat(20),
            run: None,
        };
        let state = BuildState {
            head_sha: Some("a".repeat(64)),
            base_sha: Some("b".repeat(64)),
            ..BuildState::default()
        };
        let test = CheckTest {
            kind: TestKind::Cargo,
            package: "engine".into(),
            filter: "tests::regression".into(),
        };
        let repro = check_manifest(
            &item,
            &state,
            1,
            vec![CheckKind::ReproMain, CheckKind::ReproBranch],
            Some(&test),
        );
        let full = check_manifest(&item, &state, 1, vec![CheckKind::Full], Some(&test));
        assert_eq!(repro.validate_first(), Ok(()));
        assert_eq!(full.validate_first(), Ok(()));
        assert_eq!(repro.test, Some(test));
        assert_eq!(full.test, None);
        assert_ne!(repro.job, full.job);
    }
}
