use crate::acting_ops::ActingOps;
use crate::acting_ops_tests::{app, setup_in};
use crate::agent_runner::tests::{
    close_unlocked, home, open_unlocked, options, responder_unless, rig_answering, until, Quiet,
    Rig, A,
};
use crate::agent_runner::{close_wait, option_wait};
use crate::session_directory::Offered;
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_agent::transcript::{self, Line};
use notchling_engine::control::FakeLauncher;
use notchling_engine::sessions::Roots;
use notchling_engine::tools::notchling_agent::lease;
use notchling_engine::tools::notchling_agent::list;
use notchling_engine::tools::notchling_agent::remove;
use notchling_engine::tools::notchling_agent::Timing;
use notchling_local_api::{ops, ApiError, ErrorCode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;
#[cfg(unix)]
use std::time::SystemTime;

struct World {
    ops: ActingOps,
    rig: Rig,
}

fn world(on: bool) -> World {
    world_of(on, Quiet::default(), 0.05)
}

fn quiet_on(method: &'static str) -> Quiet {
    let quiet = Quiet::default();
    quiet.lock().unwrap().push(method);
    quiet
}

fn world_of(on: bool, quiet: Quiet, kill_after: f64) -> World {
    let launcher = Arc::new(FakeLauncher::default());
    let tmp = std::env::temp_dir().join(format!("notchlingd-options-{}", std::process::id()));
    let roots = Roots {
        main_dir: tmp.join("claude"),
        lanes_file: tmp.join("lanes.json"),
    };
    let ops = setup_in(on, &[], json!([]), roots, Some(launcher)).ops;
    let rig = rig_answering(
        ops.acting_switch(),
        false,
        responder_unless(quiet),
        kill_after,
    );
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

    #[cfg(unix)]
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

    fn asked(&self, method: &str) -> usize {
        let hosts = self.rig.spawner.spawned();
        hosts.iter().map(|h| h.requests(method).len()).sum()
    }

    fn loading(&self) {
        self.rig.hosts.open(A).unwrap();
        until("session/load", || self.asked("session/load") > 0);
    }

    fn loaded(&self) {
        self.rig.hosts.open(A).unwrap();
        until("the options", || {
            self.rig.hosts.models(A) == Offered::Live(vec!["a".into(), "b".into()])
        });
    }

    fn list_model(&self, model: &str) {
        let mut registry = Registry::default();
        let mut row = Saved::new("local-qwen", "custom", "http://100.64.0.9:8001/v1");
        row.models = vec![model.to_string()];
        registry.upsert(row);
        registry.save(&self.rig.dir.0.join(FILE)).unwrap();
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

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn a_model_the_host_does_not_list_is_refused_and_nothing_is_sent() {
    let w = world(true);
    let id = w.start();
    let e = w.set(&id, "model", "zz").unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    assert!(e.message.contains("zz"), "{}", e.message);
    assert!(w.sent().is_empty());
}

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
#[test]
fn a_save_leaves_no_lease_behind_for_the_next_open() {
    let w = world(true);
    let id = format!("notchling:{A}");
    w.set(&id, "mode", "plan").unwrap();
    let home = w.rig.dir.0.join("agent");
    assert!(notchling_agent::lease::Lease::acquire(&home, A).is_some());
}

#[cfg(unix)]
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
    let rig = rig_answering(
        ops.acting_switch(),
        false,
        responder_unless(Quiet::default()),
        0.05,
    );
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

#[cfg(unix)]
#[test]
fn a_transcript_written_a_moment_ago_with_no_holder_is_saved_and_its_time_moves() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let recent = SystemTime::now() - Duration::from_secs(10);
    std::fs::File::options()
        .write(true)
        .open(w.transcript())
        .unwrap()
        .set_modified(recent)
        .unwrap();
    let reply = w.set(&id, "model", "qwen3").unwrap();
    assert_eq!(reply["saved"], true, "{reply}");
    assert_eq!(w.configs().len(), 1);
    let after = std::fs::metadata(w.transcript())
        .unwrap()
        .modified()
        .unwrap();
    assert!(after > recent);
}

#[cfg(unix)]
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

const LONG: Duration = Duration::from_secs(10);

#[cfg(unix)]
fn me() -> lease::Holder {
    let pid = std::process::id();
    lease::Holder {
        pid,
        start: lease::start_of(pid).unwrap(),
    }
}

fn flocked(path: &std::path::Path) -> std::fs::File {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let held = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .unwrap();
    held.try_lock().unwrap();
    held
}

#[test]
fn an_option_is_not_saved_when_acting_goes_off_while_its_host_closes() {
    let w = world_of(true, quiet_on("session/load"), 0.05);
    let id = format!("notchling:{A}");
    w.loading();
    let (told, heard) = channel();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = told.send(w.set(&id, "mode", "plan"));
        });
        std::thread::sleep(Duration::from_millis(200));
        w.rig.acting.set(false);
        w.rig.hosts.acting_off();
        let e = heard
            .recv_timeout(LONG)
            .expect("the call ended")
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{}", e.message);
        assert_eq!(e.message, crate::acting::ACTING_OFF);
    });
    assert!(w.configs().is_empty());
}

