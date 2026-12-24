use super::super::checks::{judge, Checks};
use super::super::host::{HostError, GONE};
use super::super::types::{Member, ReadyPull, Standing};
use super::gate::{gate, Rules};
use super::{branch_checked, refs, runs, sha_ok, Api, TOO_MANY};
use crate::delivery::config::Config;
use crate::delivery::shadow::End;
use crate::github::{timestamp, Error};
use serde_json::Value;
use std::collections::BTreeMap;

pub const HOLD_LABEL: &str = "notchling:hold";
pub const PRIORITY_LABEL: &str = "notchling:priority";
const PULL_PAGES: u32 = 5;
const SMALL_PAGES: u32 = 3;
const TITLE_MAX: usize = 200;

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn at(row: &Value, key: &str) -> u64 {
    timestamp(text(row, key)).unwrap_or(0)
}

struct Verdict {
    by_approver: bool,
    by_reviewer: bool,
    vetoed: bool,
    at: u64,
}

fn counts(phase: u8, review: &Verdict, t0: bool, t1: bool) -> bool {
    if review.vetoed {
        return false;
    }
    review.by_approver || (phase >= 2 && t0) || (phase >= 3 && t1 && review.by_reviewer)
}

fn verdict(api: &Api<'_>, config: &Config, number: u64, head: &str) -> Result<Verdict, HostError> {
    let mut rows = api.pages_all(&format!("/pulls/{number}/reviews"), None, SMALL_PAGES)?;
    rows.sort_by_key(|row| at(row, "submitted_at"));
    let mut latest: BTreeMap<String, &Value> = BTreeMap::new();
    for row in &rows {
        if matches!(
            text(row, "state"),
            "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
        ) {
            let login = row["user"]["login"].as_str().unwrap_or_default();
            latest.insert(login.to_lowercase(), row);
        }
    }
    let approvers: Vec<String> = config.approvers.iter().map(|a| a.to_lowercase()).collect();
    let reviewer: Option<String> = config.reviewer_app.as_ref().map(|a| a.to_lowercase());
    let mut out = Verdict {
        by_approver: false,
        by_reviewer: false,
        vetoed: false,
        at: 0,
    };
    for (login, row) in latest {
        let is_approver = approvers.contains(&login);
        let is_reviewer = reviewer.as_deref() == Some(login.as_str());
        if !is_approver && !is_reviewer {
            continue;
        }
        match text(row, "state") {
            "APPROVED" if text(row, "commit_id") == head => {
                out.by_approver |= is_approver;
                out.by_reviewer |= is_reviewer;
                out.at = out.at.max(at(row, "submitted_at"));
            }
            "CHANGES_REQUESTED" => out.vetoed = true,
            _ => {}
        }
    }
    Ok(out)
}

