use super::{check_spec, start_args};
use crate::cluster::adapters::{AGENT_SECRETS, NO_ENDPOINT};
use crate::cluster::id::{NodeId, Tool};
use crate::cluster::jobs::JobSpec;
use crate::cluster::shell_job::CODEX_SECRETS;
use serde_json::{json, Value};

fn spec(tool: Tool, args: Value, secrets: &[&str]) -> JobSpec {
    JobSpec {
        node: NodeId::parse(&format!("{:016x}", 7)).unwrap(),
        tool,
        cwd: "/w/app".to_string(),
        args,
        secrets: secrets.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn each_tool_gets_its_folder_under_its_own_key() {
    for (tool, key) in [
        (Tool::Claude, "folder"),
        (Tool::Codex, "draft_folder"),
        (Tool::Agy, "draft_folder"),
        (Tool::Shell, "cwd"),
        (Tool::Agent, "folder"),
    ] {
        let args = start_args(&spec(tool, json!({"text": "hi"}), &[]), "j1");
        assert_eq!(args[key], "/w/app", "{tool:?}");
        assert_eq!(args["job"], "j1");
        assert_eq!(args["text"], "hi");
    }
}

#[test]
fn an_agent_job_keeps_its_endpoint_and_model_for_the_worker() {
    let args = json!({"text": "hi", "endpoint": "local", "model": "m1"});
    let started = start_args(&spec(Tool::Agent, args, &[]), "j2");
    assert_eq!(started["endpoint"], "local");
    assert_eq!(started["model"], "m1");
    assert_eq!(started["folder"], "/w/app");
}

#[test]
fn an_agent_job_without_an_endpoint_is_refused() {
    let refused = check_spec(&spec(Tool::Agent, json!({"text": "hi"}), &[])).unwrap_err();
    assert_eq!(refused.message, NO_ENDPOINT);
    let blank = json!({"text": "hi", "endpoint": " "});
    assert!(check_spec(&spec(Tool::Agent, blank, &[])).is_err());
    let named = json!({"text": "hi", "endpoint": "local"});
    assert!(check_spec(&spec(Tool::Agent, named, &[])).is_ok());
}

#[test]
fn codex_and_agent_jobs_take_no_secrets_and_the_others_may() {
    let named = json!({"text": "hi", "endpoint": "local"});
    let agent = check_spec(&spec(Tool::Agent, named, &["k"])).unwrap_err();
    assert_eq!(agent.message, AGENT_SECRETS);
    let codex = check_spec(&spec(Tool::Codex, json!({"text": "hi"}), &["k"])).unwrap_err();
    assert_eq!(codex.message, CODEX_SECRETS);
    for tool in [Tool::Claude, Tool::Agy, Tool::Shell] {
        assert!(
            check_spec(&spec(tool, json!({}), &["k"])).is_ok(),
            "{tool:?}"
        );
    }
}
