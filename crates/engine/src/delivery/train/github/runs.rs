use super::super::checks::{CheckRun, CheckState};
use super::super::host::HostError;
use super::super::types::Flaky;
use super::{sha_ok, Api};
use crate::github::timestamp;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MAX_PAGES: u32 = 5;
const URL_MAX: usize = 500;

pub(super) struct Seen {
    pub runs: Vec<CheckRun>,
    pub last_done: u64,
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(super) fn run_id(url: &str) -> u64 {
    let Some((_, rest)) = url.split_once("/actions/runs/") else {
        return 0;
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

fn check_state(row: &Value) -> CheckState {
    if text(row, "status") != "completed" {
        return match text(row, "status") {
            "in_progress" => CheckState::Running,
            _ => CheckState::Queued,
        };
    }
    match text(row, "conclusion") {
        "success" | "neutral" | "skipped" => CheckState::Success,
        "cancelled" => CheckState::Cancelled,
        _ => CheckState::Failure,
    }
}

fn status_state(row: &Value) -> CheckState {
    match text(row, "state") {
        "success" => CheckState::Success,
        "pending" => CheckState::Running,
        _ => CheckState::Failure,
    }
}

fn done_at(row: &Value, key: &str) -> u64 {
    timestamp(text(row, key)).unwrap_or(0)
}

pub(super) fn check_rows(api: &Api<'_>, sha: &str) -> Result<Vec<Value>, HostError> {
    sha_ok(sha)?;
    let tail = format!("/commits/{sha}/check-runs?filter=all");
    let mut rows = api.pages_all(&tail, Some("check_runs"), MAX_PAGES)?;
    rows.sort_by_key(|row| row.get("id").and_then(Value::as_u64).unwrap_or(0));
    Ok(rows)
}

fn surface_open_runs(runs: Vec<CheckRun>, owners: &[(String, u64)]) -> Vec<CheckRun> {
    let mut latest: BTreeMap<(&str, u64), usize> = BTreeMap::new();
    for (index, (name, id)) in owners.iter().enumerate() {
        latest.insert((name.as_str(), *id), index);
    }
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for ((name, _), index) in &latest {
        by_name.entry(*name).or_default().push(*index);
    }
    let mut dropped = BTreeSet::new();
    for (name, indexes) in by_name.iter().filter(|(_, i)| i.len() > 1) {
        let worst = indexes
            .iter()
            .copied()
            .min_by_key(|i| match runs[*i].state {
                CheckState::Failure | CheckState::Cancelled => 0,
                CheckState::Queued | CheckState::Running => 1,
                CheckState::Success => 2,
            });
        let Some(worst) = worst.filter(|w| runs[*w].state != CheckState::Success) else {
            continue;
        };
        dropped.extend(
            owners
                .iter()
                .enumerate()
                .filter(|(i, (n, _))| n == name && *i != worst)
                .map(|(i, _)| i),
        );
    }
    runs.into_iter()
        .enumerate()
        .filter(|(i, _)| !dropped.contains(i))
        .map(|(_, run)| run)
        .collect()
}

pub(super) fn seen(api: &Api<'_>, sha: &str) -> Result<Seen, HostError> {
    let rows = check_rows(api, sha)?;
    let mut attempts: BTreeMap<(String, u64), u32> = BTreeMap::new();
    let mut runs = Vec::new();
    let mut owners = Vec::new();
    let mut last_done = 0;
    for row in &rows {
        let name = text(row, "name").to_string();
        let id = run_id(text(row, "details_url"));
        let attempt = attempts.entry((name.clone(), id)).or_insert(0);
        *attempt += 1;
        last_done = last_done.max(done_at(row, "completed_at"));
        owners.push((name.clone(), id));
        runs.push(CheckRun {
            name,
            state: check_state(row),
            attempt: *attempt,
        });
    }
    let mut runs = surface_open_runs(runs, &owners);
    let statuses = api.pages_all(&format!("/commits/{sha}/statuses"), None, MAX_PAGES)?;
    let mut named = BTreeSet::new();
    for row in &statuses {
        let name = text(row, "context").to_string();
        if !named.insert(name.clone()) {
            continue;
        }
        last_done = last_done.max(done_at(row, "updated_at"));
        runs.push(CheckRun {
            name,
            state: status_state(row),
            attempt: 1,
        });
    }
    Ok(Seen { runs, last_done })
}

pub(super) fn rerun(api: &Api<'_>, sha: &str, names: &[String]) -> Result<(), HostError> {
    let rows = check_rows(api, sha)?;
    let mut ids = BTreeSet::new();
    for name in names {
        let mut latest: BTreeMap<u64, &Value> = BTreeMap::new();
        for row in rows.iter().filter(|row| text(row, "name") == name) {
            latest.insert(run_id(text(row, "details_url")), row);
        }
        let failed: Vec<u64> = latest
            .iter()
            .filter(|(id, row)| **id != 0 && check_state(row) == CheckState::Failure)
            .map(|(id, _)| *id)
            .collect();
        if failed.is_empty() {
            return Err(HostError::Refused(format!(
                "no failed GitHub Actions run to re-run for {name}"
            )));
        }
        ids.extend(failed);
    }
    for id in ids {
        api.call(
            "POST",
            &format!("/actions/runs/{id}/rerun-failed-jobs"),
            None,
        )?;
    }
    Ok(())
}

fn https(url: &str) -> Option<String> {
    let ok = url.starts_with("https://")
        && url.len() <= URL_MAX
        && !url.chars().any(char::is_whitespace);
    ok.then(|| url.to_string())
}

pub(super) fn diagnose(
    api: &Api<'_>,
    sha: &str,
    names: &[String],
) -> Result<Vec<Flaky>, HostError> {
    let rows = check_rows(api, sha)?;
    let mut flaky = Vec::new();
    for name in names {
        let same: Vec<&Value> = rows
            .iter()
            .filter(|row| text(row, "name") == name)
            .collect();
        let Some(last) = same.last() else { continue };
        let failed = same
            .iter()
            .find(|row| check_state(row) == CheckState::Failure);
        if check_state(last) != CheckState::Success {
            continue;
        }
        let Some(failed) = failed else { continue };
        let evidence: Vec<String> = [failed, last]
            .iter()
            .filter_map(|row| https(text(row, "details_url")))
            .collect();
        flaky.push(Flaky {
            test: name.clone(),
            check: name.clone(),
            os: None,
            evidence,
        });
    }
    Ok(flaky)
}
