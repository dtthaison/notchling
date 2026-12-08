use super::engine::Catalog;
use super::registry::{Machine, MachineOs};
use super::step::{SetupStep, StepId};
use super::{
    repo_steps, steps_git, steps_machine, steps_master, steps_node, steps_node_logins, steps_repo,
    steps_sd, steps_secret, steps_selfupdate, steps_versions, token_scope,
};
use crate::code_host::HostRules;
use std::sync::Arc;

pub fn steps(m: &Machine, all: &[Machine]) -> Vec<SetupStep> {
    let mut out = Vec::new();
    let node_only = m.node.is_some() && m.sd_worker().is_none();
    for step in steps_machine::all(m) {
        if node_only && [StepId::BASE_TOOLS, StepId::XCODE].contains(&step.id) {
            continue;
        }
        let after = step.id == StepId::CLAUDE_CODE;
        let reachable = step.id == StepId::REACHABLE;
        out.push(step);
        if reachable && m.node.is_some() {
            if node_only {
                out.push(steps_git::step(m));
            }
            out.extend(steps_node::steps(m));
            out.extend(steps_master::steps(m));
            out.extend(steps_node_logins::steps(m));
        }
        if after {
            out.push(steps_secret::claude_login(m));
            out.push(steps_versions::tool_versions(m));
            out.extend(steps_selfupdate::steps(m));
        }
    }
    if let Some(job) = m.sd_worker() {
        for repo in &job.repos {
            out.extend(repo_steps::steps(m, repo, &HostRules::default()));
        }
        for step in steps_sd::all(m, job, all) {
            let after = step.id == StepId::PLUGINS;
            out.push(step);
            if after {
                out.push(steps_secret::issues_token(m, job));
                out.push(token_scope::step(m, job));
            }
        }
    }
    if m.os == Some(MachineOs::Linux) {
        let mac_only = [StepId::STAYS_AWAKE, StepId::FILEVAULT, StepId::XCODE];
        out.retain(|s| !mac_only.contains(&s.id));
    }
    out
}

pub fn standard() -> Catalog {
    Catalog {
        steps: Arc::new(steps),
        usages: Arc::new(steps_secret::usages),
        deliver: Arc::new(steps_secret::deliver),
        toggle_script: Arc::new(steps_sd::toggle_script),
        offers_replace: Arc::new(steps_repo::offers_replace),
    }
}
