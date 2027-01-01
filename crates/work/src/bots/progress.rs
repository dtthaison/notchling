use super::build_state::BuildState;
use super::machine::{Detail, State};
use super::model::WorkItem;
use super::proof::{CheckCounts, CheckResult, ProgressV1, ProofCheck, PullRequest};

pub fn counts_of(checks: &[ProofCheck]) -> CheckCounts {
    let mut counts = CheckCounts::default();
    for check in checks {
        match check.result {
            CheckResult::Pass | CheckResult::Skip => counts.passed += 1,
            CheckResult::Fail | CheckResult::Timeout => counts.failed += 1,
        }
    }
    counts
}

pub fn progress_of(
    item: &WorkItem,
    build: &BuildState,
    pr: Option<PullRequest>,
    checks: &[ProofCheck],
) -> ProgressV1 {
    let parked = matches!(item.state, State::Parked(_));
    ProgressV1 {
        state: item.state.shown().to_string(),
        detail: item.detail.as_deref().and_then(Detail::parse),
        attempt: item.attempt.max(0) as u32,
        writer_runs: build.writer_runs,
        step_ups: build.step_ups,
        fix_rounds: build.fix_rounds,
        review_rounds: build.review_rounds,
        ci_rounds: build.ci_rounds,
        check_ms: build.check_ms,
        units: build.units,
        head: build.head_sha.clone(),
        pr,
        checks: counts_of(checks),
        parked_until: if parked { item.until } else { None },
        week_share: build.week_share,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(result: CheckResult) -> ProofCheck {
        ProofCheck {
            kind: super::super::proof::CheckKind::Full,
            node: "m1".into(),
            result,
            ms: 5,
            log: "full.log".into(),
            again: Vec::new(),
            excused: Vec::new(),
            missing: Vec::new(),
            part: None,
        }
    }

    #[test]
    fn counts_pass_fail_and_skip() {
        let counts = counts_of(&[
            check(CheckResult::Pass),
            check(CheckResult::Skip),
            check(CheckResult::Fail),
            check(CheckResult::Timeout),
        ]);
        assert_eq!((counts.passed, counts.failed, counts.running), (2, 2, 0));
    }

    #[test]
    fn progress_carries_counters_detail_and_park_time() {
        let mut item = WorkItem::new("w", "p", "bug", "t", 1);
        item.state = State::Parked(super::super::machine::Resume::Building);
        item.detail = Some("budget".into());
        item.until = Some(99);
        let build = BuildState {
            writer_runs: 2,
            fix_rounds: 1,
            check_ms: 7,
            head_sha: Some("abc".into()),
            week_share: Some(0.3),
            ..BuildState::default()
        };
        let got = progress_of(&item, &build, None, &[]);
        assert_eq!(got.state, "parked");
        assert_eq!(got.detail, Some(Detail::Budget));
        assert_eq!(got.parked_until, Some(99));
        assert_eq!((got.writer_runs, got.fix_rounds, got.check_ms), (2, 1, 7));
        assert_eq!(got.head.as_deref(), Some("abc"));
        assert_eq!(got.week_share, Some(0.3));
    }
}
