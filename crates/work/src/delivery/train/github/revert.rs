use super::super::host::{Branched, HostError, RevertPull, RevertPullAsk};
use super::refs::{sha_of, tip};
use super::{branch_checked, sha_ok, Api};
use crate::github::write::component;
use crate::github::Error;
use serde_json::{json, Value};

const FILE_PAGES: u32 = 3;
const LOOK_PAGES: u32 = 2;
const PER_PAGE: usize = 100;
const FOREIGN: &str = "a branch with the revert's name already holds something else";

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn short(sha: &str) -> String {
    sha.chars().take(7).collect()
}

pub(super) fn on_main(api: &Api<'_>, branch: &str, sha: &str) -> Result<bool, HostError> {
    sha_ok(sha)?;
    let main = tip(api, branch)?;
    if main == sha {
        return Ok(true);
    }
    let answer = api.get(&format!("/compare/{sha}...{main}?per_page=1"))?;
    match text(&answer, "status") {
        "ahead" | "identical" => Ok(true),
        "behind" | "diverged" => Ok(false),
        _ => Err(HostError::Unavailable(
            "GitHub's comparison had no status".into(),
        )),
    }
}

pub(super) fn commit(api: &Api<'_>, sha: &str, base: &str) -> Result<String, HostError> {
    sha_ok(sha)?;
    sha_ok(base)?;
    let before = api.get(&format!("/git/commits/{base}"))?;
    let tree = sha_of(&before, &["tree", "sha"])?;
    let made = api.call(
        "POST",
        "/git/commits",
        Some(&json!({
            "message": format!("Revert {}..{}", short(base), short(sha)),
            "tree": tree,
            "parents": [sha],
        })),
    )?;
    sha_of(&made, &["sha"])
}

fn head_of(api: &Api<'_>, name: &str) -> Result<Option<String>, HostError> {
    match api.get(&format!("/git/ref/heads/{name}")) {
        Ok(found) => sha_of(&found, &["object", "sha"]).map(Some),
        Err(Error::NotFound) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn ensure(api: &Api<'_>, name: &str, at: &str) -> Result<String, HostError> {
    if let Some(found) = head_of(api, name)? {
        return Ok(found);
    }
    let made = api.call(
        "POST",
        "/git/refs",
        Some(&json!({"ref": format!("refs/heads/{name}"), "sha": at})),
    );
    match made {
        Ok(_) => Ok(at.to_string()),
        Err(Error::Status(422)) => {
            head_of(api, name)?.ok_or_else(|| HostError::Refused(FOREIGN.into()))
        }
        Err(error) => Err(error.into()),
    }
}

fn joins(api: &Api<'_>, commit: &str, start: &str, undo: &str) -> Result<bool, HostError> {
    let found = api.get(&format!("/git/commits/{commit}"))?;
    let parents: Vec<&str> = found["parents"]
        .as_array()
        .map(|all| all.iter().map(|p| text(p, "sha")).collect())
        .unwrap_or_default();
    Ok(parents == [start, undo])
}

pub(super) fn branch(
    api: &Api<'_>,
    name: &str,
    sha: &str,
    start: &str,
    undo: &str,
) -> Result<Branched, HostError> {
    branch_checked(name)?;
    [sha, start, undo].iter().try_for_each(|s| sha_ok(s))?;
    let straight = start == sha;
    let held = ensure(api, name, if straight { undo } else { start })?;
    if straight && held == undo {
        return Ok(Branched::Head(held));
    }
    if !straight && held == start {
        let body = json!({"base": name, "head": undo, "commit_message": "Take the landing back"});
        return match api.call("POST", "/merges", Some(&body)) {
            Ok(Value::Null) => Err(HostError::Refused(FOREIGN.into())),
            Ok(merged) => Ok(Branched::Head(sha_of(&merged, &["sha"])?)),
            Err(Error::Status(409)) => Ok(Branched::Conflict),
            Err(error) => Err(error.into()),
        };
    }
    if !straight && joins(api, &held, start, undo)? {
        return Ok(Branched::Head(held));
    }
    Err(HostError::Refused(FOREIGN.into()))
}

fn ours(api: &Api<'_>, ask: &RevertPullAsk<'_>) -> Result<Option<u64>, HostError> {
    let full = api.repo().full();
    let head = format!("{}:{}", api.repo().owner(), ask.name);
    let tail = format!("/pulls?state=all&head={}", component(&head));
    let rows = api.pages_all(&tail, None, LOOK_PAGES)?;
    Ok(rows.iter().find_map(|row| {
        let from = &row["head"];
        let matches = text(from, "ref") == ask.name
            && text(from, "sha") == ask.head
            && text(&from["repo"], "full_name").eq_ignore_ascii_case(&full)
            && text(&row["base"], "ref") == ask.into
            && text(&row["user"], "type") == "Bot";
        matches
            .then(|| row["number"].as_u64())
            .flatten()
            .filter(|n| *n > 0)
    }))
}

pub(super) fn pull(api: &Api<'_>, ask: &RevertPullAsk<'_>) -> Result<RevertPull, HostError> {
    branch_checked(ask.name)?;
    branch_checked(ask.into)?;
    sha_ok(ask.head)?;
    let number = match ours(api, ask)? {
        Some(number) => number,
        None => {
            let body = json!({
                "title": ask.title,
                "head": ask.name,
                "base": ask.into,
                "body": ask.body,
            });
            let made = api.call("POST", "/pulls", Some(&body))?;
            made["number"].as_u64().filter(|n| *n > 0).ok_or_else(|| {
                HostError::Unavailable("GitHub gave no number for the pull request".into())
            })?
        }
    };
    let rows = api.pages(&format!("/pulls/{number}/files"), None, FILE_PAGES)?;
    let cut = rows.len() >= FILE_PAGES as usize * PER_PAGE;
    let paths = rows
        .iter()
        .flat_map(|row| [text(row, "filename"), text(row, "previous_filename")])
        .filter(|path| !path.is_empty())
        .map(str::to_string)
        .collect();
    Ok(RevertPull { number, paths, cut })
}
