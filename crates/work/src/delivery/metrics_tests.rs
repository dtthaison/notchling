use super::date::{days_from_civil, DAY};
use super::metrics::{compute, percentile, Input, Metrics, Spread};
use super::model::{MergedPull, Run};
use std::collections::BTreeMap;

const NOW: u64 = 1_796_472_000;

fn at(year: i64, month: u32, day: u32, hour: u64) -> u64 {
    let days = u64::try_from(days_from_civil(year, month, day)).expect("after 1970");
    days * DAY + hour * 3600
}

fn pull(number: u64, created_before: u64, merged_before: u64, closes: &[u64]) -> MergedPull {
    MergedPull {
        number,
        created: NOW - created_before,
        merged: NOW - merged_before,
        closes: closes.to_vec(),
    }
}

fn run(id: u64, workflow: &str, sha: &str, conclusion: &str) -> Run {
    let created = NOW - 1000 + id;
    Run {
        id,
        workflow: workflow.into(),
        sha: sha.into(),
        branch: "main".into(),
        event: "push".into(),
        conclusion: Some(conclusion.into()),
        attempt: 1,
        created,
        started: created,
        updated: created + 60,
    }
}

fn lasting(run: Run, seconds: u64) -> Run {
    Run {
        updated: run.started + seconds,
        ..run
    }
}

fn metrics(pulls: &[MergedPull], runs: &[Run]) -> Metrics {
    with_issues(pulls, runs, &BTreeMap::new())
}

fn with_issues(pulls: &[MergedPull], runs: &[Run], issues: &BTreeMap<u64, u64>) -> Metrics {
    compute(&Input {
        now: NOW,
        days: 10,
        branch: "main",
        pulls,
        runs,
        issues,
    })
}

#[test]
fn percentile_uses_the_nearest_rank() {
    assert_eq!(percentile(&[], 50), None);
    assert_eq!(percentile(&[], 90), None);
    assert_eq!(percentile(&[5], 50), Some(5));
    assert_eq!(percentile(&[5], 90), Some(5));
    let ten: Vec<u64> = (1..=10).collect();
    assert_eq!(percentile(&ten, 10), Some(1));
    assert_eq!(percentile(&ten, 50), Some(5));
    assert_eq!(percentile(&ten, 90), Some(9));
    assert_eq!(percentile(&ten, 95), Some(10));
    assert_eq!(percentile(&ten, 100), Some(10));
    assert_eq!(percentile(&ten, 0), Some(1));
}

#[test]
fn an_empty_input_gives_zeros_and_nothing() {
    let m = metrics(&[], &[]);
    assert_eq!(m.since, NOW - 10 * DAY);
    assert_eq!(m.merged, 0);
    let weeks: Vec<(&str, u32)> = m
        .throughput
        .iter()
        .map(|w| (w.week.as_str(), w.merged))
        .collect();
    assert_eq!(weeks, [("2026-W48", 0), ("2026-W49", 0)]);
    let none = Spread {
        count: 0,
        p50: None,
        p90: None,
    };
    assert_eq!(m.pr_to_merge, none);
    assert_eq!(m.issue_to_merge, none);
    assert!(m.ci.is_empty());
    assert_eq!((m.flake.pairs, m.flake.flaky, m.flake.rate), (0, 0, None));
    assert_eq!(m.main_red.count, 0);
    assert!(m.main_red.shas.is_empty());
    assert_eq!(m.main_cancelled, 0);
    assert_eq!(
        (
            m.prs_per_issue.issues,
            m.prs_per_issue.linked,
            m.prs_per_issue.unlinked,
            m.prs_per_issue.ratio
        ),
        (0, 0, 0, None)
    );
    assert_eq!(
        (m.follow_ups.count, m.follow_ups.of, m.follow_ups.rate),
        (0, 0, None)
    );
    assert_eq!(m.follow_ups.window_days, 14);
}

