use std::collections::VecDeque;
use std::sync::Mutex;

use super::bots_build_ports::*;

type ScriptState<Request, Reply> = (Vec<Request>, VecDeque<Result<Reply, BuildFailure>>);

pub struct Script<Request, Reply> {
    inner: Mutex<ScriptState<Request, Reply>>,
}

impl<Request, Reply> Default for Script<Request, Reply> {
    fn default() -> Self {
        Self {
            inner: Mutex::default(),
        }
    }
}

impl<Request: Clone, Reply> Script<Request, Reply> {
    pub fn enqueue(&self, reply: Result<Reply, BuildFailure>) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.1.push_back(reply);
    }

    pub fn calls(&self) -> Vec<Request> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.0.clone()
    }

    fn call(&self, request: Request) -> Result<Reply, BuildFailure> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.0.push(request);
        inner.1.pop_front().unwrap_or(Err(BuildFailure {
            reason: "unscripted",
        }))
    }
}

#[derive(Default)]
pub struct BuildFakes {
    pub publish: Script<PublishRequest, PublishResult>,
    pub checks: Script<CheckRequest, ChecksResult>,
    pub write: Script<WriteRequest, WriteResult>,
    pub review: Script<StepReviewRequest, StepReviewResult>,
    pub budget: Script<BudgetRequest, BudgetResult>,
}

impl Publish for BuildFakes {
    fn publish(&self, request: PublishRequest) -> Result<PublishResult, BuildFailure> {
        self.publish.call(request)
    }
}

impl Checks for BuildFakes {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        self.checks.call(request)
    }
}

impl Write for BuildFakes {
    fn write(&self, request: WriteRequest) -> Result<WriteResult, BuildFailure> {
        self.write.call(request)
    }
}

impl StepReview for BuildFakes {
    fn review(&self, request: StepReviewRequest) -> Result<StepReviewResult, BuildFailure> {
        self.review.call(request)
    }
}

impl Budget for BuildFakes {
    fn budget(&self, request: BudgetRequest) -> Result<BudgetResult, BuildFailure> {
        self.budget.call(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::bots::machine::{Detail, State};
    use notchling_engine::bots::proof::{FindingCounts, ReviewVerdict};

    fn exercise<Request, Reply>(
        script: &Script<Request, Reply>,
        request: Request,
        reply: Reply,
        call: impl Fn(Request) -> Result<Reply, BuildFailure>,
    ) where
        Request: Clone + std::fmt::Debug + PartialEq,
        Reply: Clone + std::fmt::Debug + PartialEq,
    {
        let failure = BuildFailure { reason: "scripted" };
        script.enqueue(Err(failure.clone()));
        script.enqueue(Ok(reply.clone()));
        assert_eq!(call(request.clone()), Err(failure));
        assert_eq!(call(request.clone()), Ok(reply));
        assert_eq!(
            call(request.clone()),
            Err(BuildFailure {
                reason: "unscripted"
            })
        );
        assert_eq!(
            script.calls(),
            vec![request.clone(), request.clone(), request]
        );
    }

    #[test]
    fn every_port_records_calls_and_can_fail_or_succeed() {
        let f = BuildFakes::default();
        let item = BuildItem {
            organization: "org".into(),
            project: "project".into(),
            item: "work".into(),
            run: Some("run".into()),
        };
        let pick = ModelPick {
            tool: "tool".into(),
            model: "model".into(),
            effort: "high".into(),
        };
        exercise(
            &f.publish,
            PublishRequest {
                item: item.clone(),
                repo: "owner/repo".into(),
                state: State::Review,
                attempt: 1,
                step: Detail::Publishing,
                ordinal: None,
                action: PublishAction::Ready { number: 5 },
            },
            PublishResult::default(),
            |r| f.publish(r),
        );
        exercise(
            &f.checks,
            CheckRequest {
                item: item.clone(),
                repo: "owner/repo".into(),
                clone: "clone".into(),
                attempt: 1,
                only: None,
                manifest: CheckV1 {
                    job: "check".into(),
                    sha: "head".into(),
                    base: "base".into(),
                    kinds: vec![CheckKind::Full],
                    test: None,
                    timeout_s: 30,
                    lock: CheckLock {
                        cargo: None,
                        r#pub: None,
                    },
                },
            },
            ChecksResult::Lost,
            |r| f.check(r),
        );
        exercise(
            &f.write,
            WriteRequest {
                item: item.clone(),
                repo: "owner/repo".into(),
                branch: "agent/1-fix".into(),
                base: "base".into(),
                head: None,
                spec: "spec".into(),
                pick: pick.clone(),
                step: Detail::Writing,
                feedback: vec![],
                timeout_s: 30,
            },
            WriteResult {
                worktree: "work".into(),
                head: "head".into(),
                commits: vec![],
                test: None,
                summary: None,
            },
            |r| f.write(r),
        );
        exercise(
            &f.review,
            StepReviewRequest {
                item: item.clone(),
                base: "base".into(),
                head: "head".into(),
                diff: "diff".into(),
                spec: "spec".into(),
                checks: vec![],
                writer: pick.clone(),
            },
            StepReviewResult {
                pick: pick.clone(),
                verdict: ReviewVerdict::Merge,
                findings: FindingCounts { must: 0, should: 0 },
                output: None,
                notes: Vec::new(),
            },
            |r| f.review(r),
        );
        exercise(
            &f.budget,
            BudgetRequest {
                item,
                pick,
                now_ms: 1,
            },
            BudgetResult {
                five_hour_share: 0.1,
                week_share: 0.2,
                bot_week_share: 0.05,
                resets_at: None,
            },
            |r| f.budget(r),
        );
    }
}
