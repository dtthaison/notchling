use super::super::checks::{rank, CheckRun, CheckState};
use super::super::host::{HostError, Reran};
use super::super::landed::Look;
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

fn time(row: &Value, key: &str) -> u64 {
    timestamp(text(row, key)).unwrap_or(0)
}

fn id_of(row: &Value) -> u64 {
    row.get("id").and_then(Value::as_u64).unwrap_or(0)
}

pub(super) fn check_rows(api: &Api<'_>, sha: &str) -> Result<Vec<Value>, HostError> {
    sha_ok(sha)?;
    let tail = format!("/commits/{sha}/check-runs?filter=all");
    let mut rows = api.pages_all(&tail, Some("check_runs"), MAX_PAGES)?;
    rows.sort_by_key(id_of);
    Ok(rows)
}

pub(super) fn succeeded_by(
    api: &Api<'_>,
    sha: &str,
    name: &str,
    app: u64,
) -> Result<bool, HostError> {
    let rows = check_rows(api, sha)?;
    let mut latest: Option<&Value> = None;
    for row in &rows {
        if text(row, "name") == name && row["app"]["id"].as_u64() == Some(app) {
            latest = Some(row);
        }
    }
    Ok(latest.is_some_and(|row| check_state(row) == CheckState::Success))
}

pub(super) struct Sighting {
    pub name: String,
    pub source: Option<u64>,
    pub state: CheckState,
    pub started: u64,
    pub done: u64,
}

struct Source {
    actions: bool,
    state: CheckState,
    rows: u32,
    rerun_at: u64,
    done: u64,
}

fn failing(state: CheckState) -> bool {
    rank(state) == 0
}

fn still_runs(rows: &[Sighting]) -> bool {
    let mut latest: BTreeMap<(&str, u64), CheckState> = BTreeMap::new();
    for row in rows {
        if let Some(run) = row.source.filter(|run| *run != 0) {
            latest.insert((row.name.as_str(), run), row.state);
        }
    }
    latest.values().any(|state| rank(*state) == 1)
}

fn merged(name: &str, sources: &[Source]) -> CheckRun {
    let reruns = || sources.iter().filter(|s| s.actions && s.rows > 1);
    let attempt = reruns().map(|s| s.rows).max().unwrap_or(1);
    let since = reruns().map(|s| s.rerun_at).min().unwrap_or(0);
    let over = reruns().all(|s| rank(s.state) != 1);
    let last_word = |s: &Source| !s.actions || s.rows > 1 || over || s.done == 0 || s.done >= since;
    let state = sources
        .iter()
        .map(|s| s.state)
        .min_by_key(|state| rank(*state))
        .unwrap_or(CheckState::Queued);
    let waits = failing(state) && !sources.iter().any(|s| failing(s.state) && last_word(s));
    CheckRun {
        name: name.to_string(),
        state,
        attempt: if waits { 1 } else { attempt },
    }
}

pub(super) fn per_name(seen: &[Sighting]) -> Vec<CheckRun> {
    let mut sources: BTreeMap<(&str, Option<u64>), Source> = BTreeMap::new();
    for row in seen {
        let source = sources
            .entry((row.name.as_str(), row.source))
            .or_insert(Source {
                actions: row.source.is_some_and(|id| id != 0),
                state: row.state,
                rows: 0,
                rerun_at: 0,
                done: 0,
            });
        source.state = row.state;
        source.done = row.done;
        source.rows += 1;
        if source.rows == 2 {
            source.rerun_at = row.started;
        }
    }
    let mut names: BTreeMap<&str, Vec<Source>> = BTreeMap::new();
    for ((name, _), source) in sources {
        names.entry(name).or_default().push(source);
    }
    names
        .iter()
        .map(|(name, sources)| merged(name, sources))
        .collect()
}

fn sighting(row: &Value) -> Sighting {
    Sighting {
        name: text(row, "name").to_string(),
        source: Some(run_id(text(row, "details_url"))),
        state: check_state(row),
        started: time(row, "started_at"),
        done: time(row, "completed_at"),
    }
}