#[test]
fn throughput_fills_every_week_across_a_year_boundary() {
    let now = at(2027, 1, 6, 12);
    let pulls = [
        MergedPull {
            number: 1,
            created: at(2026, 12, 16, 0),
            merged: at(2026, 12, 17, 9),
            closes: vec![],
        },
        MergedPull {
            number: 2,
            created: at(2026, 12, 30, 0),
            merged: at(2027, 1, 1, 9),
            closes: vec![],
        },
        MergedPull {
            number: 3,
            created: at(2027, 1, 4, 0),
            merged: at(2027, 1, 5, 9),
            closes: vec![],
        },
        MergedPull {
            number: 4,
            created: at(2027, 1, 5, 0),
            merged: at(2027, 1, 6, 8),
            closes: vec![],
        },
        MergedPull {
            number: 5,
            created: at(2026, 12, 1, 0),
            merged: at(2026, 12, 10, 9),
            closes: vec![],
        },
    ];
    let issues = BTreeMap::new();
    let m = compute(&Input {
        now,
        days: 21,
        branch: "main",
        pulls: &pulls,
        runs: &[],
        issues: &issues,
    });
    assert_eq!(m.since, now - 21 * DAY);
    let weeks: Vec<(&str, u32)> = m
        .throughput
        .iter()
        .map(|w| (w.week.as_str(), w.merged))
        .collect();
    assert_eq!(
        weeks,
        [
            ("2026-W51", 1),
            ("2026-W52", 0),
            ("2026-W53", 1),
            ("2027-W01", 2)
        ]
    );
    assert_eq!(m.merged, 4);
}

#[test]
fn pulls_and_runs_before_the_window_are_ignored() {
    let old_pull = MergedPull {
        number: 9,
        created: NOW - 40 * DAY,
        merged: NOW - 11 * DAY,
        closes: vec![3],
    };
    let mut old_run = run(1, "rust", "a", "failure");
    old_run.created = NOW - 11 * DAY;
    old_run.started = old_run.created;
    old_run.updated = old_run.created + 60;
    let m = metrics(&[old_pull], &[old_run]);
    assert_eq!(m.merged, 0);
    assert_eq!(m.pr_to_merge.count, 0);
    assert_eq!(m.prs_per_issue.linked, 0);
    assert!(m.ci.is_empty());
    assert_eq!(m.flake.pairs, 0);
    assert_eq!(m.main_red.count, 0);
}

#[test]
fn a_window_is_capped_and_cannot_underflow() {
    let issues = BTreeMap::new();
    let m = compute(&Input {
        now: 1000,
        days: u32::MAX,
        branch: "main",
        pulls: &[],
        runs: &[],
        issues: &issues,
    });
    assert_eq!(m.since, 0);
    assert!(m.throughput.len() < 600);
}

#[test]
fn pull_and_issue_times_are_spread() {
    let pulls = [
        pull(1, 5000, 4000, &[7]),
        pull(2, 4000, 3000, &[8, 9]),
        pull(3, 3000, 1000, &[]),
        pull(4, 9000, 500, &[10]),
    ];
    let mut issues = BTreeMap::new();
    issues.insert(7, NOW - 14_000);
    issues.insert(9, NOW - 9000);
    let m = with_issues(&pulls, &[], &issues);
    assert_eq!(
        m.pr_to_merge,
        Spread {
            count: 4,
            p50: Some(1000),
            p90: Some(8500)
        }
    );
    assert_eq!(
        m.issue_to_merge,
        Spread {
            count: 2,
            p50: Some(6000),
            p90: Some(10_000)
        }
    );
}

#[test]
fn a_pull_merged_before_it_was_created_counts_as_zero() {
    let backwards = MergedPull {
        number: 1,
        created: NOW - 100,
        merged: NOW - 200,
        closes: vec![],
    };
    let m = metrics(&[backwards], &[]);
    assert_eq!(m.pr_to_merge.p50, Some(0));
}

