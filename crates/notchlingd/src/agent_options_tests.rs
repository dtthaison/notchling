use crate::acting_ops::ActingOps;
use crate::acting_ops_tests::{app, setup_in};
use crate::agent_runner::tests::{rig_with, Rig, A};
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_agent::transcript::{self, Line};
use notchling_engine::control::FakeLauncher;
use notchling_engine::sessions::Roots;
use notchling_engine::tools::notchling_agent::lease;
use notchling_engine::tools::notchling_agent::list;
use notchling_local_api::{ops, ApiError, ErrorCode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

struct World {
    ops: ActingOps,
    rig: Rig,
}

fn world(on: bool) -> World {
    let launcher = Arc::new(FakeLauncher::default());
    let tmp = std::env::temp_dir().join(format!("notchlingd-options-{}", std::process::id()));
    let roots = Roots {
        main_dir: tmp.join("claude"),
        lanes_file: tmp.join("lanes.json"),
    };
    let ops = setup_in(on, &[], json!([]), roots, Some(launcher)).ops;
    let rig = rig_with(ops.acting_switch(), false);
    let mut registry = Registry::default();
    let mut row = Saved::new("gpu", "custom", "http://100.64.0.9:8000/v1");
    row.models = vec!["a".into(), "b".into()];
    registry.upsert(row);
    let mut old = Saved::new("local-qwen", "custom", "http://100.64.0.9:8001/v1");
    old.models = vec!["qwen3.5-9b".into(), "qwen3".into()];
    registry.upsert(old);
    registry.save(&rig.dir.0.join(FILE)).unwrap();
    std::fs::create_dir_all(rig.dir.0.join("work")).unwrap();
    let ops = ops
        .with_agent_home(rig.dir.0.join("agent"), rig.dir.0.join("trash"))
        .with_agent_data(rig.dir.0.clone());
    ops.attach_agents(rig.hosts.clone());
    if let Some(path) = list::find(&rig.dir.0.join("agent"), A) {
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3_600);
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    World { ops, rig }
}

impl World {
    fn call(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.ops.call(&app(), op, &args)
    }

    fn set(&self, id: &str, config: &str, value: &str) -> Result<Value, ApiError> {
        self.call(
            ops::AGENT_SET_OPTION,
            json!({"id": id, "config": config, "value": value}),
        )
    }

    fn start(&self) -> String {
        let folder = self.rig.dir.0.join("work");
        let started = self
            .call(
                ops::SESSION_NEW,
                json!({"folder": folder.to_str().unwrap(), "tool": "agent",
                    "endpoint": "gpu", "model": "a"}),
            )
            .unwrap();
        started["session"].as_str().unwrap().to_string()
    }

    fn sent(&self) -> Vec<Value> {
        self.rig
            .spawner
            .spawned()
            .iter()
            .flat_map(|h| h.requests("session/set_config_option"))
            .collect()
    }

    fn transcript(&self) -> PathBuf {
        list::find(&self.rig.dir.0.join("agent"), A).unwrap()
    }

    fn configs(&self) -> Vec<Line> {
        transcript::read(&self.transcript())
            .unwrap()
            .into_iter()
            .map(|r| r.line)
            .filter(|l| matches!(l, Line::Config { .. }))
            .collect()
    }
}

#[test]
fn a_hosted_session_gets_session_set_config_option_and_shows_the_new_value() {
    let w = world(true);
    let id = w.start();
    let reply = w.set(&id, "model", "b").unwrap();
    assert_eq!(reply["applied"], true);
    assert_eq!(reply["saved"], false);
    let sent = w.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["params"]["sessionId"], "s0");
    assert_eq!(sent[0]["params"]["configId"], "model");
    assert_eq!(sent[0]["params"]["value"], "b");
    let state = w.call(ops::AGENT_STATE, json!({"id": id})).unwrap();
    assert_eq!(state["options"][0]["current"], "b");
}

#[test]
fn a_model_the_host_does_not_list_is_refused_and_nothing_is_sent() {
    let w = world(true);
    let id = w.start();
    let e = w.set(&id, "model", "zz").unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    assert!(e.message.contains("zz"), "{}", e.message);
    assert!(w.sent().is_empty());
}

