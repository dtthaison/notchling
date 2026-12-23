use crate::acting_ops::ActingOps;
use crate::acting_ops_tests::{app, setup_in};
use crate::agent_runner::tests::{rig_with, Rig, A};
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_engine::control::FakeLauncher;
use notchling_engine::sessions::Roots;
use notchling_local_api::{ops, ErrorCode};
use serde_json::{json, Value};
use std::sync::Arc;

#[cfg_attr(not(unix), allow(dead_code))]
struct World {
    ops: ActingOps,
    pub rig: Rig,
    launcher: Arc<FakeLauncher>,
}

fn world(on: bool) -> World {
    let launcher = Arc::new(FakeLauncher::default());
    let tmp = std::env::temp_dir().join(format!("notchlingd-ops-{}", std::process::id()));
    let roots = Roots {
        main_dir: tmp.join("claude"),
        lanes_file: tmp.join("lanes.json"),
    };
    let ops = setup_in(on, &[], json!([]), roots, Some(launcher.clone())).ops;
    let rig = rig_with(ops.acting_switch(), false);
    let mut registry = Registry::default();
    let mut row = Saved::new("gpu", "custom", "http://100.64.0.9:8000/v1");
    row.models = vec!["qwen3".into()];
    registry.upsert(row);
    registry.save(&rig.dir.0.join(FILE)).unwrap();
    std::fs::create_dir_all(rig.dir.0.join("work")).unwrap();
    let ops = ops
        .with_agent_home(rig.dir.0.join("agent"), rig.dir.0.join("trash"))
        .with_agent_data(rig.dir.0.clone());
    ops.attach_agents(rig.hosts.clone());
    World { ops, rig, launcher }
}

