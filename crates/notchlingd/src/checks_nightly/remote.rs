use super::worker::{Task, WORKER};
use crate::cluster_asks::Admin;
use crate::cluster_dispatch::DispatchOps;
use crate::cluster_workspace_send::{NodePeers, Peers};
use notchling_engine::checks::nightly::{default_branch, valid_repo, Machine, Pin};
use notchling_engine::cluster::NodeId;
use notchling_engine::providers::http::{HttpClient, HttpRequest, Trust};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub(crate) trait Fleet: Send + Sync {
    fn status(&self) -> Value;
    fn organization(&self, name: &str) -> Option<String>;
    fn verify(&self, name: &str, node: &str) -> bool;
    fn call(&self, node: &str, args: Value) -> Option<Value>;
    fn dispatch(&self, node: &str, key: &str, task: &Task) -> Result<Value, String>;
}

pub(crate) struct Live {
    pub admin: Arc<dyn Admin>,
    pub dispatch: Arc<DispatchOps>,
    pub peers: Arc<NodePeers>,
}

impl Fleet for Live {
    fn status(&self) -> Value {
        self.admin.status()
    }

    fn organization(&self, name: &str) -> Option<String> {
        self.admin.organization_of(name)
    }

    fn verify(&self, name: &str, node: &str) -> bool {
        self.admin.node_of(name).as_deref() == Some(node)
    }

    fn call(&self, node: &str, args: Value) -> Option<Value> {
        self.peers.call(&NodeId::parse(node)?, WORKER, args).ok()
    }

    fn dispatch(&self, node: &str, key: &str, task: &Task) -> Result<Value, String> {
        self.dispatch
            .nightly(node, key, json!(task))
            .map_err(|e| e.message)
    }
}

pub(super) fn primary(status: &Value) -> bool {
    status["me"].is_string() && status["cluster"]["home"] == status["me"]
}

pub(super) fn machines(fleet: &dyn Fleet, org: &str) -> Vec<Machine> {
    let status = fleet.status();
    if !primary(&status) {
        return vec![];
    }
    let Some(members) = status["members"].as_array() else {
        return vec![];
    };
    members
        .iter()
        .filter_map(|m| {
            let name = m["name"].as_str()?;
            let node = m["id"].as_str()?;
            if m["state"] != "active"
                || m["online"] != true
                || status["me"] == node
                || members
                    .iter()
                    .filter(|other| {
                        other["state"] == "active"
                            && other["name"]
                                .as_str()
                                .is_some_and(|s| s.eq_ignore_ascii_case(name))
                    })
                    .count()
                    != 1
                || fleet.organization(name)?.as_str() != org
            {
                return None;
            }
            let mut conditions: super::Conditions =
                serde_json::from_value(fleet.call(node, json!({}))?).ok()?;
            if status["jobs"].as_array().is_some_and(|jobs| {
                jobs.iter().any(|j| {
                    j["node"] == node
                        && matches!(j["state"].as_str(), Some("dispatching" | "running"))
                })
            }) {
                conditions.idle = false;
            }
            Some(Machine {
                node: node.into(),
                name: name.into(),
                organization: org.into(),
                conditions,
            })
        })
        .collect()
}

pub(super) const PRIVATE: &str = "private_or_missing_repo";
pub(super) const FORK: &str = "fork_repo";
pub(super) const UNVERIFIED: &str = "unverified_default_branch";

pub(super) fn resolve(http: &dyn HttpClient, repo: &str) -> Result<Pin, &'static str> {
    if !valid_repo(repo) {
        return Err(UNVERIFIED);
    }
    let read = |suffix: &str| -> Result<Value, &'static str> {
        let response = http
            .send(&HttpRequest {
                method: "GET",
                url: notchling_engine::forge::github::repo_api_url(repo, suffix),
                headers: vec![("User-Agent".into(), "Notchling".into())],
                body: None,
                timeout: Duration::from_secs(6),
                trust: Trust::System,
            })
            .map_err(|_| UNVERIFIED)?;
        match response.status {
            200 => serde_json::from_slice(&response.body).map_err(|_| UNVERIFIED),
            404 if suffix.is_empty() => Err(PRIVATE),
            _ => Err(UNVERIFIED),
        }
    };
    let metadata = read("")?;
    if metadata["fork"] == true {
        return Err(FORK);
    }
    let branch = default_branch(repo, &metadata).ok_or(UNVERIFIED)?;
    let head = read(&format!("/git/ref/heads/{branch}"))?;
    Pin::resolve(repo, &metadata, &head).ok_or(UNVERIFIED)
}
