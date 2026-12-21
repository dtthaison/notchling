use super::machine_asks_rig::rig_update;
use super::machine_update_runs::Update;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_engine::machines::registry::Machine;
use notchling_engine::machines::step::FixOutcome;
use notchling_local_api::{ops, OpSpec};
use serde_json::{json, Value};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(5);

#[test]
fn a_timed_out_machine_does_not_hold_up_the_rest_or_the_next_update() {
    notchling_agent::words::install();
    let (started, did_start) = mpsc::channel();
    let (release, blocked) = mpsc::channel::<()>();
    let blocked = Mutex::new(blocked);
    let machines = ["one", "two"].map(|name| Machine::new(name, &format!("{name}.test"), "worker"));
    let rig = rig_update(
        "update-step-timeout",
        machines.to_vec(),
        Arc::new(move |name| {
            if name == "one" {
                started.send(()).unwrap();
                assert!(matches!(
                    blocked.lock().unwrap().recv_timeout(DEADLINE * 2),
                    Err(mpsc::RecvTimeoutError::Disconnected)
                ));
            }
            FixOutcome::ok("Updated")
        }),
    );
    let start = |id: &str, machines: &[Machine]| {
        let names: Vec<_> = machines.iter().map(|m| &m.name).collect();
        let plan = rig
            .asks
            .update_plan(&json!({"machines": names}), "personal")
            .unwrap();
        rig.asks
            .updates
            .start_with_limit(
                Update {
                    id: id.into(),
                    machines: machines.to_vec(),
                    expected: plan.change["digest"].as_str().unwrap().to_owned(),
                    session: None,
                    passwords: Default::default(),
                    preparation_error: None,
                },
                Duration::from_secs(1),
            )
            .unwrap();
        id.to_owned()
    };
    let id = start("first", &machines);
    did_start.recv_timeout(DEADLINE).unwrap();
    rig.asks.updates.wait(&id, None, DEADLINE);
    let result = rig.asks.updates.get(Some(&id), None).unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap()["rows"],
        json!([
            {"machine": "one", "state": "failed", "reason": "The machine update timed out."},
            {"machine": "two", "state": "done"},
        ])
    );

    let next = start("second", &machines[1..]);
    rig.asks.updates.wait(&next, None, DEADLINE);
    let result = rig.asks.updates.get(Some(&next), None).unwrap();
    assert_eq!(
        serde_json::to_value(result).unwrap()["rows"],
        json!([
            {"machine": "two", "state": "done"},
        ])
    );
    assert!(rig.ssh.calls().is_empty());
    drop(release);
}