impl World {
    fn call(&self, op: &str, args: Value) -> Result<Value, notchling_local_api::ApiError> {
        self.ops.call(&app(), op, &args)
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    fn start(&self) -> Value {
        let folder = self.rig.dir.0.join("work");
        self.call(
            ops::SESSION_NEW,
            json!({"folder": folder.to_str().unwrap(), "tool": "agent",
                "endpoint": "gpu", "model": "qwen3"}),
        )
        .unwrap()
    }
}

#[cfg(unix)]
#[test]
fn session_new_starts_the_session_in_the_daemon_and_opens_no_terminal() {
    let w = world(true);
    let reply = w.start();
    assert_eq!(reply["started"], true);
    assert_eq!(reply["session"], "notchling:s0");
    assert_eq!(reply["endpoint"], "gpu");
    assert_eq!(w.rig.spawner.calls().len(), 1);
    assert!(w.launcher.commands().is_empty());
    assert!(w.rig.hosts.is_open("notchling:s0"));
}

#[cfg(unix)]
#[test]
fn session_new_with_acting_off_is_refused_and_spawns_nothing() {
    let w = world(false);
    let folder = w.rig.dir.0.join("work");
    let e = w
        .call(
            ops::SESSION_NEW,
            json!({"folder": folder.to_str().unwrap(), "tool": "agent",
                "endpoint": "gpu", "model": "qwen3"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(w.rig.spawner.calls().is_empty());
}

#[cfg(unix)]
#[test]
fn terminal_writes_the_command_script_and_never_runs_it() {
    let w = world(true);
    let folder = w.rig.dir.0.join("work");
    let reply = w
        .call(
            ops::SESSION_NEW,
            json!({"folder": folder.to_str().unwrap(), "tool": "notchling",
                "endpoint": "gpu", "model": "qwen3", "terminal": true}),
        )
        .unwrap();
    assert_eq!(reply["started"], true);
    assert!(reply.get("session").is_none());
    assert!(w.rig.spawner.calls().is_empty());
    let commands = w.launcher.commands();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].argv[0], "/usr/bin/open");
    let path = std::path::PathBuf::from(&commands[0].argv[1]);
    assert!(
        path.starts_with(&w.rig.dir.0),
        "the script is under the temp data folder"
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("'--endpoint' 'gpu' '--model' 'qwen3' '--mode' 'ask'"));
}

#[cfg(unix)]
#[test]
fn interrupt_stop_and_state_reach_the_hosted_session() {
    let w = world(true);
    let id = w.start()["session"].as_str().unwrap().to_string();
    let state = w.call(ops::AGENT_STATE, json!({"id": id})).unwrap();
    assert_eq!(state["open"], true);
    assert_eq!(state["working"], false);
    assert!(w.call(ops::SESSION_INTERRUPT, json!({"id": id})).is_err());
    crate::agent_runner::tests::work(&w.rig, "s0");
    let state = w.call(ops::AGENT_STATE, json!({"id": id})).unwrap();
    assert_eq!(state["working"], true);
    assert_eq!(
        w.call(ops::SESSION_INTERRUPT, json!({"id": id})).unwrap(),
        json!({"sent": true})
    );
    assert_eq!(
        w.call(ops::SESSION_STOP, json!({"id": id})).unwrap(),
        json!({"stopped": true})
    );
    crate::agent_runner::tests::until("the host to close", || !w.rig.hosts.is_open("s0"));
}

#[test]
fn agent_state_takes_a_notchling_row_only() {
    let w = world(true);
    assert!(w.call(ops::AGENT_STATE, json!({"id": "abc"})).is_err());
    assert!(w.call(ops::AGENT_STATE, json!({})).is_err());
    let gone = w
        .call(ops::AGENT_STATE, json!({"id": "notchling:nope"}))
        .unwrap();
    assert_eq!(gone["open"], false);
    let remote = w
        .call(
            ops::AGENT_STATE,
            json!({"id": "00000000000000a1/notchling:s0"}),
        )
        .unwrap_err();
    assert_eq!(remote.code, ErrorCode::BadRequest);
    assert_eq!(
        w.ops.spec(ops::AGENT_STATE),
        Some(notchling_local_api::OpSpec::APP)
    );
}

#[test]
fn remove_closes_an_idle_host_then_trashes_and_refuses_a_working_one() {
    let w = world(true);
    let id = format!("notchling:{A}");
    w.ops.resume_session(&json!({"id": id})).unwrap();
    assert!(w.rig.hosts.is_open(A));
    crate::agent_runner::tests::work(&w.rig, A);
    let e = w.call(ops::SESSION_REMOVE, json!({"id": id})).unwrap_err();
    assert!(e.message.contains("still running"), "{}", e.message);
    assert!(w.rig.hosts.is_open(A));
    w.rig.hosts.interrupt(&id).unwrap();
    w.rig.hosts.stop(&id).unwrap();
    crate::agent_runner::tests::until("the host to close", || !w.rig.hosts.is_open(A));
    let removed = w.call(ops::SESSION_REMOVE, json!({"id": id}));
    assert_eq!(removed.unwrap(), json!({"removed": true}));
    assert!(w
        .rig
        .dir
        .0
        .join("trash")
        .join(format!("{A}.jsonl"))
        .is_file());
}

#[cfg(unix)]
#[test]
fn agent_trust_is_the_apps_alone_and_writes_the_trusted_list() {
    let w = world(true);
    assert_eq!(
        w.ops.spec(ops::AGENT_TRUST),
        Some(notchling_local_api::OpSpec::APP)
    );
    let folder = w.rig.dir.0.join("work");
    let reply = w
        .call(
            ops::AGENT_TRUST,
            json!({"folder": folder.to_str().unwrap()}),
        )
        .unwrap();
    assert_eq!(reply["trusted"], true);
    assert_eq!(reply["already"], false);
    let home = w.rig.dir.0.join("agent");
    assert!(notchling_engine::tools::notchling_agent::trust::listed(
        &home, &folder
    ));
    let again = w
        .call(
            ops::AGENT_TRUST,
            json!({"folder": folder.to_str().unwrap()}),
        )
        .unwrap();
    assert_eq!(again["already"], true);
}

#[test]
fn agent_trust_refuses_a_missing_folder_and_a_relative_one() {
    let w = world(true);
    assert!(w
        .call(ops::AGENT_TRUST, json!({"folder": "/no/such/folder"}))
        .is_err());
    assert!(w.call(ops::AGENT_TRUST, json!({"folder": "work"})).is_err());
    assert!(w.call(ops::AGENT_TRUST, json!({})).is_err());
}

#[test]
fn an_agent_caller_is_refused_agent_trust_with_the_app_only_reason() {
    let (_, data) = crate::commands::why_not(ops::AGENT_TRUST).expect("an agent path reason");
    assert_eq!(data["reason"], "app_only");
    assert_eq!(
        crate::acting_ops::ActingOps::spec(&world(true).ops, ops::AGENT_TRUST),
        Some(notchling_local_api::OpSpec::APP)
    );
}

#[test]
fn agent_trust_with_acting_off_is_refused_and_writes_nothing() {
    let w = world(false);
    let folder = w.rig.dir.0.join("work");
    let e = w
        .call(
            ops::AGENT_TRUST,
            json!({"folder": folder.to_str().unwrap()}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    let home = w.rig.dir.0.join("agent");
    assert!(!notchling_engine::tools::notchling_agent::trust::listed(
        &home, &folder
    ));
}
