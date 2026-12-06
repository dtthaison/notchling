use super::super::checks::{judge, Checks};
use super::super::host::{HostError, GONE};
use super::super::types::ReadyPull;
use super::{branch_checked, refs, runs, sha_ok, Api, TOO_MANY};
use crate::delivery::config::Config;
use crate::github::{timestamp, Error};
use serde_json::Value;
use std::collections::BTreeMap;

pub const GATE: &str = "delivery-gate";
pub const HOLD_LABEL: &str = "notchling:hold";
pub const PRIORITY_LABEL: &str = "notchling:priority";
const GATE_FILES: [&str; 2] = ["delivery-gate.yml", "maintainer-gate.yml"];
const GATE_EVENTS: [&str; 2] = ["pull_request_target", "workflow_run"];
const PULL_PAGES: u32 = 5;
const SMALL_PAGES: u32 = 3;
const TITLE_MAX: usize = 200;

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn at(row: &Value, key: &str) -> u64 {
    timestamp(text(row, key)).unwrap_or(0)
}

struct Gate {
    t0: bool,
    at: u64,
}

struct Verdict {
    approved: bool,
    vetoed: bool,
    at: u64,
}

const GATE_CREATOR: &str = "github-actions[bot]";

const RULES_FILE: &str = ".notchling/delivery.json";
const POST_SLACK: u64 = 60;

struct Subject<'a> {
    branch: &'a str,
    number: u64,
    head: &'a str,
}

fn rules_changed_at(api: &Api<'_>, branch: &str) -> Result<u64, HostError> {
    let tail = format!("/commits?sha={branch}&path={RULES_FILE}&per_page=1");
    match api.get(&tail) {
        Ok(Value::Array(rows)) => Ok(rows
            .first()
            .map_or(0, |row| at(&row["commit"]["committer"], "date"))),
        Ok(_) => Err(HostError::Unavailable(
            "GitHub's commit list is unreadable".into(),
        )),
        Err(Error::NotFound) => Ok(0),
        Err(error) => Err(error.into()),
    }
}

fn judged_this_pull(run: &Value, subject: &Subject<'_>) -> bool {
    let listed = run["pull_requests"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    listed.is_empty()
        || listed.iter().any(|pull| {
            pull["number"].as_u64() == Some(subject.number)
                && text(&pull["base"], "ref") == subject.branch
        })
}

fn from_gate_run(
    api: &Api<'_>,
    url: &str,
    subject: &Subject<'_>,
    posted_at: u64,
) -> Result<bool, HostError> {
    let prefix = format!("https://github.com/{}/actions/runs/", api.repo()).to_lowercase();
    let lower = url.to_lowercase();
    let Some(rest) = lower.strip_prefix(&prefix) else {
        return Ok(false);
    };
    let id: u64 = rest
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0);
    if id == 0 {
        return Ok(false);
    }
    let run = match api.get(&format!("/actions/runs/{id}")) {
        Ok(run) => run,
        Err(Error::NotFound) => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let path = text(&run, "path").split('@').next().unwrap_or_default();
    let file = path.rsplit('/').next().unwrap_or_default();
    let (started, finished) = (at(&run, "created_at"), at(&run, "updated_at"));
    let bound = path.starts_with(".github/workflows/")
        && GATE_FILES.contains(&file)
        && text(&run, "head_sha") == subject.head
        && text(&run, "status") == "completed"
        && text(&run, "conclusion") == "success"
        && GATE_EVENTS.contains(&text(&run, "event"))
        && judged_this_pull(&run, subject)
        && started > 0
        && posted_at >= started
        && posted_at <= finished + POST_SLACK;
    if !bound {
        return Ok(false);
    }
    Ok(started >= rules_changed_at(api, subject.branch)?)
}

fn gate(
    api: &Api<'_>,
    config: &Config,
    number: u64,
    head: &str,
) -> Result<Option<Gate>, HostError> {
    let mut rows = api.pages_all(&format!("/commits/{head}/statuses"), None, 2)?;
    rows.sort_by_key(|row| std::cmp::Reverse(at(row, "updated_at")));
    let Some(row) = rows.iter().find(|row| text(row, "context") == GATE) else {
        return Ok(None);
    };
    let creator = row["creator"]["login"].as_str().unwrap_or_default();
    let trusted = creator.eq_ignore_ascii_case(GATE_CREATOR)
        || config
            .reviewer_app
            .as_deref()
            .is_some_and(|app| app.eq_ignore_ascii_case(creator));
    let subject = Subject {
        branch: &config.branch,
        number,
        head,
    };
    if text(row, "state") != "success"
        || !trusted
        || !from_gate_run(
            api,
            text(row, "target_url"),
            &subject,
            at(row, "updated_at"),
        )?
    {
        return Ok(None);
    }
    Ok(Some(Gate {
        t0: text(row, "description").starts_with("T0"),
        at: at(row, "updated_at"),
    }))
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
    let mut trusted: Vec<String> = config.approvers.iter().map(|a| a.to_lowercase()).collect();
    trusted.extend(config.reviewer_app.iter().map(|a| a.to_lowercase()));
    let mut out = Verdict {
        approved: false,
        vetoed: false,
        at: 0,
    };
    for (login, row) in latest {
        if !trusted.contains(&login) {
            continue;
        }
        match text(row, "state") {
            "APPROVED" if text(row, "commit_id") == head => {
                out.approved = true;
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
        };
        (pull, has_priority)
    })
}

fn judged(
    api: &Api<'_>,
    config: &Config,
    main: &str,
    mut pull: ReadyPull,
    has_priority: bool,
) -> Result<ReadyPull, HostError> {
    if pull.draft {
        return Ok(pull);
    }
    let gate = gate(api, config, pull.number, &pull.head)?;
    let review = verdict(api, config, pull.number, &pull.head)?;
    let t0 = gate.as_ref().is_some_and(|g| g.t0);
    pull.approved_at_head = !review.vetoed && (review.approved || t0);
    pull.gate_ok = gate.is_some();
    let Some(gate) = gate.filter(|_| pull.approved_at_head) else {
        return Ok(pull);
    };
    let seen = runs::seen(api, &pull.head)?;
    pull.checks_green = judge(&config.checks.pr, &seen.runs, 0, 1, &[]) == Checks::Green;
    if !pull.checks_green {
        return Ok(pull);
    }
    pull.base_resolvable = base_resolvable(api, main, &pull.head)?;
    if !pull.base_resolvable {
        return Ok(pull);
    }
    pull.ready_at = review.at.max(gate.at).max(seen.last_done);
    pull.priority = has_priority
        && match first_in_line(api, config, pull.number) {
            Ok(first) => first,
            Err(HostError::Unavailable(why)) if why == TOO_MANY => false,
            Err(error) => return Err(error),
        };
    pull.alone = touches_floor(api, pull.number)?;
    Ok(pull)
}

pub(super) fn ready(api: &Api<'_>, config: &Config) -> Result<Vec<ReadyPull>, HostError> {
    let branch = config.branch.as_str();
    branch_checked(branch)?;
    let main = refs::tip(api, branch)?;
    let tail = format!("/pulls?state=open&base={branch}&sort=created&direction=asc");
    let rows = api.pages(&tail, None, PULL_PAGES)?;
    let mut out = Vec::new();
    for row in &rows {
        if let Some((pull, has_priority)) = candidate(api, row, branch) {
            match judged(api, config, &main, pull.clone(), has_priority) {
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
