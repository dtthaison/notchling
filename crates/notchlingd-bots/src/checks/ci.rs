use crate::checks_ops::ChecksOps;
use notchling_local_api::ApiError;
use notchling_locale as t;
use notchling_work::checks::approvals::{Approval, SetState};
use notchling_work::checks::ci;
use notchling_work::checks::config::{self, Loaded};
use notchling_work::checks::repo::repo_of;
use notchling_work::delivery::from_checks::{same_folder, Origin, Place, Resolved, Why};
use serde_json::{json, Value};

type Named = Vec<(String, Vec<String>)>;

pub(crate) struct Delivery<'a> {
    pub repo: &'a str,
    pub found: &'a Result<String, Why>,
    pub resolved: &'a Resolved,
}

fn state_of(loaded: &Loaded, approvals: &[Approval], project: &str, set: &str) -> &'static str {
    let hash = loaded.sets.iter().find_map(|entry| match entry {
        Ok((resolved, hash)) if resolved.name == set => Some(Some(hash)),
        Err((name, _)) if name == set => Some(None),
        _ => None,
    });
    match hash {
        Some(Some(hash)) => {
            let approved = approvals
                .iter()
                .find(|a| a.set == set && same_folder(&a.project, project));
            SetState::of(approved, hash).as_str()
        }
        _ => "invalid",
    }
}

fn why_text(why: Why) -> String {
    serde_json::to_value(why)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn use_of(role: &str, set: &str, project: &str, delivery: Option<&Delivery<'_>>) -> (bool, String) {
    let origin: &Origin = match (role, delivery) {
        (ci::PR, Some(d)) => &d.resolved.sources.checks_pr,
        (ci::TRAIN, Some(d)) => &d.resolved.sources.checks_train,
        (ci::PR | ci::TRAIN, None) => return (false, "no_repo".to_string()),
        _ => return (false, "not_read".to_string()),
    };
    let Some(d) = delivery else {
        return (false, "no_repo".to_string());
    };
    match d.found {
        Err(why) => return (false, why_text(*why)),
        Ok(folder) if !same_folder(folder, project) => {
            return (false, "another_folder".to_string())
        }
        Ok(_) => {}
    }
    if origin.from == Place::Checks && origin.sets.iter().any(|s| s == set) {
        return (true, String::new());
    }
    (false, origin.why.map(why_text).unwrap_or_default())
}

pub(crate) fn reply(
    project: &str,
    loaded: &Loaded,
    approvals: &[Approval],
    delivery: Option<&Delivery<'_>>,
) -> Value {
    let mut out = json!({
        "project": project,
        "file": config::CONFIG_PATH,
        "found": loaded.file.is_some() || loaded.error.is_some(),
        "roles": [],
    });
    if let Some(d) = delivery {
        out["repo"] = json!(d.repo);
    }
    if let Some(error) = &loaded.error {
        out["error"] = json!(error);
        return out;
    }
    let Some(file) = &loaded.file else {
        return out;
    };
    if let Some(problem) = &file.ci_error {
        out["ciError"] = json!(problem);
        return out;
    }
    let mut rows = Vec::new();
    let repro: Vec<(String, Vec<String>)> = file
        .ci
        .repro
        .iter()
        .map(|(set, name)| (set.clone(), vec![name.clone()]))
        .collect();
    let roles: [(&str, Named); 3] = [
        (ci::PR, file.ci.pr.clone().into_iter().collect()),
        (ci::TRAIN, file.ci.train.clone().into_iter().collect()),
        (ci::REPRO, repro),
    ];
    for (role, entries) in roles {
        for (set, names) in entries {
            let (used, why) = use_of(role, &set, project, delivery);
            let mut row = json!({
                "role": role,
                "set": set,
                "names": names,
                "state": state_of(loaded, approvals, project, &set),
                "delivery": used,
            });
            if !why.is_empty() {
                row["why"] = json!(why);
            }
            rows.push(row);
        }
    }
    out["roles"] = json!(rows);
    out
}

impl ChecksOps {
    pub(crate) fn ci_op(&self, args: &Value) -> Result<Value, ApiError> {
        let root = crate::checks_sets::required_folder(args, "checks.ci")?;
        let project = crate::checks_projects::project_root(&root)
            .display()
            .to_string();
        let loaded = config::load(&root);
        let approvals = self
            .sets
            .approvals_ref()
            .map(|a| a.all())
            .unwrap_or_default();
        let Some(repo) = repo_of(&root) else {
            return Ok(reply(&project, &loaded, &approvals, None));
        };
        let (found, resolved) = crate::delivery_checks::resolve_with(&approvals, &repo);
        let delivery = Delivery {
            repo: &repo,
            found: &found,
            resolved: &resolved,
        };
        Ok(reply(&project, &loaded, &approvals, Some(&delivery)))
    }
}

fn role_label(role: &str) -> &'static str {
    match role {
        ci::PR => t::delivery::ci_role_pr(),
        ci::TRAIN => t::delivery::ci_role_train(),
        _ => t::delivery::ci_role_repro(),
    }
}

fn texts(value: &Value) -> String {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

pub fn text(reply: &Value) -> String {
    let mut out = vec![format!(
        "{}  {}",
        reply["project"].as_str().unwrap_or("?"),
        reply["file"].as_str().unwrap_or("")
    )];
    if let Some(error) = reply["error"].as_str() {
        out.push(t::delivery::ci_error(error));
    }
    if let Some(problem) = reply["ciError"].as_str() {
        out.push(t::delivery::ci_broken(problem));
    }
    let rows = reply["roles"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() && reply["error"].is_null() && reply["ciError"].is_null() {
        out.push(t::delivery::ci_none().to_string());
    }
    for row in rows {
        let used = if row["delivery"] == json!(true) {
            t::delivery::ci_used().to_string()
        } else {
            t::delivery::ci_unused(row["why"].as_str().unwrap_or("-"))
        };
        out.push(format!(
            "  {}  {}  {}  {}  ({})",
            role_label(row["role"].as_str().unwrap_or("")),
            row["set"].as_str().unwrap_or("?"),
            texts(&row["names"]),
            row["state"].as_str().unwrap_or("?"),
            used
        ));
    }
    out.join("\n")
}

#[cfg(test)]
#[path = "ci_tests.rs"]
mod checks_ci_tests;
