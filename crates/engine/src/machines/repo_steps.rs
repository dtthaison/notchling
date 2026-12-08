use super::registry::{Machine, MachineRepo};
use super::step::{Cadence, CheckResult, Probe, SetupStep, StepFix, StepId};
use super::steps_repo;
use crate::code_host::{HostKind, HostRules};

const NEEDS_A_REMOTE: &str =
    "A job's repository needs a GitHub address (owner/name) or a remote the machine can reach.";

pub fn steps(m: &Machine, repo: &MachineRepo, rules: &HostRules) -> Vec<SetupStep> {
    match repo.kind(rules) {
        HostKind::Github => steps_repo::all(m, repo),
        HostKind::Git | HostKind::None => vec![SetupStep::new(
            StepId::deploy_key(&repo.github),
            format!("Deploy key ({})", repo.github),
            vec![StepId::REACHABLE, StepId::BASE_TOOLS],
            Cadence::Slow,
            Probe::local(|_| CheckResult::fail(NEEDS_A_REMOTE)),
            StepFix::HowTo(NEEDS_A_REMOTE.into()),
        )],
    }
}