#[test]
fn ci_is_per_workflow_and_ignores_runs_that_did_not_finish_normally() {
    let backwards = Run {
        updated: NOW - 2000,
        ..run(7, "rust", "e", "success")
    };
    let runs = [
        lasting(run(1, "rust", "a", "success"), 100),
        lasting(run(2, "rust", "b", "failure"), 300),
        lasting(run(3, "rust", "c", "cancelled"), 5),
        lasting(run(4, "rust", "d", "timed_out"), 50),
        lasting(run(5, "guard", "a", "success"), 10),
        lasting(run(6, "guard", "b", "skipped"), 1),
        backwards,
        Run {
            conclusion: None,
            ..lasting(run(8, "guard", "c", "success"), 9)
        },
    ];
    let m = metrics(&[], &runs);
    let ci: Vec<(&str, u32, u64, u64)> =
        m.ci.iter()
            .map(|c| (c.workflow.as_str(), c.runs, c.p50, c.p90))
            .collect();
    assert_eq!(ci, [("guard", 1, 10, 10), ("rust", 2, 100, 300)]);
}

#[test]
fn a_failure_followed_by_a_success_is_a_flake() {
    let runs = [
        run(1, "rust", "a", "failure"),
        run(2, "rust", "a", "success"),
    ];
    let flake = metrics(&[], &runs).flake;
    assert_eq!((flake.pairs, flake.flaky, flake.rate), (1, 1, Some(1.0)));
}

#[test]
fn a_success_on_a_later_attempt_is_a_flake() {
    let retried = Run {
        attempt: 2,
        ..run(1, "rust", "a", "success")
    };
    let flake = metrics(&[], &[retried]).flake;
    assert_eq!((flake.pairs, flake.flaky), (1, 1));
}

#[test]
fn a_failure_alone_or_a_success_alone_is_not_a_flake() {
    let failure = metrics(&[], &[run(1, "rust", "a", "failure")]).flake;
    assert_eq!(
        (failure.pairs, failure.flaky, failure.rate),
        (1, 0, Some(0.0))
    );
    let success = metrics(&[], &[run(1, "rust", "a", "success")]).flake;
    assert_eq!(
        (success.pairs, success.flaky, success.rate),
        (1, 0, Some(0.0))
    );
}

#[test]
fn a_success_before_a_failure_is_not_a_flake() {
    let runs = [
        run(1, "rust", "a", "success"),
        run(2, "rust", "a", "failure"),
    ];
    assert_eq!(metrics(&[], &runs).flake.flaky, 0);
}

#[test]
fn flake_order_is_creation_time_then_id() {
    let late_failure = Run {
        created: NOW - 500,
        started: NOW - 500,
        updated: NOW - 440,
        ..run(1, "rust", "a", "failure")
    };
    let early_success = Run {
        created: NOW - 600,
        started: NOW - 600,
        updated: NOW - 540,
        ..run(2, "rust", "a", "success")
    };
    assert_eq!(
        metrics(&[], &[late_failure.clone(), early_success.clone()])
            .flake
            .flaky,
        0
    );
    let same_time_success = Run {
        created: late_failure.created,
        ..run(2, "rust", "a", "success")
    };
    assert_eq!(
        metrics(&[], &[late_failure, same_time_success]).flake.flaky,
        1
    );
}

#[test]
fn runs_that_never_succeed_or_fail_make_no_pair() {
    let runs = [
        run(1, "rust", "a", "cancelled"),
        run(2, "rust", "b", "skipped"),
    ];
    let flake = metrics(&[], &runs).flake;
    assert_eq!((flake.pairs, flake.flaky, flake.rate), (0, 0, None));
}

#[test]
fn flake_rate_is_rounded_to_four_places() {
    let runs = [
        run(1, "rust", "a", "failure"),
        run(2, "rust", "a", "success"),
        run(3, "rust", "b", "success"),
        run(4, "rust", "c", "success"),
    ];
    let flake = metrics(&[], &runs).flake;
    assert_eq!((flake.pairs, flake.flaky), (3, 1));
    assert_eq!(flake.rate, Some(0.3333));
}

#[test]
fn flake_pairs_are_per_workflow_and_sha() {
    let runs = [
        run(1, "rust", "a", "failure"),
        run(2, "guard", "a", "success"),
        run(3, "rust", "b", "failure"),
        run(4, "rust", "b", "failure"),
    ];
    let flake = metrics(&[], &runs).flake;
    assert_eq!((flake.pairs, flake.flaky), (3, 0));
}

