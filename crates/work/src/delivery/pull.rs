use super::config::{branch_ok, FILE};
use super::edit::Change;
use crate::github::types::hash_text;
use crate::github::write::{component, repo_path};
use crate::github::{Error, Repo};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use notchling_engine::forge::links;
use serde_json::{json, Value};

pub const BRANCH_PREFIX: &str = "agent/delivery-config-";
pub const TITLE: &str = "Delivery: change .notchling/delivery.json";
pub const ADOPT_TITLE: &str = "Delivery: adopt .notchling/delivery.json";
const CHANGES_SHOWN: usize = 60;

pub trait Rest {
    fn request(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Github(&'static str),
    Exists(String),
    Unchanged,
}

impl Failure {
    pub fn reason(&self) -> &'static str {
        match self {
            Failure::Github(reason) => reason,
            Failure::Exists(_) => "already_proposed",
            Failure::Unchanged => "unchanged",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub number: u64,
    pub url: String,
    pub branch: String,
    pub base: String,
    pub adopt: bool,
}

pub(super) fn failed(error: Error) -> Failure {
    Failure::Github(match error {
        Error::NotFound | Error::Status(404) => "github_not_found",
        Error::Status(401) => "github_auth",
        Error::Forbidden | Error::Status(403) => "github_forbidden",
        Error::RateLimited(_) | Error::Status(429) => "github_rate",
        Error::Unreadable(_) => "github_response",
        Error::Refused(why) => why,
        _ => "github_write",
    })
}

pub fn branch_for(content: &str) -> String {
    branch_with(BRANCH_PREFIX, content)
}

fn branch_with(prefix: &str, content: &str) -> String {
    format!("{prefix}{}", &hash_text(content)[..10])
}

pub struct Target<'a> {
    pub path: &'a str,
    pub prefix: &'a str,
    pub title: &'a str,
    pub adopt_title: &'a str,
    pub body: &'a dyn Fn(bool) -> String,
}

fn body(changes: &[Change], adopt: bool) -> String {
    let mut text = String::new();
    if adopt {
        text.push_str("Adds the project's first `.notchling/delivery.json`.\n\n");
    } else {
        text.push_str("Changes `.notchling/delivery.json`.\n\n");
    }
    for change in changes.iter().take(CHANGES_SHOWN) {
        text.push_str(&format!(
            "- `{}`: `{}` to `{}`\n",
            change.key, change.from, change.to
        ));
    }
    if changes.len() > CHANGES_SHOWN {
        text.push_str(&format!("- and {} more\n", changes.len() - CHANGES_SHOWN));
    }
    text.push_str(
        "\nA tier change is T2: it needs the maintainer. The gate reads this file from the default branch, so the change takes effect once it lands.\n",
    );
    text
}

pub(super) fn ref_path(branch: &str) -> String {
    branch
        .split('/')
        .map(component)
        .collect::<Vec<_>>()
        .join("/")
}

fn decode(file: &Value) -> Option<String> {
    let raw: String = file["content"].as_str()?.split_whitespace().collect();
    String::from_utf8(STANDARD.decode(raw).ok()?).ok()
}

pub fn open(
    rest: &dyn Rest,
    repo: &Repo,
    content: &str,
    changes: &[Change],
) -> Result<Opened, Failure> {
    let text = |adopt: bool| body(changes, adopt);
    let target = Target {
        path: FILE,
        prefix: BRANCH_PREFIX,
        title: TITLE,
        adopt_title: ADOPT_TITLE,
        body: &text,
    };
    open_to(rest, repo, &target, content)
}

pub fn current(
    rest: &dyn Rest,
    repo: &Repo,
    path: &str,
) -> Result<(String, Option<String>), Failure> {
    let info = rest
        .request("GET", &repo_path(repo, ""), None)
        .map_err(failed)?;
    let base = info["default_branch"]
        .as_str()
        .filter(|name| branch_ok(name))
        .ok_or(Failure::Github("github_default_branch"))?
        .to_string();
    let file_path = repo_path(repo, &format!("/contents/{path}?ref={}", component(&base)));
    match rest.request("GET", &file_path, None) {
        Ok(file) => {
            let text = decode(&file).ok_or(Failure::Github("github_response"))?;
            Ok((base, Some(text)))
        }
        Err(Error::NotFound | Error::Status(404)) => Ok((base, None)),
        Err(error) => Err(failed(error)),
    }
}

pub fn open_to(
    rest: &dyn Rest,
    repo: &Repo,
    target: &Target,
    content: &str,
) -> Result<Opened, Failure> {
    let info = rest
        .request("GET", &repo_path(repo, ""), None)
        .map_err(failed)?;
    let base = info["default_branch"]
        .as_str()
        .filter(|name| branch_ok(name))
        .ok_or(Failure::Github("github_default_branch"))?
        .to_string();
    let head = rest
        .request(
            "GET",
            &repo_path(repo, &format!("/git/ref/heads/{}", ref_path(&base))),
            None,
        )
        .map_err(failed)?;
    let sha = head["object"]["sha"]
        .as_str()
        .filter(|sha| sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(Failure::Github("github_response"))?
        .to_string();
    let file_path = repo_path(
        repo,
        &format!("/contents/{}?ref={}", target.path, component(&base)),
    );
    let existing = match rest.request("GET", &file_path, None) {
        Ok(file) => {
            if decode(&file).as_deref() == Some(content) {
                return Err(Failure::Unchanged);
            }
            Some(
                file["sha"]
                    .as_str()
                    .ok_or(Failure::Github("github_response"))?
                    .to_string(),
            )
        }
        Err(Error::NotFound | Error::Status(404)) => None,
        Err(error) => return Err(failed(error)),
    };
    let branch = branch_with(target.prefix, content);
    let created = rest.request(
        "POST",
        &repo_path(repo, "/git/refs"),
        Some(&json!({"ref": format!("refs/heads/{branch}"), "sha": sha})),
    );
    match created {
        Ok(_) => {}
        Err(Error::Status(422)) => reuse(rest, repo, &branch, &sha)?,
        Err(error) => return Err(failed(error)),
    }
    let adopt = existing.is_none();
    let message = if adopt {
        target.adopt_title
    } else {
        target.title
    };
    let result = finish(
        rest,
        repo,
        Push {
            branch: &branch,
            base: &base,
            message,
            content,
            path: target.path,
            body: (target.body)(adopt),
            adopt,
            blob: existing,
        },
    );
    if matches!(&result, Err(Failure::Github(_))) {
        let _ = rest.request(
            "DELETE",
            &repo_path(repo, &format!("/git/refs/heads/{}", ref_path(&branch))),
            None,
        );
    }
    result
}

fn has_open_pull(rest: &dyn Rest, repo: &Repo, branch: &str) -> Result<bool, Failure> {
    Ok(!open_pulls(rest, repo, branch)?.is_empty())
}

pub(super) fn open_pulls(
    rest: &dyn Rest,
    repo: &Repo,
    branch: &str,
) -> Result<Vec<Value>, Failure> {
    let head = format!("{}:{branch}", repo.owner());
    let listed = rest
        .request(
            "GET",
            &repo_path(
                repo,
                &format!("/pulls?state=open&head={}", component(&head)),
            ),
            None,
        )
        .map_err(failed)?;
    match listed {
        Value::Array(pulls) => Ok(pulls),
        _ => Err(Failure::Github("github_response")),
    }
}

fn reuse(rest: &dyn Rest, repo: &Repo, branch: &str, sha: &str) -> Result<(), Failure> {
    if has_open_pull(rest, repo, branch)? {
        return Err(Failure::Exists(branch.to_string()));
    }
    let name = ref_path(branch);
    rest.request(
        "GET",
        &repo_path(repo, &format!("/git/ref/heads/{name}")),
        None,
    )
    .map_err(|error| match error {
        Error::NotFound | Error::Status(404) => Failure::Github("github_write"),
        other => failed(other),
    })?;
    rest.request(
        "PATCH",
        &repo_path(repo, &format!("/git/refs/heads/{name}")),
        Some(&json!({"sha": sha, "force": true})),
    )
    .map_err(failed)?;
    Ok(())
}

struct Push<'a> {
    branch: &'a str,
    base: &'a str,
    message: &'a str,
    content: &'a str,
    path: &'a str,
    body: String,
    adopt: bool,
    blob: Option<String>,
}

fn finish(rest: &dyn Rest, repo: &Repo, send: Push) -> Result<Opened, Failure> {
    let Push {
        branch,
        base,
        message,
        content,
        path,
        body,
        adopt,
        blob,
    } = send;
    let mut put = json!({
        "message": message,
        "content": STANDARD.encode(content.as_bytes()),
        "branch": branch,
    });
    if let (Some(blob), Some(map)) = (blob, put.as_object_mut()) {
        map.insert("sha".into(), Value::String(blob));
    }
    rest.request(
        "PUT",
        &repo_path(repo, &format!("/contents/{path}")),
        Some(&put),
    )
    .map_err(failed)?;
    let pull = rest
        .request(
            "POST",
            &repo_path(repo, "/pulls"),
            Some(&json!({
                "title": message,
                "head": branch,
                "base": base,
                "body": body,
            })),
        )
        .map_err(|error| match error {
            Error::Status(422) => match has_open_pull(rest, repo, branch) {
                Ok(true) => Failure::Exists(branch.to_string()),
                Ok(false) => Failure::Github("github_write"),
                Err(failure) => failure,
            },
            other => failed(other),
        })?;
    let number = pull["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or(Failure::Github("github_response"))?;
    Ok(Opened {
        number,
        url: links::pull_page(&repo.full(), number),
        branch: branch.to_string(),
        base: base.to_string(),
        adopt,
    })
}