fn base_resolvable(api: &Api<'_>, main: &str, head: &str) -> Result<bool, HostError> {
    match api.get(&format!("/compare/{main}...{head}?per_page=1")) {
        Ok(answer) => Ok(answer.get("merge_base_commit").is_some()),
        Err(Error::NotFound) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn first_in_line(api: &Api<'_>, config: &Config, number: u64) -> Result<bool, HostError> {
    let rows = api.pages_all(&format!("/issues/{number}/events"), None, SMALL_PAGES)?;
    let mut by_maintainer = false;
    for row in &rows {
        if row["label"]["name"].as_str() != Some(PRIORITY_LABEL) {
            continue;
        }
        match text(row, "event") {
            "labeled" => {
                let actor = row["actor"]["login"].as_str().unwrap_or_default();
                by_maintainer = config
                    .approvers
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(actor));
            }
            "unlabeled" => by_maintainer = false,
            _ => {}
        }
    }
    Ok(by_maintainer)
}

fn floor(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    path.starts_with(".github/")
        || path.starts_with(".claude/")
        || path.contains("/.claude/")
        || (path.starts_with(".notchling/") && path != ".notchling/quarantine.json")
        || matches!(
            name,
            "AGENTS.md"
                | "CLAUDE.md"
                | "CODEOWNERS"
                | ".gitattributes"
                | ".gitmodules"
                | "Cargo.lock"
                | "deny.toml"
                | "rust-toolchain.toml"
                | "build.rs"
        )
}

fn touches_floor(api: &Api<'_>, number: u64) -> Result<bool, HostError> {
    let rows = api.pages(&format!("/pulls/{number}/files"), None, SMALL_PAGES)?;
    let capped = rows.len() >= (SMALL_PAGES as usize) * 100;
    let hit = rows
        .iter()
        .any(|row| floor(text(row, "filename")) || floor(text(row, "previous_filename")));
    Ok(capped || hit)
}

fn candidate(api: &Api<'_>, row: &Value, branch: &str) -> Option<(ReadyPull, bool)> {
    let head = text(&row["head"], "sha");
    let same_repo =
        text(&row["head"]["repo"], "full_name").eq_ignore_ascii_case(&api.repo().full());
    let held = row["labels"]
        .as_array()
        .is_some_and(|l| l.iter().any(|l| text(l, "name") == HOLD_LABEL));
    let number = row["number"].as_u64().unwrap_or(0);
    let ok = number > 0
        && same_repo
        && !held
        && text(&row["base"], "ref") == branch
        && sha_ok(head).is_ok();
    let has_priority = row["labels"]
        .as_array()
        .is_some_and(|l| l.iter().any(|l| text(l, "name") == PRIORITY_LABEL));
    ok.then(|| {
        let title: String = text(row, "title")
            .chars()
            .filter(|c| !c.is_control())
            .take(TITLE_MAX)
            .collect();
        let pull = ReadyPull {
            number,
            title,
            head: head.to_string(),
            draft: row["draft"].as_bool().unwrap_or(false),
            approved_at_head: false,
            gate_ok: false,
            checks_green: false,
            base_resolvable: false,
            ready_at: 0,
            priority: false,
            alone: false,
            gate_why: None,
        };
        (pull, has_priority)
    })
}

fn judged(
    api: &Api<'_>,
    config: &Config,
    rules: &mut Rules<'_>,
    mut pull: ReadyPull,
    has_priority: bool,
) -> Result<ReadyPull, HostError> {
    if pull.draft {
        return Ok(pull);
    }
    let gate = gate(api, config, rules, pull.number, &pull.head)?;
    let review = verdict(api, config, pull.number, &pull.head)?;
    let t0 = gate.as_ref().is_ok_and(|g| g.t0);
    let t1 = gate.as_ref().is_ok_and(|g| g.t1);
    pull.approved_at_head = counts(config.phase, &review, t0, t1);
    pull.gate_ok = gate.is_ok();
    let seen = runs::seen(api, &pull.head)?;
    pull.checks_green = judge(&config.checks.pr, &seen.runs, 0, 1, &[]) == Checks::Green;
    pull.base_resolvable = base_resolvable(api, rules.main(), &pull.head)?;
    pull.alone = touches_floor(api, pull.number)?;
    let gate = match gate {
        Ok(gate) => gate,
        Err(why) => {
            pull.gate_why = Some(why.as_str().to_string());
            return Ok(pull);
        }
    };
    if !pull.approved_at_head || !pull.checks_green || !pull.base_resolvable {
        return Ok(pull);
    }
    pull.ready_at = review.at.max(gate.at).max(seen.last_done);
    pull.priority = has_priority
        && match first_in_line(api, config, pull.number) {
            Ok(first) => first,
            Err(HostError::Unavailable(why)) if why == TOO_MANY => false,
            Err(error) => return Err(error),
        };
    Ok(pull)
}

pub(super) fn by_person(
    api: &Api<'_>,
    config: &Config,
    member: &Member,
) -> Result<bool, HostError> {
    let review = verdict(api, config, member.number, &member.head)?;
    Ok(review.by_approver && !review.vetoed)
}

pub(super) fn end(api: &Api<'_>, number: u64) -> Result<End, HostError> {
    Ok(end_of_head(api, number)?.0)
}

pub(super) fn end_of_head(api: &Api<'_>, number: u64) -> Result<(End, String), HostError> {
    match api.get(&format!("/pulls/{number}")) {
        Ok(row) => Ok((ended(&row), text(&row["head"], "sha").to_string())),
        Err(Error::NotFound) => Ok((End::Closed, String::new())),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn ended(row: &Value) -> End {
    if text(row, "state") != "closed" {
        End::Open
    } else if row["merged"].as_bool() == Some(true) || !text(row, "merged_at").is_empty() {
        End::Merged
    } else {
        End::Closed
    }
}

fn gone(number: u64) -> Standing {
    Standing {
        number,
        open: false,
        head: String::new(),
        approved_at_head: false,
        changes_requested: false,
        mergeable: None,
    }
}

pub(super) fn recheck(
    api: &Api<'_>,
    config: &Config,
    members: &[Member],
) -> Result<Vec<Standing>, HostError> {
    let branch = config.branch.as_str();
    branch_checked(branch)?;
    let main = if config.phase >= 2 {
        Some(refs::tip(api, branch)?)
    } else {
        None
    };
    let mut rules = main.as_deref().map(Rules::new);
    let mut out = Vec::new();
    for member in members {
        let number = member.number;
        let row = match api.get(&format!("/pulls/{number}")) {
            Ok(row) => row,
            Err(Error::NotFound) => {
                out.push(gone(number));
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let head = text(&row["head"], "sha").to_string();
        let open = text(&row, "state") == "open" && text(&row["base"], "ref") == branch;
        let mut standing = Standing {
            number,
            open,
            head: head.clone(),
            approved_at_head: false,
            changes_requested: false,
            mergeable: row.get("mergeable").and_then(Value::as_bool),
        };
        if open && sha_ok(&head).is_ok() {
            let review = verdict(api, config, number, &head)?;
            let (t0, t1) = match rules.as_mut() {
                Some(rules) if !review.vetoed && !review.by_approver => {
                    match gate(api, config, rules, number, &head)? {
                        Ok(gate) => (gate.t0, gate.t1),
                        Err(_) => (false, false),
                    }
                }
                _ => (false, false),
            };
            standing.changes_requested = review.vetoed;
            standing.approved_at_head = counts(config.phase, &review, t0, t1);
        }
        out.push(standing);
    }
    Ok(out)
}

pub(super) fn ready(api: &Api<'_>, config: &Config) -> Result<Vec<ReadyPull>, HostError> {
    let branch = config.branch.as_str();
    branch_checked(branch)?;
    let main = refs::tip(api, branch)?;
    let tail = format!("/pulls?state=open&base={branch}&sort=created&direction=asc");
    let rows = api.pages(&tail, None, PULL_PAGES)?;
    let mut rules = Rules::new(&main);
    let mut out = Vec::new();
    for row in &rows {
        if let Some((pull, has_priority)) = candidate(api, row, branch) {
            match judged(api, config, &mut rules, pull.clone(), has_priority) {
                Ok(judged) => out.push(judged),
                Err(HostError::Unavailable(why)) if why == GONE || why == TOO_MANY => {
                    out.push(pull)
                }
                Err(error) => return Err(error),
            }
        }
    }
    Ok(out)
}