#[test]
fn full_is_never_set_by_this_op_and_nothing_is_sent() {
    let w = world(true);
    let id = w.start();
    let e = w.set(&id, "mode", "full").unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(w.sent().is_empty());
    let e = w
        .set(&format!("notchling:{A}"), "mode", "full")
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(w.configs().is_empty());
}

#[test]
fn an_option_set_with_no_host_is_saved_for_the_next_open() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let reply = w.set(&id, "model", "qwen3").unwrap();
    assert_eq!(reply["applied"], false);
    assert_eq!(reply["saved"], true);
    w.set(&id, "mode", "plan").unwrap();
    w.set(&id, "effort", "high").unwrap();
    assert!(w.sent().is_empty());
    assert!(!w.rig.hosts.is_open(&id));
    let configs = w.configs();
    assert_eq!(configs.len(), 3);
    assert!(matches!(&configs[0], Line::Config { model: Some(m), .. } if m == "qwen3"));
    assert!(matches!(&configs[1], Line::Config { mode: Some(m), .. } if m == "plan"));
    assert!(matches!(&configs[2], Line::Config { effort: Some(e), .. } if e == "high"));
    w.ops.resume_session(&json!({"id": id})).unwrap();
    assert!(w.rig.hosts.is_open(A));
}

#[test]
fn a_saved_model_must_be_in_the_endpoints_list() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let e = w.set(&id, "model", "gpt-nope").unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(e.message.contains("qwen3"), "{}", e.message);
    let e = w.set(&id, "effort", "default").unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(w.configs().is_empty());
}

#[test]
fn a_session_running_somewhere_else_is_not_written_to() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let home = w.rig.dir.0.join("agent");
    let path = lease::lock_path(&home, A);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let pid = std::process::id();
    std::fs::write(
        &path,
        lease::render(lease::Holder {
            pid,
            start: lease::start_of(pid).unwrap_or(0),
        }),
    )
    .unwrap();
    let e = w.set(&id, "model", "qwen3").unwrap_err();
    assert!(e.message.contains("somewhere else"), "{}", e.message);
    assert!(w.configs().is_empty());
}

#[test]
fn acting_off_and_bad_arguments_change_nothing() {
    let w = world(false);
    let id = format!("notchling:{A}");
    let e = w.set(&id, "model", "qwen3").unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(w.configs().is_empty());
    let w = world(true);
    for (id, config, value) in [
        ("abc", "model", "qwen3"),
        ("00000000000000a1/notchling:abc", "model", "qwen3"),
        (id.as_str(), "network", "on"),
        (id.as_str(), "model", ""),
        ("notchling:nope", "model", "qwen3"),
    ] {
        assert!(w.set(id, config, value).is_err(), "{id} {config}");
    }
    assert!(w
        .call(ops::AGENT_SET_OPTION, json!({"id": id, "config": "model"}))
        .is_err());
    assert!(w.configs().is_empty());
    assert_eq!(
        w.ops.spec(ops::AGENT_SET_OPTION),
        Some(notchling_local_api::OpSpec::APP)
    );
}

#[test]
fn a_lease_held_with_no_readable_holder_is_not_written_to() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let home = w.rig.dir.0.join("agent");
    let path = lease::lock_path(&home, A);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .unwrap();
    file.try_lock().unwrap();
    let e = w.set(&id, "model", "qwen3").unwrap_err();
    assert!(e.message.contains("somewhere else"), "{}", e.message);
    assert!(w.configs().is_empty());
    drop(file);
    w.set(&id, "model", "qwen3").unwrap();
    assert_eq!(w.configs().len(), 1);
}

#[test]
fn a_save_leaves_no_lease_behind_for_the_next_open() {
    let w = world(true);
    let id = format!("notchling:{A}");
    w.set(&id, "mode", "plan").unwrap();
    let home = w.rig.dir.0.join("agent");
    assert!(notchling_agent::lease::Lease::acquire(&home, A).is_some());
}