#[test]
fn an_option_the_host_never_answered_is_not_saved_when_the_host_closes() {
    let w = world_of(true, quiet_on("session/set_config_option"), 0.05);
    let id = format!("notchling:{A}");
    w.list_model("b");
    w.loaded();
    let (told, heard) = channel();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = told.send(w.set(&id, "model", "b"));
        });
        until("the request", || w.sent().len() == 1);
        w.rig.hosts.stop(A).unwrap();
        let e = heard
            .recv_timeout(LONG)
            .expect("the call ended")
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Failed, "{}", e.message);
    });
    assert!(w.configs().is_empty());
}

#[test]
fn an_option_goes_to_the_host_that_opened_while_the_old_one_was_closing() {
    let quiet = quiet_on("session/load");
    let w = world_of(true, quiet.clone(), 0.05);
    let id = format!("notchling:{A}");
    w.loading();
    let (told, heard) = channel();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = told.send(w.set(&id, "model", "b"));
        });
        std::thread::sleep(Duration::from_millis(200));
        close_unlocked(&w.rig, A);
        let lock = w.rig.hosts.session_lock(A);
        let guard = lock.lock().unwrap();
        until("the old host to go", || !w.rig.hosts.is_open(A));
        quiet.lock().unwrap().clear();
        open_unlocked(&w.rig, A);
        until("the new host", || {
            w.rig.hosts.models(A) == Offered::Live(vec!["a".into(), "b".into()])
        });
        std::thread::sleep(Duration::from_millis(100));
        drop(guard);
        let reply = heard.recv_timeout(LONG).expect("the call ended").unwrap();
        assert_eq!(reply["applied"], true, "{reply}");
    });
    assert_eq!(w.sent().len(), 1);
    assert!(w.configs().is_empty());
}

#[cfg(unix)]
#[test]
fn an_option_waits_for_the_lease_its_own_closed_host_still_holds() {
    let w = world_of(true, quiet_on("session/load"), 0.05);
    let id = format!("notchling:{A}");
    w.loading();
    let path = lease::lock_path(&w.rig.dir.0.join("agent"), A);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let held = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .unwrap();
    held.try_lock().unwrap();
    std::fs::write(&path, lease::render(me())).unwrap();
    let (told, heard) = channel();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = told.send(w.set(&id, "mode", "plan"));
        });
        std::thread::sleep(Duration::from_millis(200));
        w.rig.hosts.stop(A).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        held.set_len(0).unwrap();
        drop(held);
        let reply = heard.recv_timeout(LONG).expect("the call ended").unwrap();
        assert_eq!(reply["saved"], true, "{reply}");
    });
    assert_eq!(w.configs().len(), 1);
}

#[cfg(unix)]
#[test]
fn a_session_held_elsewhere_is_refused_at_once_when_no_host_was_open() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let path = lease::lock_path(&w.rig.dir.0.join("agent"), A);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let held = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .unwrap();
    held.try_lock().unwrap();
    std::fs::write(&path, lease::render(me())).unwrap();
    let started = std::time::Instant::now();
    let e = w.set(&id, "mode", "plan").unwrap_err();
    assert!(e.message.contains("somewhere else"), "{}", e.message);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(w.configs().is_empty());
}

#[test]
fn a_loading_host_reports_loading_and_a_closing_host_reports_closed() {
    let w = world_of(true, quiet_on("session/load"), 30.0);
    w.loading();
    assert_eq!(w.rig.hosts.models(A), Offered::Loading);
    let host = w.rig.spawner.spawned().remove(0);
    let load = host.requests("session/load").remove(0);
    host.push(&json!({"jsonrpc": "2.0", "id": load["id"], "result":
        {"configOptions": options("a")}}));
    until("the options", || {
        w.rig.hosts.models(A) == Offered::Live(vec!["a".into(), "b".into()])
    });
    w.rig.hosts.stop(A).unwrap();
    assert_eq!(w.rig.hosts.models(A), Offered::Closed);
    host.die(None);
    until("the host to go", || !w.rig.hosts.is_open(A));
}

