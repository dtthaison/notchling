use super::super::host::{Built, HostError, Moved};
use super::super::types::{ref_name, Eject, Member};
use super::{branch_checked, sha_ok, Api};
use crate::github::Error;
use serde_json::{json, Value};

pub const LANDED_CONTEXT: &str = "delivery-landed";
const CONFLICT: &str = "conflicts with main or with the pull requests ahead of it: rebase";
const GONE: &str = "its head commit is no longer on GitHub: push it again";
const REFUSED: &str = "GitHub cannot merge it into the train branch: rebase";

pub(super) fn sha_of(value: &Value, path: &[&str]) -> Result<String, HostError> {
    let found = path
        .iter()
        .try_fold(value, |node, key| node.get(*key))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if found.is_empty() {
        return Err(HostError::Unavailable(
            "GitHub's answer had no commit id".into(),
        ));
    }
    sha_ok(found)?;
    Ok(found.to_string())
}

pub(super) fn tip(api: &Api<'_>, branch: &str) -> Result<String, HostError> {
    branch_checked(branch)?;
    let answer = api.get(&format!("/git/ref/heads/{branch}"))?;
    sha_of(&answer, &["object", "sha"])
}

fn eject(member: &Member, reason: &str) -> Eject {
    Eject {
        number: member.number,
        head: member.head.clone(),
        reason: reason.to_string(),
    }
}

fn open_ref(api: &Api<'_>, name: &str, base: &str) -> Result<(), HostError> {
    let made = api.call(
        "POST",
        "/git/refs",
        Some(&json!({"ref": format!("refs/heads/{name}"), "sha": base})),
    );
    match made {
        Ok(_) => Ok(()),
        Err(Error::Status(422)) => {
            api.call(
                "PATCH",
                &format!("/git/refs/heads/{name}"),
                Some(&json!({"sha": base, "force": true})),
            )?;
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}

pub(super) fn build(
    api: &Api<'_>,
    branch: &str,
    n: u64,
    base: &str,
    members: &[Member],
) -> Result<Built, HostError> {
    let name = ref_name(branch, n)
        .ok_or_else(|| HostError::Refused("the train branch name is not valid".into()))?;
    sha_ok(base)?;
    members.iter().try_for_each(|m| sha_ok(&m.head))?;
    open_ref(api, &name, base)?;
    match merged(api, &name, base, members) {
        Ok(built) => Ok(built),
        Err(error) => {
            let _ = api.call("DELETE", &format!("/git/refs/heads/{name}"), None);
            Err(error)
        }
    }
}

fn merged(api: &Api<'_>, name: &str, base: &str, members: &[Member]) -> Result<Built, HostError> {
    let mut tip = base.to_string();
    let mut included = Vec::new();
    let mut ejected = Vec::new();
    for member in members {
        let body = json!({
            "base": name,
            "head": member.head,
            "commit_message": format!("Merge #{}", member.number),
        });
        match api.call("POST", "/merges", Some(&body)) {
            Ok(Value::Null) => included.push(member.number),
            Ok(merged) => {
                tip = sha_of(&merged, &["sha"])?;
                included.push(member.number);
            }
            Err(Error::Status(409)) => ejected.push(eject(member, CONFLICT)),
            Err(Error::NotFound) => ejected.push(eject(member, GONE)),
            Err(Error::Status(422)) => ejected.push(eject(member, REFUSED)),
            Err(error) => return Err(error.into()),
        }
    }
    if tip == base {
        let _ = api.call("DELETE", &format!("/git/refs/heads/{name}"), None);
        return Ok(Built::Done {
            sha: String::new(),
            included: Vec::new(),
            ejected,
        });
    }
    Ok(Built::Done {
        sha: tip,
        included,
        ejected,
    })
}

fn landed(api: &Api<'_>, tested: &str) -> Result<(), HostError> {
    let body = json!({
        "state": "success",
        "context": LANDED_CONTEXT,
        "description": "the train tested this commit and is moving main to it",
    });
    api.call("POST", &format!("/statuses/{tested}"), Some(&body))?;
    Ok(())
}

pub(super) fn fast_forward(
    api: &Api<'_>,
    branch: &str,
    expect: &str,
    tested: &str,
) -> Result<Moved, HostError> {
    sha_ok(expect)?;
    sha_ok(tested)?;
    let now = tip(api, branch)?;
    if now == tested {
        return Ok(Moved::Landed);
    }
    if now != expect {
        return Ok(Moved::MainMoved);
    }
    landed(api, tested)?;
    let body = json!({"sha": tested, "force": false});
    match api.call("PATCH", &format!("/git/refs/heads/{branch}"), Some(&body)) {
        Ok(answer) => {
            if sha_of(&answer, &["object", "sha"])? == tested {
                Ok(Moved::Landed)
            } else {
                Err(HostError::Unavailable(
                    "GitHub moved main to a different commit than the one tested".into(),
                ))
            }
        }
        Err(Error::Status(409 | 422)) => {
            let after = tip(api, branch)?;
            if after == tested {
                Ok(Moved::Landed)
            } else if after == expect {
                Err(HostError::Refused(
                    "GitHub refused to move main although main did not move: check the rulesets"
                        .into(),
                ))
            } else {
                Ok(Moved::MainMoved)
            }
        }
        Err(error) => Err(error.into()),
    }
}
