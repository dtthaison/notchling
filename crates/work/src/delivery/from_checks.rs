use super::config::Config;
use crate::checks::approvals::{best_of, Approval, SetState};
use crate::checks::ci::Ci;
use crate::checks::config::Loaded as ChecksLoaded;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Checks,
    Delivery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    NoFolder,
    NoMainCheckout,
    OtherPath,
    NoChecksFile,
    ChecksBroken,
    CiBroken,
    NoCi,
    NotApproved,
    Changed,
    SetBroken,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub from: Place,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Origin {
    fn delivery(why: Why, set: Option<String>) -> Origin {
        Origin {
            from: Place::Delivery,
            sets: Vec::new(),
            added: Vec::new(),
            why: Some(why),
            set,
            problem: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sources {
    pub checks_pr: Origin,
    pub checks_train: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub pr: Option<Vec<String>>,
    pub train: Option<Vec<String>>,
    pub sources: Sources,
}

pub struct Inputs<'a> {
    pub folder: Option<&'a str>,
    pub missing: Option<Why>,
    pub checks: Option<&'a ChecksLoaded>,
    pub approvals: &'a [Approval],
}

pub fn folder_key(path: &str) -> String {
    let mut text = path.trim().replace('\\', "/");
    for prefix in ["//?/UNC/", "//?/", "//./"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = if prefix == "//?/UNC/" {
                format!("//{rest}")
            } else {
                rest.to_string()
            };
            break;
        }
    }
    while text.len() > 1 && text.ends_with('/') && !text.ends_with(":/") {
        text.pop();
    }
    let drive = text.as_bytes().get(1) == Some(&b':')
        && text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    if drive {
        text.to_ascii_lowercase()
    } else {
        text
    }
}

pub fn same_folder(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && folder_key(a) == folder_key(b)
}

#[derive(Clone, Copy)]
enum Role {
    Pr,
    Train,
}

fn role_map(ci: &Ci, role: Role) -> &std::collections::BTreeMap<String, Vec<String>> {
    match role {
        Role::Pr => &ci.pr,
        Role::Train => &ci.train,
    }
}

pub fn approval_of<'a>(
    approvals: &'a [Approval],
    folder: &str,
    set: &str,
    hash: &str,
) -> Option<&'a Approval> {
    let held = approvals
        .iter()
        .filter(|a| a.set == set && same_folder(&a.project, folder));
    best_of(held, hash)
}

fn origin_of(inputs: &Inputs<'_>, role: Role) -> Origin {
    let (Some(folder), Some(loaded)) = (inputs.folder, inputs.checks) else {
        return Origin::delivery(inputs.missing.unwrap_or(Why::NoFolder), None);
    };
    if loaded.error.is_some() {
        return Origin::delivery(Why::ChecksBroken, None);
    }
    let Some(file) = &loaded.file else {
        return Origin::delivery(Why::NoChecksFile, None);
    };
    if let Some(problem) = &file.ci_error {
        let mut origin = Origin::delivery(Why::CiBroken, None);
        origin.problem = Some(problem.clone());
        return origin;
    }
    let map = role_map(&file.ci, role);
    let sets: Vec<String> = map.keys().cloned().collect();
    if sets.is_empty() || map.values().all(Vec::is_empty) {
        return Origin::delivery(Why::NoCi, None);
    }
    for name in &sets {
        let found = loaded.sets.iter().find_map(|entry| match entry {
            Ok((set, hash)) if &set.name == name => Some(Ok(hash)),
            Err((set, _)) if set == name => Some(Err(())),
            _ => None,
        });
        let hash = match found {
            Some(Ok(hash)) => hash,
            _ => return Origin::delivery(Why::SetBroken, Some(name.clone())),
        };
        match SetState::of(approval_of(inputs.approvals, folder, name, hash), hash) {
            SetState::Approved => {}
            SetState::Changed => return Origin::delivery(Why::Changed, Some(name.clone())),
            SetState::NotApproved => return Origin::delivery(Why::NotApproved, Some(name.clone())),
        }
    }
    Origin {
        from: Place::Checks,
        sets,
        added: Vec::new(),
        why: None,
        set: None,
        problem: None,
    }
}

fn picked(inputs: &Inputs<'_>, role: Role) -> (Option<Vec<String>>, Origin) {
    let origin = origin_of(inputs, role);
    if origin.from != Place::Checks {
        return (None, origin);
    }
    let Some(file) = inputs.checks.and_then(|l| l.file.as_ref()) else {
        return (None, Origin::delivery(Why::NoChecksFile, None));
    };
    let map = role_map(&file.ci, role);
    let mut out: Vec<String> = Vec::new();
    for set in &origin.sets {
        for name in map.get(set).into_iter().flatten() {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
    }
    (Some(out), origin)
}

pub fn resolve(inputs: &Inputs<'_>) -> Resolved {
    let (pr, checks_pr) = picked(inputs, Role::Pr);
    let (train, checks_train) = picked(inputs, Role::Train);
    Resolved {
        pr,
        train,
        sources: Sources {
            checks_pr,
            checks_train,
        },
    }
}

pub fn none() -> Resolved {
    resolve(&Inputs {
        folder: None,
        missing: None,
        checks: None,
        approvals: &[],
    })
}

fn union(base: &mut Vec<String>, more: &[String]) -> Vec<String> {
    let mut added = Vec::new();
    for name in more {
        if !base.contains(name) {
            base.push(name.clone());
            added.push(name.clone());
        }
    }
    added
}

pub fn apply(config: &mut Config, resolved: &mut Resolved) {
    if let Some(pr) = &resolved.pr {
        resolved.sources.checks_pr.added = union(&mut config.checks.pr, pr);
    }
    if let Some(train) = &resolved.train {
        resolved.sources.checks_train.added = union(&mut config.checks.train, train);
    }
}
