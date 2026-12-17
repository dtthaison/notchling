use super::config::Config;
use crate::checks::approvals::{Approval, SetState};
use crate::checks::ci::Ci;
use crate::checks::config::Loaded as ChecksLoaded;
use crate::checks::ledger::{Kind, Row, Source as LedgerSource, State as LedgerState};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Checks,
    Ledger,
    Delivery,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    NoFolder,
    NoChecksFile,
    ChecksBroken,
    NoCi,
    NotApproved,
    Changed,
    SetBroken,
    NoFlaky,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::NoFolder => "no_folder",
            Why::NoChecksFile => "no_checks_file",
            Why::ChecksBroken => "checks_broken",
            Why::NoCi => "no_ci",
            Why::NotApproved => "not_approved",
            Why::Changed => "changed",
            Why::SetBroken => "set_broken",
            Why::NoFlaky => "no_flaky",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Origin {
    pub from: Place,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<usize>,
}

impl Origin {
    fn delivery(why: Why, set: Option<String>) -> Origin {
        Origin {
            from: Place::Delivery,
            sets: Vec::new(),
            why: Some(why),
            set,
            count: None,
        }
    }

    fn checks(sets: Vec<String>) -> Origin {
        Origin {
            from: Place::Checks,
            sets,
            why: None,
            set: None,
            count: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sources {
    pub checks_pr: Origin,
    pub checks_train: Origin,
    pub bug_repro: Origin,
    pub flaky: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Flaky {
    pub tool: String,
    pub test: String,
    pub fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub pr: Option<Vec<String>>,
    pub train: Option<Vec<String>>,
    pub repro: Option<String>,
    pub flaky: Option<Vec<Flaky>>,
    pub sources: Sources,
}

pub struct Inputs<'a> {
    pub repo: &'a str,
    pub folder: Option<&'a str>,
    pub checks: Option<&'a ChecksLoaded>,
    pub approvals: &'a [Approval],
    pub ledger: &'a [Row],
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

enum Role {
    Pr,
    Train,
    Repro,
}

fn role_sets(ci: &Ci, role: &Role) -> Vec<String> {
    match role {
        Role::Pr => ci.pr.keys().cloned().collect(),
        Role::Train => ci.train.keys().cloned().collect(),
        Role::Repro => ci.repro.keys().cloned().collect(),
    }
}

fn approval_of<'a>(approvals: &'a [Approval], folder: &str, set: &str) -> Option<&'a Approval> {
    approvals
        .iter()
        .find(|a| a.set == set && same_folder(&a.project, folder))
}

fn origin_of(inputs: &Inputs<'_>, role: &Role) -> Origin {
    let (Some(folder), Some(loaded)) = (inputs.folder, inputs.checks) else {
        return Origin::delivery(Why::NoFolder, None);
    };
    if loaded.error.is_some() {
        return Origin::delivery(Why::ChecksBroken, None);
    }
    let Some(file) = &loaded.file else {
        return Origin::delivery(Why::NoChecksFile, None);
    };
    let sets = role_sets(&file.ci, role);
    if sets.is_empty() {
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
        match SetState::of(approval_of(inputs.approvals, folder, name), hash) {
            SetState::Approved => {}
            SetState::Changed => return Origin::delivery(Why::Changed, Some(name.clone())),
            SetState::NotApproved => {
                return Origin::delivery(Why::NotApproved, Some(name.clone()))
            }
        }
    }
    Origin::checks(sets)
}

fn names(ci: &Ci, role: &Role, sets: &[String]) -> Vec<String> {
    let map: BTreeMap<String, Vec<String>> = match role {
        Role::Pr => ci.pr.clone(),
        Role::Train => ci.train.clone(),
        Role::Repro => ci
            .repro
            .iter()
            .map(|(set, name)| (set.clone(), vec![name.clone()]))
            .collect(),
    };
    let mut out: Vec<String> = Vec::new();
    for set in sets {
        for name in map.get(set).into_iter().flatten() {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
    }
    out
}

fn picked(inputs: &Inputs<'_>, role: &Role) -> (Option<Vec<String>>, Origin) {
    let origin = origin_of(inputs, role);
    if origin.from != Place::Checks {
        return (None, origin);
    }
    let file = inputs.checks.and_then(|l| l.file.as_ref());
    let list = file.map(|f| names(&f.ci, role, &origin.sets));
    match list {
        Some(list) if !list.is_empty() => (Some(list), origin),
        _ => (None, Origin::delivery(Why::NoCi, None)),
    }
}

fn row_is_flaky(row: &Row, inputs: &Inputs<'_>) -> bool {
    let ours = row.project == inputs.repo
        || inputs
            .folder
            .is_some_and(|folder| same_folder(&row.project, folder));
    ours && row.kind == Kind::Test
        && row.state == LedgerState::Accepted
        && row.hits.iter().any(|h| h.source == LedgerSource::Ci)
}

pub fn flaky_of(row: &Row) -> Flaky {
    let (tool, test) = row
        .fingerprint
        .split_once(':')
        .unwrap_or(("", row.fingerprint.as_str()));
    Flaky {
        tool: tool.to_string(),
        test: test.to_string(),
        fingerprint: row.fingerprint.clone(),
    }
}

fn flaky(inputs: &Inputs<'_>) -> (Option<Vec<Flaky>>, Origin) {
    let mut list: Vec<Flaky> = inputs
        .ledger
        .iter()
        .filter(|row| row_is_flaky(row, inputs))
        .map(flaky_of)
        .collect();
    if list.is_empty() {
        return (None, Origin::delivery(Why::NoFlaky, None));
    }
    list.sort_by(|a, b| a.fingerprint.cmp(&b.fingerprint));
    list.dedup_by(|a, b| a.fingerprint == b.fingerprint);
    let origin = Origin {
        from: Place::Ledger,
        sets: Vec::new(),
        why: None,
        set: None,
        count: Some(list.len()),
    };
    (Some(list), origin)
}

pub fn resolve(inputs: &Inputs<'_>) -> Resolved {
    let (pr, checks_pr) = picked(inputs, &Role::Pr);
    let (train, checks_train) = picked(inputs, &Role::Train);
    let (repro, bug_repro) = picked(inputs, &Role::Repro);
    let (flaky, flaky_origin) = flaky(inputs);
    Resolved {
        pr,
        train,
        repro: repro.and_then(|list| list.into_iter().next()),
        flaky,
        sources: Sources {
            checks_pr,
            checks_train,
            bug_repro,
            flaky: flaky_origin,
        },
    }
}

pub fn none() -> Resolved {
    resolve(&Inputs {
        repo: "",
        folder: None,
        checks: None,
        approvals: &[],
        ledger: &[],
    })
}

pub fn apply(config: &mut Config, resolved: &Resolved) {
    if let Some(pr) = &resolved.pr {
        config.checks.pr = pr.clone();
    }
    if let Some(train) = &resolved.train {
        config.checks.train = train.clone();
    }
    if let Some(repro) = &resolved.repro {
        config.bug_repro.check = repro.clone();
    }
}