#[test]
fn main_red_looks_at_the_latest_run_of_each_workflow() {
    let runs = [
        run(1, "rust", "aaaaaaaaaaaa-red", "failure"),
        run(2, "rust", "aaaaaaaaaaaa-red", "success"),
        run(3, "rust", "bbbbbbbbbbbb-red", "success"),
        run(4, "rust", "bbbbbbbbbbbb-red", "failure"),
        run(5, "guard", "bbbbbbbbbbbb-red", "success"),
        run(6, "rust", "cccccccccccc-red", "timed_out"),
        run(7, "rust", "dddddddddddd-red", "startup_failure"),
        run(8, "rust", "eeeeeeeeeeee-ok", "failure"),
        run(9, "rust", "eeeeeeeeeeee-ok", "cancelled"),
    ];
    let main_red = metrics(&[], &runs).main_red;
    assert_eq!(main_red.count, 3);
    assert_eq!(
        main_red.shas,
        ["bbbbbbbbbbbb", "cccccccccccc", "dddddddddddd"]
    );
}

#[test]
fn main_red_ignores_other_events_and_other_branches() {
    let runs = [
        Run {
            event: "pull_request".into(),
            ..run(1, "rust", "aaaaaaaaaaaa", "failure")
        },
        Run {
            branch: "dev".into(),
            ..run(2, "rust", "bbbbbbbbbbbb", "failure")
        },
        Run {
            event: "schedule".into(),
            ..run(3, "rust", "cccccccccccc", "failure")
        },
    ];
    let m = metrics(&[], &runs);
    assert_eq!(m.main_red.count, 0);
    assert!(m.main_red.shas.is_empty());
}

#[test]
fn main_red_breaks_a_time_tie_by_id() {
    let failing = Run {
        created: NOW - 300,
        started: NOW - 300,
        ..run(10, "rust", "aaaaaaaaaaaa", "failure")
    };
    let passing = Run {
        created: NOW - 300,
        started: NOW - 300,
        ..run(11, "rust", "aaaaaaaaaaaa", "success")
    };
    assert_eq!(
        metrics(&[], &[failing.clone(), passing.clone()])
            .main_red
            .count,
        0
    );
    let later_failure = Run { id: 12, ..failing };
    assert_eq!(metrics(&[], &[later_failure, passing]).main_red.count, 1);
}

#[test]
fn main_red_lists_at_most_twenty_shas_but_counts_all() {
    let runs: Vec<Run> = (0..25)
        .map(|n| run(n + 1, "rust", &format!("sha{n:02}"), "failure"))
        .collect();
    let main_red = metrics(&[], &runs).main_red;
    assert_eq!(main_red.count, 25);
    assert_eq!(main_red.shas.len(), 20);
    assert_eq!(main_red.shas.first().map(String::as_str), Some("sha00"));
    assert_eq!(main_red.shas.last().map(String::as_str), Some("sha19"));
}

#[test]
fn cancelled_counts_only_pushes_to_the_branch() {
    let runs = [
        run(1, "rust", "a", "cancelled"),
        run(2, "guard", "a", "cancelled"),
        Run {
            event: "pull_request".into(),
            ..run(3, "rust", "b", "cancelled")
        },
        Run {
            branch: "dev".into(),
            ..run(4, "rust", "c", "cancelled")
        },
        run(5, "rust", "d", "success"),
    ];
    assert_eq!(metrics(&[], &runs).main_cancelled, 2);
}

#[test]
fn prs_per_issue_counts_two_prs_that_close_one_issue() {
    let pulls = [
        pull(1, 900, 800, &[5]),
        pull(2, 700, 600, &[5]),
        pull(3, 500, 400, &[]),
        pull(4, 300, 200, &[6, 5]),
    ];
    let per_issue = metrics(&pulls, &[]).prs_per_issue;
    assert_eq!(
        (per_issue.issues, per_issue.linked, per_issue.unlinked),
        (2, 3, 1)
    );
    assert_eq!(per_issue.ratio, Some(1.5));
}

