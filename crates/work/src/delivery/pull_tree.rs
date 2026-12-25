use super::config::branch_ok;
use super::pull::{failed, open_pulls, ref_path, Failure, Opened, Rest};
use crate::github::write::repo_path;
use crate::github::{Error, Repo};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use notchling_engine::forge::links;
use serde_json::{json, Value};

pub const MAX_FILES: usize = 300;
pub const MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MODES: [&str; 3] = ["100644", "100755", "120000"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeFile {
    pub path: String,
    pub mode: String,
    pub bytes: Option<Vec<u8>>,
}

pub struct TreePull<'a> {
    pub branch: &'a str,
    pub parent: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub files: &'a [TreeFile],
}

fn is_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 4096
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
        && path.split('/').next() != Some(".git")
}

pub fn check(pull: &TreePull) -> Result<(), Failure> {
    if !branch_ok(pull.branch) || !is_sha(pull.parent) || pull.title.trim().is_empty() {
        return Err(Failure::Github("bad_publish_target"));
    }
    if pull.files.is_empty() {
        return Err(Failure::Unchanged);
    }
    if pull.files.len() > MAX_FILES {
        return Err(Failure::Github("too_large"));
    }
    let mut total = 0usize;
    for file in pull.files {
        if !path_ok(&file.path) || !MODES.contains(&file.mode.as_str()) {
            return Err(Failure::Github("bad_path"));
        }
        total += file.bytes.as_ref().map_or(0, Vec::len);
    }
    if total > MAX_BYTES {
        return Err(Failure::Github("too_large"));
    }
    Ok(())
}

fn sha_of(value: &Value, key: &str) -> Result<String, Failure> {
    value[key]
        .as_str()
        .filter(|sha| is_sha(sha))
        .map(str::to_string)
        .ok_or(Failure::Github("github_response"))
}

fn post(rest: &dyn Rest, repo: &Repo, path: &str, body: &Value) -> Result<Value, Failure> {
    rest.request("POST", &repo_path(repo, path), Some(body))
        .map_err(failed)
}

fn tree_of(rest: &dyn Rest, repo: &Repo, pull: &TreePull) -> Result<(String, String), Failure> {
    let parent = rest
        .request(
            "GET",
            &repo_path(repo, &format!("/git/commits/{}", pull.parent)),
            None,
        )
        .map_err(|error| match error {
            Error::NotFound | Error::Status(404) | Error::Status(422) => {
                Failure::Github("base_not_on_github")
            }
            other => failed(other),
        })?;
    let base_tree = sha_of(&parent["tree"], "sha")?;
    let mut entries = Vec::with_capacity(pull.files.len());
    for file in pull.files {
        let sha = match &file.bytes {
            Some(bytes) => {
                let blob = post(
                    rest,
                    repo,
                    "/git/blobs",
                    &json!({"content": STANDARD.encode(bytes), "encoding": "base64"}),
                )?;
                Value::String(sha_of(&blob, "sha")?)
            }
            None => Value::Null,
        };
        entries.push(json!({"path": file.path, "mode": file.mode, "type": "blob", "sha": sha}));
    }
    let tree = post(
        rest,
        repo,
        "/git/trees",
        &json!({"base_tree": base_tree, "tree": entries}),
    )?;
    let tree = sha_of(&tree, "sha")?;
    let commit = post(
        rest,
        repo,
        "/git/commits",
        &json!({"message": pull.title, "tree": tree, "parents": [pull.parent]}),
    )?;
    Ok((tree, sha_of(&commit, "sha")?))
}

fn matching_ref(
    rest: &dyn Rest,
    repo: &Repo,
    pull: &TreePull,
    tree: &str,
) -> Result<String, Failure> {
    let path = format!("/git/ref/heads/{}", ref_path(pull.branch));
    let current = rest
        .request("GET", &repo_path(repo, &path), None)
        .map_err(failed)?;
    let sha = sha_of(&current["object"], "sha")?;
    let commit = rest
        .request(
            "GET",
            &repo_path(repo, &format!("/git/commits/{sha}")),
            None,
        )
        .map_err(failed)?;
    if commit["tree"]["sha"] != tree
        || commit["parents"].as_array().map(Vec::len) != Some(1)
        || commit["parents"][0]["sha"] != pull.parent
    {
        return Err(Failure::Github("branch_taken"));
    }
    Ok(sha)
}

fn number_of(value: &Value) -> Result<u64, Failure> {
    value["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or(Failure::Github("github_response"))
}

fn existing(
    rest: &dyn Rest,
    repo: &Repo,
    branch: &str,
    base: &str,
    sha: &str,
) -> Result<Option<u64>, Failure> {
    let pulls = open_pulls(rest, repo, branch)?;
    if pulls.is_empty() {
        return Ok(None);
    }
    let Some(found) = pulls.iter().find(|p| {
        p["head"]["sha"] == sha
            && p["head"]["ref"] == branch
            && p["head"]["repo"]["full_name"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(&repo.full()))
            && p["base"]["ref"] == base
    }) else {
        return Err(Failure::Exists(branch.into()));
    };
    number_of(found).map(Some)
}

pub fn open_tree(rest: &dyn Rest, repo: &Repo, pull: &TreePull) -> Result<Opened, Failure> {
    check(pull)?;
    let info = rest
        .request("GET", &repo_path(repo, ""), None)
        .map_err(failed)?;
    let base = info["default_branch"]
        .as_str()
        .filter(|name| branch_ok(name))
        .ok_or(Failure::Github("github_default_branch"))?
        .to_string();
    let (tree, commit) = tree_of(rest, repo, pull)?;
    let created = rest.request(
        "POST",
        &repo_path(repo, "/git/refs"),
        Some(&json!({"ref": format!("refs/heads/{}", pull.branch), "sha": commit})),
    );
    let (sha, known) = match created {
        Ok(_) => (commit, None),
        Err(Error::Status(422)) => {
            let sha = matching_ref(rest, repo, pull, &tree)?;
            let known = existing(rest, repo, pull.branch, &base, &sha)?;
            (sha, known)
        }
        Err(error) => return Err(failed(error)),
    };
    let number = if let Some(number) = known {
        number
    } else {
        match rest.request(
            "POST",
            &repo_path(repo, "/pulls"),
            Some(&json!({
                "title": pull.title,
                "head": pull.branch,
                "base": base,
                "body": pull.body,
            })),
        ) {
            Ok(value) => number_of(&value)?,
            Err(Error::Status(422)) => existing(rest, repo, pull.branch, &base, &sha)?
                .ok_or(Failure::Github("github_write"))?,
            Err(error) => return Err(failed(error)),
        }
    };
    Ok(Opened {
        number,
        url: links::pull_page(&repo.full(), number),
        branch: pull.branch.to_string(),
        base,
        adopt: false,
    })
}

#[cfg(test)]
#[path = "pull_tree_tests.rs"]
mod pull_tree_tests;
