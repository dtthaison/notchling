use super::{
    build, AgentRunner, DispatchCalls, NodeReporter, AGENT_TOO_LONG, EXE_RESERVE, NODE_AGENT_RUN,
    NODE_OPS, NO_AGENT, TOOL_USAGE,
};
use crate::cluster_dispatch_delegate::DelegateRunner;
use crate::cluster_node::LocalCalls;
use crate::cluster_testkit::{Dir, FakeCalls};
use crate::shell_jobs::ShellJobs;
use notchling_engine::cluster::adapters::AGENT_SECRETS;
use notchling_engine::cluster::agent_job::endpoint_missing;
use notchling_engine::cluster::shell_job::MAX_COMMAND;
use notchling_engine::cluster::wire::{Origin, OriginTier};
use notchling_engine::cluster::{NodeId, Tool};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

fn node(n: u8) -> NodeId {
    NodeId::parse(&format!("{n:016x}")).unwrap()
}

fn shown(err: impl std::fmt::Debug) -> String {
    format!("{err:?}")
}

struct NoRuns;

impl DelegateRunner for NoRuns {
    fn run(&self, _args: &[String]) -> (i32, String, String) {
        (1, String::new(), String::new())
    }

    fn records(&self) -> Vec<notchling_engine::delegate::record::Delegation> {
        Vec::new()
    }
}

fn calls(dir: &Dir, agent: Option<AgentRunner>) -> DispatchCalls {
    let shells = ShellJobs::new(dir.path().to_path_buf(), Arc::new(NodeReporter::default()));
    DispatchCalls::new(
        Arc::new(FakeCalls::default()),
        shells,
        Arc::new(NoRuns),
        Arc::new(|| true),
    )
    .with_agent(agent)
}

fn origin() -> Origin {
    Origin {
        node: node(1),
        tier: OriginTier::App,
    }
}

fn agent_args(dir: &Dir) -> Value {
    json!({
        "job": "j1",
        "folder": dir.path().to_string_lossy(),
        "text": "fix it",
        "endpoint": "local",
    })
}

#[test]
fn a_job_names_each_tool_and_the_agent_one_carries_its_endpoint() {
    for (name, tool) in [
        ("claude", Tool::Claude),
        ("codex", Tool::Codex),
        ("agy", Tool::Agy),
        ("shell", Tool::Shell),
        ("agent", Tool::Agent),
    ] {
        let mut args =
            json!({"node": node(2), "key": "k", "tool": name, "cwd": "/w", "text": "hi"});
        if name == "shell" {
            args = json!({"node": node(2), "key": "k", "tool": name, "cwd": "/w", "command": "ls"});
        }
        if tool == Tool::Agent {
            args["endpoint"] = json!(" local ");
            args["model"] = json!("m1");
        }
        let (_, spec) = build(&args, OriginTier::App).unwrap();
        assert_eq!(spec.tool, tool, "{name}");
    }
    let args = json!({"node": node(2), "key": "k", "tool": "agent", "cwd": "/w", "text": "hi", "endpoint": " local ", "model": "m1"});
    let (_, spec) = build(&args, OriginTier::App).unwrap();
    assert_eq!(
        spec.args,
        json!({"text": "hi", "endpoint": "local", "model": "m1"})
    );
}

#[test]
fn an_agent_job_without_a_model_is_refused_before_approval() {
    let args = json!({"node": node(2), "key": "k", "tool": "agent", "cwd": "/w", "text": "hi", "endpoint": "local"});
    assert!(shown(build(&args, OriginTier::App).unwrap_err()).contains("model is needed"));
    let mut blank = args;
    blank["model"] = json!("  ");
    assert!(shown(build(&blank, OriginTier::App).unwrap_err()).contains("model is needed"));
}

#[test]
fn an_agent_job_whose_command_would_not_fit_is_refused_before_approval() {
    let fits = MAX_COMMAND - EXE_RESERVE - 200;
    let mut args = json!({"node": node(2), "key": "k", "tool": "agent", "cwd": "/w", "endpoint": "local", "model": "m1"});
    args["text"] = json!("a".repeat(fits));
    assert!(build(&args, OriginTier::App).is_ok());
    args["text"] = json!("'".repeat(fits / 2));
    assert!(shown(build(&args, OriginTier::App).unwrap_err()).contains(AGENT_TOO_LONG));
    args["text"] = json!("a".repeat(MAX_COMMAND - EXE_RESERVE));
    assert!(shown(build(&args, OriginTier::App).unwrap_err()).contains(AGENT_TOO_LONG));
}

#[test]
fn an_agent_job_without_an_endpoint_or_with_secrets_is_refused() {
    let base = json!({"node": node(2), "key": "k", "tool": "agent", "cwd": "/w", "text": "hi"});
    assert!(shown(build(&base, OriginTier::App).unwrap_err()).contains("endpoint is needed"));
    let mut secret = base.clone();
    secret["endpoint"] = json!("local");
    secret["model"] = json!("m1");
    secret["secrets"] = json!(["k"]);
    assert!(shown(build(&secret, OriginTier::App).unwrap_err()).contains(AGENT_SECRETS));
    let mut unknown = base;
    unknown["tool"] = json!("gemini");
    assert!(shown(build(&unknown, OriginTier::App).unwrap_err()).contains(TOOL_USAGE));
}

#[test]
fn agent_run_is_a_node_op() {
    assert!(NODE_OPS.contains(&NODE_AGENT_RUN));
}

#[test]
fn a_worker_without_the_endpoint_refuses_the_job_and_starts_nothing() {
    let dir = Dir::new("agent-run-missing");
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = asked.clone();
    let runner = AgentRunner {
        exe: "/bin/echo".to_string(),
        has_endpoint: Arc::new(move |name: &str| {
            seen.lock().unwrap().push(name.to_string());
            false
        }),
    };
    let calls = calls(&dir, Some(runner));
    let err = calls
        .call(NODE_AGENT_RUN, &agent_args(&dir), &origin())
        .unwrap_err();
    assert!(shown(&err).contains(&endpoint_missing("local")), "{err:?}");
    assert_eq!(*asked.lock().unwrap(), vec!["local".to_string()]);
    assert!(!dir
        .path()
        .join("cluster")
        .join("jobs")
        .join("j1.log")
        .exists());
}

#[test]
fn a_worker_that_runs_no_agent_jobs_says_so() {
    let dir = Dir::new("agent-run-none");
    let err = calls(&dir, None)
        .call(NODE_AGENT_RUN, &agent_args(&dir), &origin())
        .unwrap_err();
    assert!(shown(err).contains(NO_AGENT));
}

#[test]
fn an_agent_run_without_an_endpoint_is_refused_before_the_lookup() {
    let dir = Dir::new("agent-run-blank");
    let runner = AgentRunner {
        exe: "/bin/echo".to_string(),
        has_endpoint: Arc::new(|_: &str| -> bool { panic!("no lookup without a name") }),
    };
    let mut args = agent_args(&dir);
    args["endpoint"] = json!("");
    let err = calls(&dir, Some(runner))
        .call(NODE_AGENT_RUN, &args, &origin())
        .unwrap_err();
    assert!(shown(err).contains("endpoint is needed"));
}
