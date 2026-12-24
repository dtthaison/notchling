use super::super::gates::{Changes, GatePost, GatePull, Open, Seen, CHECK};
use super::super::host::HostError;
use super::gate::{gate, Rules, Why};
use super::{branch_checked, refs, sha_ok, Api};
use crate::delivery::config::Config;
use crate::delivery::model::FileChange;
use crate::delivery::tier::weakens;
use crate::github::{timestamp, Error};
use serde_json::{json, Value};

const PULL_PAGES: u32 = 5;
const FILE_PAGES: u32 = 3;
const PER_PAGE: usize = 100;
const TITLE_MAX: usize = 120;

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(super) fn open(api: &Api<'_>, config: &Config) -> Result<Open, HostError> {
    let branch = config.branch.as_str();
    branch_checked(branch)?;
    let main = refs::tip(api, branch)?;
    let tail = format!("/pulls?state=open&base={branch}&sort=created&direction=asc");
    let rows = api.pages(&tail, None, PULL_PAGES)?;
    let own = api.repo().full();
    let pulls = rows
        .iter()
        .filter_map(|row| {
            let head = text(&row["head"], "sha");
            let number = row["number"].as_u64().unwrap_or(0);
            let same = text(&row["head"]["repo"], "full_name").eq_ignore_ascii_case(&own);
            let ok = number > 0 && same && text(&row["base"], "ref") == branch;
            (ok && sha_ok(head).is_ok()).then(|| GatePull {
                number,
                head: head.to_string(),
                draft: row["draft"].as_bool().unwrap_or(false),
                branch: text(&row["head"], "ref").to_string(),
                author: text(&row["user"], "login").to_string(),
                created: timestamp(text(row, "created_at")).ok(),
            })
        })
        .collect();
    Ok(Open { main, pulls })
}

fn label(t0: bool, t1: bool) -> String {
    match (t0, t1) {
        (true, _) => "T0",
        (false, true) => "T1",
        _ => "T2",
    }
    .to_string()
}

pub(super) fn standing(
    api: &Api<'_>,
    config: &Config,
    main: &str,
    pulls: &[GatePull],
) -> Vec<(u64, Result<Seen, HostError>)> {
    let mut rules = Rules::new(main);
    pulls
        .iter()
        .map(|pull| {
            let seen =
                gate(api, config, &mut rules, pull.number, &pull.head).map(|found| match found {
                    Ok(gate) => Seen::Posted(label(gate.t0, gate.t1)),
                    Err(why) => Seen::Missing(why_text(why)),
                });
            (pull.number, seen)
        })
        .collect()
}

fn why_text(why: Why) -> String {
    why.as_str().to_string()
}

pub(super) fn changes(
    api: &Api<'_>,
    number: u64,
    head: Option<&str>,
) -> Result<Changes, HostError> {
    let (rows, more) = {
        let rows = api.pages(&format!("/pulls/{number}/files"), None, FILE_PAGES)?;
        let more = rows.len() >= FILE_PAGES as usize * PER_PAGE;
        (rows, more)
    };
    let info = api.get(&format!("/pulls/{number}"))?;
    let now = info.pointer("/head/sha").and_then(Value::as_str);
    if head.is_some_and(|judged| now != Some(judged)) {
        return Err(HostError::Unavailable(
            notchling_locale::delivery::head_moved().to_string(),
        ));
    }
    let commits = info.get("commits").and_then(Value::as_u64).ok_or_else(|| {
        HostError::Unavailable("GitHub's pull request has no commit count".into())
    })?;
    let files = rows
        .iter()
        .filter_map(|row| {
            let path = text(row, "filename");
            if path.is_empty() {
                return None;
            }
            let lines = row.get("additions").and_then(Value::as_u64).unwrap_or(0)
                + row.get("deletions").and_then(Value::as_u64).unwrap_or(0);
            let previous = Some(text(row, "previous_filename"))
                .filter(|p| !p.is_empty())
                .map(str::to_string);
            Some(FileChange {
                path: path.to_string(),
                previous,
                added: text(row, "status") == "added",
                removed: text(row, "status") == "removed",
                weakened: weakens(text(row, "patch")),
                lines,
            })
        })
        .collect();
    Ok(Changes {
        commits,
        files,
        cut: more,
    })
}

pub(super) fn post(api: &Api<'_>, post: &GatePost) -> Result<(), HostError> {
    sha_ok(&post.head)?;
    sha_ok(&post.main)?;
    branch_checked(&post.branch)?;
    if post.number == 0 {
        return Err(HostError::Refused("a pull request number is not 0".into()));
    }
    let summary: String = post.summary.chars().filter(|c| !c.is_control()).collect();
    let title: String = if post.merge {
        format!("{}: ready for your review", post.tier.name())
    } else {
        notchling_locale::settings::gate_waiting_title(post.tier.name())
    }
    .chars()
    .take(TITLE_MAX)
    .collect();
    let mut body = json!({
        "name": CHECK,
        "head_sha": post.head,
        "status": "in_progress",
        "external_id": format!("{}:{}:{}", post.number, post.main, post.branch),
        "output": {"title": title, "summary": summary},
    });
    if post.merge {
        body["status"] = json!("completed");
        body["conclusion"] = json!("success");
    }
    match api.call("POST", "/check-runs", Some(&body)) {
        Ok(_) => Ok(()),
        Err(Error::NotFound) => Err(HostError::Unavailable(
            "GitHub no longer has that commit".into(),
        )),
        Err(error) => Err(error.into()),
    }
}