#[test]
fn prs_per_issue_without_links_has_no_ratio() {
    let pulls = [pull(1, 900, 800, &[]), pull(2, 700, 600, &[])];
    let per_issue = metrics(&pulls, &[]).prs_per_issue;
    assert_eq!(
        (
            per_issue.issues,
            per_issue.linked,
            per_issue.unlinked,
            per_issue.ratio
        ),
        (0, 0, 2, None)
    );
}

fn merged_days_ago(number: u64, days_ago: u64, closes: &[u64]) -> MergedPull {
    MergedPull {
        number,
        created: NOW - days_ago * DAY - 3600,
        merged: NOW - days_ago * DAY,
        closes: closes.to_vec(),
    }
}

fn long_window(pulls: &[MergedPull]) -> Metrics {
    let issues = BTreeMap::new();
    compute(&Input {
        now: NOW,
        days: 60,
        branch: "main",
        pulls,
        runs: &[],
        issues: &issues,
    })
}

#[test]
fn follow_ups_are_inside_fourteen_days_only() {
    let pulls = [
        merged_days_ago(1, 50, &[1]),
        merged_days_ago(2, 36, &[1]),
        merged_days_ago(3, 35, &[2]),
        merged_days_ago(4, 34, &[2]),
        merged_days_ago(5, 20, &[1]),
    ];
    let follow_ups = long_window(&pulls).follow_ups;
    assert_eq!(
        (
            follow_ups.count,
            follow_ups.of,
            follow_ups.rate,
            follow_ups.window_days
        ),
        (2, 5, Some(0.4), 14)
    );
}

#[test]
fn follow_ups_just_outside_the_window_do_not_count() {
    let pulls = [
        merged_days_ago(1, 40, &[1]),
        MergedPull {
            merged: NOW - 40 * DAY + 14 * DAY + 1,
            ..merged_days_ago(2, 26, &[1])
        },
    ];
    assert_eq!(long_window(&pulls).follow_ups.count, 0);
}

#[test]
fn follow_ups_order_equal_times_by_number() {
    let first = merged_days_ago(11, 5, &[3]);
    let second = merged_days_ago(10, 5, &[3]);
    let unrelated = merged_days_ago(12, 5, &[4]);
    let follow_ups = long_window(&[first, second, unrelated]).follow_ups;
    assert_eq!((follow_ups.count, follow_ups.of), (1, 3));
}

#[test]
fn pulls_without_links_are_never_follow_ups() {
    let pulls = [merged_days_ago(1, 5, &[]), merged_days_ago(2, 4, &[])];
    assert_eq!(long_window(&pulls).follow_ups.count, 0);
}

#[test]
fn metrics_serialize_in_camel_case_and_read_back() {
    let m = metrics(
        &[pull(1, 900, 800, &[5])],
        &[run(1, "rust", "a", "failure")],
    );
    let value = serde_json::to_value(&m).expect("to json");
    for key in [
        "since",
        "throughput",
        "merged",
        "prToMerge",
        "issueToMerge",
        "ci",
        "flake",
        "mainRed",
        "mainCancelled",
        "prsPerIssue",
        "followUps",
    ] {
        assert!(value.get(key).is_some(), "{key}");
    }
    assert_eq!(value["followUps"]["windowDays"], 14);
    let back: Metrics = serde_json::from_value(value).expect("from json");
    assert_eq!(back, m);
}

mod fixtures {
    use super::*;
    use crate::delivery::config;
    use crate::delivery::source::Source;
    use crate::github::{FakeGitHub, Repo};
    use std::collections::BTreeSet;

    const REPO: &str = include_str!("../../tests/fixtures/github/delivery_repo.json");
    const PULLS: &str = include_str!("../../tests/fixtures/github/delivery_pulls.json");
    const RUNS: &str = include_str!("../../tests/fixtures/github/delivery_runs.json");
    const ISSUE: &str = include_str!("../../tests/fixtures/github/delivery_issue.json");
    const CONFIG: &str = include_str!("../../tests/fixtures/github/delivery_config.json");