fn statuses(api: &Api<'_>, sha: &str) -> Result<Vec<Sighting>, HostError> {
    let mut named = BTreeSet::new();
    let mut all = Vec::new();
    for row in api.pages_all(&format!("/commits/{sha}/statuses"), None, MAX_PAGES)? {
        let name = text(&row, "context").to_string();
        if !named.insert(name.clone()) {
            continue;
        }
        let done = time(&row, "updated_at");
        all.push(Sighting {
            name,
            source: None,
            state: status_state(&row),
            started: done,
            done,
        });
    }
    Ok(all)
}

pub(super) fn seen(api: &Api<'_>, sha: &str) -> Result<Seen, HostError> {
    let mut all: Vec<Sighting> = check_rows(api, sha)?.iter().map(sighting).collect();
    all.extend(statuses(api, sha)?);
    Ok(Seen {
        runs: per_name(&all),
        last_done: all.iter().map(|s| s.done).max().unwrap_or(0),
    })
}

fn was_cancelled(api: &Api<'_>, run: u64) -> Result<bool, HostError> {
    let row = api.get(&format!("/actions/runs/{run}"))?;
    Ok(text(&row, "conclusion") == "cancelled")
}

pub(super) fn look(
    api: &Api<'_>,
    sha: &str,
    mark: u64,
    names: &[String],
) -> Result<Look, HostError> {
    let rows = check_rows(api, sha)?;
    let mut all: Vec<Sighting> = rows
        .iter()
        .filter(|row| id_of(row) > mark)
        .map(sighting)
        .collect();
    let again = all.iter().map(|row| row.name.clone()).collect();
    let failed: BTreeSet<u64> = all
        .iter()
        .filter(|row| row.state == CheckState::Failure && names.contains(&row.name))
        .filter_map(|row| row.source.filter(|run| *run != 0))
        .collect();
    for run in failed {
        if was_cancelled(api, run)? {
            for row in all.iter_mut().filter(|row| row.source == Some(run)) {
                if failing(row.state) {
                    row.state = CheckState::Cancelled;
                }
            }
        }
    }
    let busy = still_runs(&all);
    let last_done = all.iter().map(|row| row.done).max().unwrap_or(0);
    let statuses = statuses(api, sha)?;
    let posted = statuses
        .iter()
        .map(|row| (row.name.clone(), row.done))
        .collect();
    all.extend(statuses);
    Ok(Look {
        runs: per_name(&all),
        again,
        posted,
        busy,
        last_id: rows.last().map_or(mark, id_of).max(mark),
        last_done,
    })
}

pub(super) fn rerun(api: &Api<'_>, sha: &str, names: &[String]) -> Result<Reran, HostError> {
    ask_again(api, sha, 0, names, 1)
}

pub(super) fn rerun_since(
    api: &Api<'_>,
    sha: &str,
    mark: u64,
    names: &[String],
) -> Result<Reran, HostError> {
    ask_again(api, sha, mark, names, u32::MAX)
}

fn ask_again(
    api: &Api<'_>,
    sha: &str,
    mark: u64,
    names: &[String],
    most: u32,
) -> Result<Reran, HostError> {
    let rows = check_rows(api, sha)?;
    let mut ids = BTreeSet::new();
    let mut nothing = Vec::new();
    for name in names {
        let mut latest: BTreeMap<u64, (CheckState, u32)> = BTreeMap::new();
        let mine = |row: &&Value| id_of(row) > mark && text(row, "name") == name;
        for row in rows.iter().filter(mine) {
            let id = run_id(text(row, "details_url"));
            if id != 0 {
                let seen = latest.entry(id).or_insert((CheckState::Queued, 0));
                *seen = (check_state(row), seen.1 + 1);
            }
        }
        if latest.values().any(|(_, rows)| *rows > most) {
            continue;
        }
        let failed: Vec<u64> = latest
            .iter()
            .filter(|(_, (state, _))| failing(*state))
            .map(|(id, _)| *id)
            .collect();
        if failed.is_empty() {
            nothing.push(name.clone());
        }
        ids.extend(failed);
    }
    if !nothing.is_empty() {
        return Ok(Reran::Nothing(nothing));
    }
    for id in ids {
        api.call(
            "POST",
            &format!("/actions/runs/{id}/rerun-failed-jobs"),
            None,
        )?;
    }
    Ok(Reran::Started)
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
