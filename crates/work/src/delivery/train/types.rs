use crate::delivery::config::branch_ok;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadyPull {
    pub number: u64,
    pub title: String,
    pub head: String,
    pub draft: bool,
    pub approved_at_head: bool,
    pub gate_ok: bool,
    pub checks_green: bool,
    pub base_resolvable: bool,
    pub ready_at: u64,
    pub priority: bool,
    pub alone: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate_why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub number: u64,
    pub head: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Eject {
    pub number: u64,
    pub head: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flaky {
    pub test: String,
    pub check: String,
    pub os: Option<String>,
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub number: u64,
    pub open: bool,
    pub head: String,
    pub approved_at_head: bool,
    pub changes_requested: bool,
    pub mergeable: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub eject: Eject,
    pub approval: bool,
}

pub fn ref_name(branch: &str, n: u64) -> Option<String> {
    if n == 0 || !branch_ok(branch) {
        return None;
    }
    Some(format!("train/{branch}/{n}"))
}