#[test]
fn an_endpoint_with_no_listed_models_refuses_a_saved_model() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let mut registry = Registry::load(&w.rig.dir.0.join(FILE)).unwrap();
    let mut row = Saved::new("local-qwen", "custom", "http://100.64.0.9:8001/v1");
    row.models = Vec::new();
    registry.upsert(row);
    registry.save(&w.rig.dir.0.join(FILE)).unwrap();
    let e = w.set(&id, "model", "anything-goes").unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(e.message.contains("no listed models"), "{}", e.message);
    assert!(w.configs().is_empty());
    w.set(&id, "mode", "plan").unwrap();
    assert_eq!(w.configs().len(), 1);
}

#[test]
fn a_saved_model_is_refused_when_the_daemon_has_no_endpoint_data() {
    let launcher = Arc::new(FakeLauncher::default());
    let tmp =
        std::env::temp_dir().join(format!("notchlingd-options-nodata-{}", std::process::id()));
    let roots = Roots {
        main_dir: tmp.join("claude"),
        lanes_file: tmp.join("lanes.json"),
    };
    let ops = setup_in(true, &[], json!([]), roots, Some(launcher)).ops;
    let rig = rig_with(ops.acting_switch(), false);
    let ops = ops.with_agent_home(rig.dir.0.join("agent"), rig.dir.0.join("trash"));
    let id = format!("notchling:{A}");
    let e = ops
        .call(
            &app(),
            ops::AGENT_SET_OPTION,
            &json!({"id": id, "config": "model", "value": "qwen3"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let path = list::find(&rig.dir.0.join("agent"), A).unwrap();
    let configs = transcript::read(&path)
        .unwrap()
        .into_iter()
        .filter(|r| matches!(r.line, Line::Config { .. }))
        .count();
    assert_eq!(configs, 0);
}

#[test]
fn an_open_waits_while_an_option_save_holds_the_session_lock() {
    let w = world(true);
    let hosts = w.rig.hosts.clone();
    let lock = hosts.session_lock(A);
    let guard = lock.lock().unwrap();
    let (told, heard) = std::sync::mpsc::channel();
    let opener = {
        let hosts = hosts.clone();
        std::thread::spawn(move || {
            let opened = hosts.open(A);
            let _ = told.send(opened.is_ok());
        })
    };
    assert!(heard
        .recv_timeout(std::time::Duration::from_millis(200))
        .is_err());
    assert!(w.rig.spawner.spawned().is_empty());
    drop(guard);
    assert_eq!(
        heard.recv_timeout(std::time::Duration::from_secs(10)),
        Ok(true)
    );
    opener.join().unwrap();
    assert_eq!(w.rig.spawner.spawned().len(), 1);
}

#[test]
fn a_session_lock_on_one_session_does_not_hold_up_another() {
    let w = world(true);
    let hosts = w.rig.hosts.clone();
    let lock = hosts.session_lock("00000000000000b2");
    let _guard = lock.lock().unwrap();
    let (told, heard) = std::sync::mpsc::channel();
    let opener = std::thread::spawn(move || {
        let _ = told.send(hosts.open(A).is_ok());
    });
    assert_eq!(
        heard.recv_timeout(std::time::Duration::from_secs(10)),
        Ok(true)
    );
    opener.join().unwrap();
}

#[test]
fn a_transcript_written_a_moment_ago_with_no_holder_is_not_written_to() {
    let w = world(true);
    let id = format!("notchling:{A}");
    std::fs::File::options()
        .write(true)
        .open(w.transcript())
        .unwrap()
        .set_modified(std::time::SystemTime::now())
        .unwrap();
    let e = w.set(&id, "model", "qwen3").unwrap_err();
    assert!(e.message.contains("somewhere else"), "{}", e.message);
    assert!(w.configs().is_empty());
}

#[test]
fn an_option_set_on_a_host_that_is_closing_is_saved_once_it_is_gone() {
    let w = world(true);
    let id = format!("notchling:{A}");
    w.rig.hosts.open(A).unwrap();
    w.rig.hosts.stop(A).unwrap();
    let reply = w.set(&id, "mode", "plan").unwrap();
    assert_eq!(reply["saved"], true, "{reply}");
    assert_eq!(reply["applied"], false);
    assert_eq!(w.configs().len(), 1);
}