#[test]
fn the_wait_for_a_closing_host_covers_its_kill_wait_and_is_never_endless() {
    let timed = |wait: f64| Timing {
        load: wait,
        kill_after: wait,
        ..Timing::default()
    };
    let secs = Duration::from_secs;
    assert_eq!(close_wait(&timed(0.05)), secs(10));
    assert_eq!(close_wait(&timed(30.0)), secs(33));
    assert_eq!(close_wait(&timed(f64::NAN)), secs(10));
    assert_eq!(close_wait(&timed(1.0e19)), secs(3_603));
    assert_eq!(option_wait(&timed(30.0)), secs(63));
    assert_eq!(option_wait(&timed(f64::INFINITY)), secs(70));
    assert_eq!(option_wait(&timed(1.0e19)), secs(7_203));
}

#[test]
fn a_remove_is_refused_while_another_writer_holds_the_session_lock_file() {
    let dir = home();
    let (agent, trash) = (dir.0.join("agent"), dir.0.join("trash"));
    let path = lease::lock_path(&agent, A);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let held = std::fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .unwrap();
    held.try_lock().unwrap();
    let refused = remove::remove_by_lock(&agent, &trash, A, &|_| false);
    assert_eq!(refused, Err(remove::Refusal::Running));
    assert!(list::find(&agent, A).is_some());
    drop(held);
    assert_eq!(
        remove::remove_by_lock(&agent, &trash, A, &|_| false),
        Ok(())
    );
    assert!(list::find(&agent, A).is_none());
}

#[test]
fn an_option_whose_answer_comes_after_acting_went_off_reports_acting_off() {
    let w = world_of(true, quiet_on("session/set_config_option"), 0.05);
    let id = format!("notchling:{A}");
    w.loaded();
    let (told, heard) = channel();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = told.send(w.set(&id, "model", "b"));
        });
        until("the request", || w.sent().len() == 1);
        w.rig.acting.set(false);
        let host = w.rig.spawner.spawned().remove(0);
        host.push(&json!({"jsonrpc": "2.0", "id": w.sent()[0]["id"], "result": {}}));
        let e = heard
            .recv_timeout(LONG)
            .expect("the call ended")
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{}", e.message);
        assert_eq!(e.message, crate::acting::ACTING_OFF);
    });
}

#[test]
fn a_save_that_meets_a_remove_in_flight_says_there_is_no_such_session() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let held = flocked(&lease::lock_path(&w.rig.dir.0.join("agent"), A));
    let transcript = w.transcript();
    let (told, heard) = channel();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = told.send(w.set(&id, "mode", "plan"));
        });
        std::thread::sleep(Duration::from_millis(200));
        std::fs::rename(&transcript, w.rig.dir.0.join("gone.jsonl")).unwrap();
        let e = heard
            .recv_timeout(LONG)
            .expect("the call ended")
            .unwrap_err();
        assert_eq!(e.message, "No such session.");
    });
    drop(held);
}

#[cfg(unix)]
#[test]
fn a_save_whose_transcript_went_while_it_waited_says_no_such_session_and_holds_no_lock() {
    let w = world_of(true, quiet_on("session/load"), 0.05);
    let id = format!("notchling:{A}");
    w.loading();
    let path = lease::lock_path(&w.rig.dir.0.join("agent"), A);
    let held = flocked(&path);
    std::fs::write(&path, lease::render(me())).unwrap();
    let transcript = w.transcript();
    let (told, heard) = channel();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = told.send(w.set(&id, "mode", "plan"));
        });
        std::thread::sleep(Duration::from_millis(200));
        w.rig.hosts.stop(A).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        std::fs::rename(&transcript, w.rig.dir.0.join("gone.jsonl")).unwrap();
        std::fs::remove_file(&path).unwrap();
        drop(held);
        let e = heard
            .recv_timeout(LONG)
            .expect("the call ended")
            .unwrap_err();
        assert_eq!(e.message, "No such session.");
    });
    let home = w.rig.dir.0.join("agent");
    assert!(notchling_agent::lease::Lease::acquire(&home, A).is_some());
}

#[test]
fn a_save_that_waited_for_a_lock_says_acting_is_off_once_it_is() {
    let w = world(true);
    let id = format!("notchling:{A}");
    let held = flocked(&lease::lock_path(&w.rig.dir.0.join("agent"), A));
    let (told, heard) = channel();
    std::thread::scope(|s| {
        s.spawn(|| {
            let _ = told.send(w.set(&id, "mode", "plan"));
        });
        std::thread::sleep(Duration::from_millis(200));
        w.rig.acting.set(false);
        let e = heard
            .recv_timeout(LONG)
            .expect("the call ended")
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden, "{}", e.message);
        assert_eq!(e.message, crate::acting::ACTING_OFF);
    });
    drop(held);
    assert!(w.configs().is_empty());
}
