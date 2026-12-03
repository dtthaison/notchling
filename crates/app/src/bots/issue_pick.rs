use notchling_engine::bots::issue_policy::Policy;
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::json;

use crate::acting::Request;

pub fn title(policy: Policy) -> &'static str {
    match policy {
        Policy::Ask => t::bots::issue_policy_ask(),
        Policy::Small => t::bots::issue_policy_small(),
        Policy::Off => t::bots::issue_policy_off(),
    }
}

pub fn tip(policy: Policy) -> &'static str {
    match policy {
        Policy::Ask => t::bots::issue_policy_ask_tip(),
        Policy::Small => t::bots::issue_policy_small_tip(),
        Policy::Off => t::bots::issue_policy_off_tip(),
    }
}

pub fn options() -> Vec<(String, String)> {
    Policy::ALL
        .into_iter()
        .map(|p| (p.as_str().to_owned(), title(p).to_owned()))
        .collect()
}

pub fn request(project: &str, key: &str) -> Option<Request> {
    let policy = Policy::parse(key)?;
    Some(Request {
        op: ops::PROJECTS_SET,
        args: json!({"project": project, "issuePolicy": policy.as_str()}),
    })
}
