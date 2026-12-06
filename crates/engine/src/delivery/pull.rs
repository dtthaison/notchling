use super::config::{branch_ok, FILE};
use super::edit::Change;
use crate::github::types::hash_text;
use crate::github::write::{component, repo_path};
use crate::github::{Error, Repo};
use base64::{engine::general_purpose::STANDARD, Engine as _};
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

fn failed(error: Error) -> Failure {
    Failure::Github(match error {
        Error::NotFound => "github_not_found",
        Error::Forbidden | Error::Status(401 | 403) => "github_forbidden",
        Error::RateLimited(_) | Error::Status(429) => "github_rate",
        Error::Unreadable(_) => "github_response",
        _ => "github_write",
    })
}

pub fn branch_for(content: &str) -> String {
    format!("{BRANCH_PREFIX}{}", &hash_text(content)[..10])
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
            &repo_path(repo, &format!("/git/ref/heads/{base}")),
            None,
        )
        .map_err(failed)?;
    let sha = head["object"]["sha"]
        .as_str()
        .filter(|sha| sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(Failure::Github("github_response"))?
        .to_string();
    let file_path = repo_path(repo, &format!("/contents/{FILE}?ref={}", component(&base)));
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
        Err(Error::NotFound) => None,
        Err(error) => return Err(failed(error)),
    };
    let branch = branch_for(content);
    let created = rest.request(
        "POST",
        &repo_path(repo, "/git/refs"),
        Some(&json!({"ref": format!("refs/heads/{branch}"), "sha": sha})),
    );
    match created {
        Ok(_) => {}
        Err(Error::Status(422)) => return Err(Failure::Exists(branch)),
        Err(error) => return Err(failed(error)),
    }
    let adopt = existing.is_none();
    let message = if adopt { ADOPT_TITLE } else { TITLE };
    let mut put = json!({
        "message": message,
        "content": STANDARD.encode(content.as_bytes()),
        "branch": branch,
    });
    if let (Some(blob), Some(map)) = (existing, put.as_object_mut()) {
        map.insert("sha".into(), Value::String(blob));
    }
    rest.request(
        "PUT",
        &repo_path(repo, &format!("/contents/{FILE}")),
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
                "body": body(changes, adopt),
            })),
        )
        .map_err(failed)?;
    let number = pull["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or(Failure::Github("github_response"))?;
    Ok(Opened {
        number,
        url: format!("https://github.com/{repo}/pull/{number}"),
        branch,
        base,
        adopt,
    })
}