    fn fake() -> FakeGitHub {
        let gh = FakeGitHub::fake();
        gh.transport()
            .ok("repos/octo/hello", REPO, None)
            .ok("repos/octo/hello/pulls", PULLS, None)
            .ok("repos/octo/hello/actions/runs", RUNS, None)
            .ok("repos/octo/hello/issues/7", ISSUE, None)
            .status("repos/octo/hello/issues/5", 404, &[])
            .ok(
                "repos/octo/hello/contents/.notchling/delivery.json",
                CONFIG,
                None,
            );
        gh
    }

    #[test]
    fn the_recorded_replies_give_the_hand_checked_numbers() {
        let gh = fake();
        let repo = Repo::parse("octo/hello").expect("repo");
        let branch = gh.default_branch(&repo).expect("branch");
        assert_eq!(branch, "main");
        let since = NOW - 10 * DAY;

        let pulls = gh.merged_pulls(&repo, &branch, since).expect("pulls");
        assert!(!pulls.truncated);
        let numbers: Vec<u64> = pulls.value.iter().map(|p| p.number).collect();
        assert_eq!(numbers, [50, 49, 46, 47, 45, 44, 43]);

        let runs = gh.runs(&repo, since).expect("runs");
        assert!(!runs.truncated);
        assert_eq!(runs.value.len(), 24);

        let wanted: BTreeSet<u64> = pulls.value.iter().flat_map(|p| p.closes.clone()).collect();
        assert_eq!(wanted, BTreeSet::from([5, 7]));
        let mut issues = BTreeMap::new();
        for number in wanted {
            if let Some(created) = gh.issue_created(&repo, number).expect("issue") {
                issues.insert(number, created);
            }
        }
        assert_eq!(issues, BTreeMap::from([(7, at(2026, 11, 28, 9))]));

        let m = compute(&Input {
            now: NOW,
            days: 10,
            branch: &branch,
            pulls: &pulls.value,
            runs: &runs.value,
            issues: &issues,
        });

        assert_eq!(m.since, since);
        assert_eq!(m.merged, 7);
        let weeks: Vec<(&str, u32)> = m
            .throughput
            .iter()
            .map(|w| (w.week.as_str(), w.merged))
            .collect();
        assert_eq!(weeks, [("2026-W48", 2), ("2026-W49", 5)]);
        assert_eq!(
            m.pr_to_merge,
            Spread {
                count: 7,
                p50: Some(7200),
                p90: Some(93_600)
            }
        );
        assert_eq!(
            m.issue_to_merge,
            Spread {
                count: 2,
                p50: Some(439_200),
                p90: Some(608_400)
            }
        );
        let ci: Vec<(&str, u32, u64, u64)> =
            m.ci.iter()
                .map(|c| (c.workflow.as_str(), c.runs, c.p50, c.p90))
                .collect();
        assert_eq!(ci, [("guard", 9, 180, 300), ("rust", 12, 900, 1500)]);
        assert_eq!(
            (m.flake.pairs, m.flake.flaky, m.flake.rate),
            (19, 3, Some(0.1579))
        );
        assert_eq!(m.main_red.count, 1);
        assert_eq!(m.main_red.shas, ["2b2b2b2b2b2b"]);
        assert_eq!(m.main_cancelled, 1);
        assert_eq!(
            (
                m.prs_per_issue.issues,
                m.prs_per_issue.linked,
                m.prs_per_issue.unlinked,
                m.prs_per_issue.ratio
            ),
            (2, 4, 3, Some(2.0))
        );
        assert_eq!(
            (m.follow_ups.count, m.follow_ups.of, m.follow_ups.rate),
            (2, 7, Some(0.2857))
        );
    }

    #[test]
    fn the_recorded_config_is_the_one_the_parser_accepts() {
        let gh = fake();
        let repo = Repo::parse("octo/hello").expect("repo");
        let text = gh
            .config_text(&repo, "main")
            .expect("config")
            .expect("present");
        assert_eq!(text, CONFIG);
        assert!(config::parse(&text).is_ok());
    }
}