#[test]
fn approved_cli_run_reports_waiting_updating_failure_and_success_to_the_app() {
    let (started, did_start) = mpsc::channel();
    let (unblock, gate) = mpsc::channel();
    let gate = Mutex::new(gate);
    let machines =
        ["one", "two", "three"].map(|name| Machine::new(name, &format!("{name}.test"), "worker"));
    let rig = rig_update(
        "update-run",
        machines.into(),
        Arc::new(move |name| match name {
            "one" => {
                started.send(()).unwrap();
                gate.lock().unwrap().recv_timeout(DEADLINE).unwrap();
                FixOutcome::fail("Transfer refused")
            }
            _ => FixOutcome::ok("Updated"),
        }),
    );
    assert_eq!(
        rig.asks.spec(ops::MACHINES_UPDATE),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(
        rig.asks.spec(ops::MACHINES_UPDATE_STATUS),
        Some(OpSpec::AGENT_READ)
    );
    let args = json!({"machines": ["one", "two", "three"]});
    let requested = rig
        .asks
        .call(&agent_caller(), ops::MACHINES_UPDATE, &args)
        .unwrap();
    let id = requested["id"].as_str().unwrap();
    assert_eq!(requested["state"], "waiting");
    assert_eq!(requested["run"]["rows"][0]["state"], "waiting");
    assert!(did_start.try_recv().is_err());

    let accepted = rig.apply(id).unwrap();
    assert_eq!(accepted["id"], id);
    did_start.recv_timeout(DEADLINE).unwrap();
    let lookup = json!({"id": id});
    let app = rig
        .asks
        .call(&app_caller(), ops::MACHINES_UPDATE_STATUS, &json!({}))
        .unwrap();
    let agent = rig
        .asks
        .call(&agent_caller(), ops::MACHINES_UPDATE_STATUS, &lookup)
        .unwrap();
    assert_eq!(agent, app);
    assert_eq!(agent["state"], "running");
    assert_eq!(agent["run"]["rows"][0]["state"], "updating");
    assert_eq!(agent["run"]["rows"][1]["state"], "waiting");

    let direct = rig.asks.update_plan(&args, "personal").unwrap();
    let busy = rig
        .asks
        .call(
            &app_caller(),
            ops::MACHINES_UPDATE,
            &json!({"machines": args["machines"], "digest": direct.change["digest"]}),
        )
        .unwrap_err();
    assert_eq!(busy.data.unwrap()["reason"], "busy");
    unblock.send(()).unwrap();
    let result = rig
        .asks
        .call(
            &agent_caller(),
            ops::MACHINES_UPDATE_STATUS,
            &json!({"id": id, "waitMs": 5000}),
        )
        .unwrap();
    assert_eq!(result["state"], "failed");
    assert_eq!(
        result["run"]["rows"],
        json!([
            {"machine": "one", "state": "failed", "reason": "Transfer refused"},
            {"machine": "two", "state": "done"},
            {"machine": "three", "state": "done"},
        ])
    );
    assert!(rig.ssh.calls().is_empty());
    rig.who.lock().unwrap().session = Some("another-session".into());
    assert!(rig
        .asks
        .call(&agent_caller(), ops::MACHINES_UPDATE_STATUS, &lookup)
        .is_err());

    let notice_id = format!("machine-update:{id}");
    let item = rig
        .inbox
        .items()
        .into_iter()
        .find(|item| item.id == notice_id)
        .unwrap();
    assert_eq!(
        item.detail,
        "Couldn't update one: Transfer refused\nUpdated two.\nUpdated three."
    );
}

#[test]
fn update_status_without_id_returns_the_requester_latest_run() {
    let machine = Machine::new("one", "one.test", "worker");
    let rig = rig_update(
        "update-latest",
        vec![machine],
        Arc::new(|_| FixOutcome::ok("")),
    );
    let call = |op, args: Value| rig.asks.call(&agent_caller(), op, &args);
    assert_eq!(
        call(ops::MACHINES_UPDATE_STATUS, json!({})).unwrap(),
        json!({"run": null})
    );
    let requested = call(ops::MACHINES_UPDATE, json!({"machines": ["one"]})).unwrap();
    let latest = call(ops::MACHINES_UPDATE_STATUS, json!({})).unwrap();
    assert_eq!(latest["id"], requested["id"]);
    assert_eq!(latest["state"], "waiting");
}

#[test]
fn app_update_refuses_a_machine_whose_address_changed_after_preview() {
    let machine = Machine::new("one", "one.test", "worker");
    let rig = rig_update(
        "update-stale-app-plan",
        vec![machine],
        Arc::new(|_| FixOutcome::ok("")),
    );
    let args = json!({"machines": ["one"]});
    let preview = rig.asks.update_plan(&args, "personal").unwrap();
    rig.machines
        .commit(|machines| {
            machines[0].host = "other.test".into();
            Ok(true)
        })
        .unwrap();

    let app = app_caller();
    let started = rig
        .asks
        .call(
            &app,
            ops::MACHINES_UPDATE,
            &json!({"machines": args["machines"], "digest": preview.change["digest"]}),
        )
        .unwrap();
    let id = started["id"].as_str().unwrap();
    rig.asks.updates.wait(id, None, DEADLINE);
    let finished = rig
        .asks
        .call(&app, ops::MACHINES_UPDATE_STATUS, &json!({"id": id}))
        .unwrap();
    assert_eq!(finished["state"], "failed");
    assert_eq!(
        finished["run"]["rows"][0]["reason"],
        notchling_locale::cluster::update_changed()
    );
    assert!(rig.ssh.calls().is_empty());
}
