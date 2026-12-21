use super::date::{iso_week, week_start, DAY};
use super::model::{MergedPull, Run};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_DAYS: u32 = 3660;
const FOLLOW_UP_DAYS: u32 = 14;
const SHA_SHORT: usize = 12;
const SHAS_MAX: usize = 20;

pub struct Input<'a> {
    pub now: u64,
    pub days: u32,
    pub branch: &'a str,
    pub pulls: &'a [MergedPull],
    pub runs: &'a [Run],
    pub issues: &'a BTreeMap<u64, u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Week {
    pub week: String,
    pub merged: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Spread {
    pub count: u32,
    pub p50: Option<u64>,
    pub p90: Option<u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowCi {
    pub workflow: String,
    pub runs: u32,
    pub p50: u64,
    pub p90: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Flake {
    pub pairs: u32,
    pub flaky: u32,
    pub rate: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MainRed {
    pub count: u32,
    pub shas: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PerIssue {
    pub issues: u32,
    pub linked: u32,
    pub unlinked: u32,
    pub ratio: Option<f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FollowUps {
    pub count: u32,
    pub of: u32,
    pub rate: Option<f64>,
    pub window_days: u32,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub since: u64,
    pub throughput: Vec<Week>,
    pub merged: u32,
    pub pr_to_merge: Spread,
    pub issue_to_merge: Spread,
    pub ci: Vec<WorkflowCi>,
    pub flake: Flake,
    pub main_red: MainRed,
    pub main_cancelled: u32,
    pub prs_per_issue: PerIssue,
    pub follow_ups: FollowUps,
}

pub fn percentile(sorted: &[u64], p: u32) -> Option<u64> {
    if sorted.is_empty() {
        return None;
    }
    let n = sorted.len();
    let rank = (p as usize * n).div_ceil(100).clamp(1, n);
    sorted.get(rank - 1).copied()
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn ratio(part: usize, whole: usize) -> Option<f64> {
    (whole > 0).then(|| round4(part as f64 / whole as f64))
}

fn spread(mut samples: Vec<u64>) -> Spread {
    samples.sort_unstable();
    Spread {
        count: count(samples.len()),
        p50: percentile(&samples, 50),
        p90: percentile(&samples, 90),
    }
}

fn throughput(since: u64, now: u64, pulls: &[&MergedPull]) -> Vec<Week> {
    let mut by_week: BTreeMap<String, u32> = BTreeMap::new();
    for pull in pulls {
        *by_week.entry(iso_week(pull.merged)).or_default() += 1;
    }
    let last = week_start(now);
    let mut weeks = Vec::new();
    let mut start = week_start(since);
    while start <= last {
        let week = iso_week(start);
        let merged = by_week.get(&week).copied().unwrap_or(0);
        weeks.push(Week { week, merged });
        start += 7 * DAY;
    }
    weeks
}

fn issue_samples(pulls: &[&MergedPull], issues: &BTreeMap<u64, u64>) -> Vec<u64> {
    pulls
        .iter()
        .filter_map(|pull| {
            let created = pull.closes.iter().find_map(|n| issues.get(n))?;
            Some(pull.merged.saturating_sub(*created))
        })
        .collect()
}

fn counted(run: &Run) -> bool {
    matches!(run.conclusion.as_deref(), Some("success" | "failure"))
}

fn ci(runs: &[&Run]) -> Vec<WorkflowCi> {
    let mut by_workflow: BTreeMap<&str, Vec<u64>> = BTreeMap::new();
    for run in runs.iter().filter(|r| counted(r) && r.updated >= r.started) {
        by_workflow
            .entry(run.workflow.as_str())
            .or_default()
            .push(run.updated - run.started);
    }
    by_workflow
        .into_iter()
        .map(|(workflow, mut durations)| {
            durations.sort_unstable();
            WorkflowCi {
                workflow: workflow.to_string(),
                runs: count(durations.len()),
                p50: percentile(&durations, 50).unwrap_or(0),
                p90: percentile(&durations, 90).unwrap_or(0),
            }
        })
        .collect()
}

fn flake(runs: &[&Run]) -> Flake {
    let mut groups: BTreeMap<(&str, &str), Vec<&Run>> = BTreeMap::new();
    for run in runs.iter().copied().filter(|r| counted(r)) {
        groups
            .entry((run.workflow.as_str(), run.sha.as_str()))
            .or_default()
            .push(run);
    }
    let pairs = groups.len();
    let mut flaky = 0;
    for group in groups.values_mut() {
        group.sort_by_key(|r| (r.created, r.id));
        let retried = group
            .iter()
            .any(|r| r.conclusion.as_deref() == Some("success") && r.attempt > 1);
        let failed_then_passed = group.iter().enumerate().any(|(i, failed)| {
            failed.conclusion.as_deref() == Some("failure")
                && group[i + 1..]
                    .iter()
                    .any(|r| r.id != failed.id && r.conclusion.as_deref() == Some("success"))
        });
        if retried || failed_then_passed {
            flaky += 1;
        }
    }
    Flake {
        pairs: count(pairs),
        flaky: count(flaky),
        rate: ratio(flaky, pairs),
    }
}

fn on_branch<'a>(runs: &'a [&'a Run], branch: &'a str) -> impl Iterator<Item = &'a Run> + 'a {
    runs.iter()
        .copied()
        .filter(move |r| r.branch == branch && r.event == "push")
}

fn main_red(runs: &[&Run], branch: &str) -> MainRed {
    let mut latest: BTreeMap<(&str, &str), &Run> = BTreeMap::new();
    for run in on_branch(runs, branch) {
        let key = (run.sha.as_str(), run.workflow.as_str());
        let newer = latest
            .get(&key)
            .is_none_or(|old| (run.created, run.id) > (old.created, old.id));
        if newer {
            latest.insert(key, run);
        }
    }
    let red: BTreeSet<String> = latest
        .into_iter()
        .filter(|(_, run)| {
            matches!(
                run.conclusion.as_deref(),
                Some("failure" | "timed_out" | "startup_failure")
            )
        })
        .map(|((sha, _), _)| sha.chars().take(SHA_SHORT).collect())
        .collect();
    MainRed {
        count: count(red.len()),
        shas: red.into_iter().take(SHAS_MAX).collect(),
    }
}

fn main_cancelled(runs: &[&Run], branch: &str) -> u32 {
    count(
        on_branch(runs, branch)
            .filter(|r| r.conclusion.as_deref() == Some("cancelled"))
            .count(),
    )
}

fn per_issue(pulls: &[&MergedPull]) -> PerIssue {
    let linked = pulls.iter().filter(|p| !p.closes.is_empty()).count();
    let mut issues: BTreeSet<u64> = BTreeSet::new();
    for pull in pulls {
        issues.extend(pull.closes.iter().copied());
    }
    PerIssue {
        issues: count(issues.len()),
        linked: count(linked),
        unlinked: count(pulls.len() - linked),
        ratio: ratio(linked, issues.len()),
    }
}

fn follow_ups(pulls: &[&MergedPull]) -> FollowUps {
    let mut ordered: Vec<&MergedPull> = pulls.to_vec();
    ordered.sort_by_key(|p| (p.merged, p.number));
    let window = u64::from(FOLLOW_UP_DAYS) * DAY;
    let mut found = 0;
    for (i, pull) in ordered.iter().enumerate() {
        let follows = ordered[..i]
            .iter()
            .rev()
            .take_while(|earlier| pull.merged - earlier.merged <= window)
            .any(|earlier| pull.closes.iter().any(|n| earlier.closes.contains(n)));
        if follows {
            found += 1;
        }
    }
    FollowUps {
        count: found,
        of: count(ordered.len()),
        rate: ratio(found as usize, ordered.len()),
        window_days: FOLLOW_UP_DAYS,
    }
}

pub fn compute(input: &Input) -> Metrics {
    let days = input.days.min(MAX_DAYS);
    let since = input.now.saturating_sub(u64::from(days) * DAY);
    let pulls: Vec<&MergedPull> = input.pulls.iter().filter(|p| p.merged >= since).collect();
    let runs: Vec<&Run> = input.runs.iter().filter(|r| r.created >= since).collect();
    let pr_samples = pulls
        .iter()
        .map(|p| p.merged.saturating_sub(p.created))
        .collect();
    Metrics {
        since,
        throughput: throughput(since, input.now, &pulls),
        merged: count(pulls.len()),
        pr_to_merge: spread(pr_samples),
        issue_to_merge: spread(issue_samples(&pulls, input.issues)),
        ci: ci(&runs),
        flake: flake(&runs),
        main_red: main_red(&runs, input.branch),
        main_cancelled: main_cancelled(&runs, input.branch),
        prs_per_issue: per_issue(&pulls),
        follow_ups: follow_ups(&pulls),
    }
}
