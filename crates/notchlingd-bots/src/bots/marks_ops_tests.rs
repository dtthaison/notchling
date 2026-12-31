use super::*;
use crate::bots_checks::tests::{temp, FakeFleet};
use crate::bots_ops::tests::{reason, rig, Rig};
use notchling_local_api::ErrorCode;
use notchling_work::bots::outputs::OutputStore;

fn with_fleet(tag: &str, extra: &[(&str, bool)]) -> (Rig, Arc<FakeFleet>) {
    let r = rig(tag, true);
    let fleet = FakeFleet::new(extra);
    let dir = temp(tag);
    let checks = NodeChecks::new(
        r.store.clone(),
        fleet.clone(),
        Arc::new(OutputStore::new(&dir)),
        Arc::new(crate::bots_checks::tests::FakeBundler),
        dir.join("bundles"),
        Arc::new(|| 1_000),
    );
    r.ops.bind_checks(Arc::new(checks));
    (r, fleet)
}

fn set(r: &Rig, node: &str, kind: &str, on: bool) -> Result<Value, ApiError> {
    r.app(
        ops::BOTS_MARK_SET,
        json!({"node": node, "kind": kind, "on": on}),
    )
}

#[test]
fn the_publish_machine_cannot_take_the_checks_mark() {
    let (r, _) = with_fleet("pubmark", &[("w1", true)]);
    assert_eq!(
        reason(set(&r, "mac", "checks", true).unwrap_err()),
        "publish_machine"
    );
    assert!(r.store.marks("personal").unwrap().is_empty());
    set(&r, "w1", "checks", true).unwrap();
    assert_eq!(r.store.marks("personal").unwrap().len(), 1);
}

#[test]
fn a_mark_is_for_a_known_machine_and_a_valid_count() {
    let (r, _) = with_fleet("badmark", &[("w1", true)]);
    assert_eq!(
        reason(set(&r, "ghost", "checks", true).unwrap_err()),
        "no_machine"
    );
    let args = json!({"node": "w1", "kind": "checks", "on": true, "atOnce": 99});
    assert_eq!(
        reason(r.app(ops::BOTS_MARK_SET, args).unwrap_err()),
        "bad_at_once"
    );
    assert_eq!(
        r.app(
            ops::BOTS_MARK_SET,
            json!({"node": "w1", "kind": "x", "on": true})
        )
        .unwrap_err()
        .code,
        ErrorCode::BadRequest
    );
    set(&r, "ghost", "checks", false).unwrap();
}

#[test]
fn an_agent_gets_a_card_and_nothing_changes_until_the_user_says_yes() {
    let (r, _) = with_fleet("agentmark", &[("w1", true)]);
    let out = r
        .agent(
            ops::BOTS_MARK_SET,
            json!({"node": "w1", "kind": "checks", "on": true, "atOnce": 2}),
        )
        .unwrap();
    assert_eq!(out["state"], "waiting", "{out}");
    assert_eq!(out["request"]["kind"], "bot_change");
    assert_eq!(out["request"]["change"]["action"], "mark");
    assert_eq!(out["request"]["change"]["apply"]["op"], ops::BOTS_MARK_SET);
    assert!(r.store.marks("personal").unwrap().is_empty());
    let refused = r.agent(
        ops::BOTS_MARK_SET,
        json!({"node": "mac", "kind": "checks", "on": true}),
    );
    assert_eq!(reason(refused.unwrap_err()), "publish_machine");
}

#[test]
fn an_approved_mark_stays_in_the_agents_organization() {
    let (r, fleet) = with_fleet("orgmark", &[("w1", true)]);
    for member in fleet.status.lock().unwrap()["members"]
        .as_array_mut()
        .unwrap()
    {
        if member["id"] == "w1" {
            member["organization"] = json!("acme");
        }
    }
    r.c.who.lock().unwrap().organization = Some("acme".into());
    let out = r
        .agent(
            ops::BOTS_MARK_SET,
            json!({"node": "w1", "kind": "checks", "on": true, "organization": "other"}),
        )
        .unwrap();
    let args = &out["request"]["change"]["apply"]["args"];
    assert_eq!(args["organization"], "acme");
    assert!(r.store.marks("acme").unwrap().is_empty());
    r.app(ops::BOTS_MARK_SET, args.clone()).unwrap();
    assert_eq!(r.store.marks("acme").unwrap()[0].node, "w1");
    assert!(r.store.marks("personal").unwrap().is_empty());
    assert!(r.store.marks("other").unwrap().is_empty());
}

#[test]
fn checks_marks_refuse_both_the_cluster_home_and_a_marked_publisher() {
    let (r, fleet) = with_fleet("publishers", &[("home", true), ("pub", true)]);
    fleet.status.lock().unwrap()["cluster"]["home"] = json!("home");
    set(&r, "pub", "publish", true).unwrap();
    for node in ["home", "pub"] {
        assert_eq!(
            reason(set(&r, node, "checks", true).unwrap_err()),
            "publish_machine"
        );
    }
    let machines = r.ops.checks.get().unwrap().machines(PERSONAL_ID);
    assert!(machines.iter().all(|machine| machine.publisher));
}

#[test]
fn a_dry_run_opens_no_card() {
    let (r, _) = with_fleet("dry", &[("w1", true)]);
    let out = r
        .agent(
            ops::BOTS_MARK_SET,
            json!({"node": "w1", "kind": "checks", "on": true, "dryRun": true}),
        )
        .unwrap();
    assert_eq!(out["dryRun"], true);
    assert!(r.store.marks("personal").unwrap().is_empty());
}

#[test]
fn marks_and_placement_read_back_what_was_set() {
    let (r, _) = with_fleet("reads", &[("w1", true), ("w2", false)]);
    set(&r, "w1", "checks", true).unwrap();
    set(&r, "w2", "checks", true).unwrap();
    let marks = r.agent(ops::BOTS_MARKS, json!({})).unwrap();
    let rows = marks["marks"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["node"], "w1");
    assert_eq!(rows[0]["tools"], json!(["runner"]));
    assert_eq!(rows[1]["tools"], json!([]));
    let placed = r.agent(ops::BOTS_PLACEMENT, json!({})).unwrap();
    let steps = placed["steps"].as_array().unwrap();
    let checks = steps.iter().find(|s| s["kind"] == "checks").unwrap();
    assert_eq!(checks["node"], "w1");
    let model = steps.iter().find(|s| s["kind"] == "model").unwrap();
    assert_eq!(model["reason"], "no_machine");
}

fn checks_run(r: &Rig) -> Value {
    let args = json!({"bot": "builder", "project": "p"});
    r.app(ops::BOTS_GET, args).unwrap()["checksRun"].clone()
}

fn checks_step(r: &Rig) -> Value {
    let placed = r.app(ops::BOTS_PLACEMENT, json!({})).unwrap();
    let steps = placed["steps"].as_array().unwrap();
    let step = steps.iter().find(|s| s["kind"] == "checks").unwrap();
    step.clone()
}

#[test]
fn the_builder_says_where_its_checks_run() {
    use crate::bots_checks_here::tests::mac_checks;
    let (r, _) = with_fleet("place-none", &[("w1", true)]);
    r.install("maintainer", "p");
    assert_eq!(checks_run(&r)["at"], "none");
    assert_eq!(checks_run(&r)["text"], "No machine can run these checks.");
    assert_eq!(checks_step(&r)["reason"], "no_machine");

    let (r, _) = with_fleet("place-here", &[("w1", true)]);
    r.install("maintainer", "p");
    r.ops.bind_checks_here(mac_checks("place-here2", true));
    assert_eq!(checks_run(&r)["at"], "this_mac");
    assert_eq!(checks_run(&r)["text"], "Its checks run on this Mac");
    assert_eq!(checks_step(&r), json!({"kind": "checks", "here": true}));

    set(&r, "w1", "checks", true).unwrap();
    assert_eq!(checks_run(&r)["at"], "machine", "a new mark shows at once");
    assert_eq!(
        checks_run(&r)["text"],
        "Its checks run on a machine marked for checks"
    );
    assert_eq!(checks_step(&r)["node"], "w1");

    let (r, _) = with_fleet("place-refused", &[]);
    r.install("maintainer", "p");
    r.ops.bind_checks_here(mac_checks("place-refused2", false));
    let run = checks_run(&r);
    assert_eq!(
        (&run["at"], &run["missing"]),
        (&json!("none"), &json!(["cargo"]))
    );
    assert_eq!(
        run["text"],
        "No machine can run these checks. Missing on this Mac: cargo"
    );
}

#[test]
fn an_item_shows_that_this_mac_is_prepared_only_while_it_checks() {
    use notchling_work::bots::build_state::BuildState;
    use notchling_work::bots::machine::State;
    let (r, _) = with_fleet("place-prepares", &[]);
    r.ops
        .bind_checks_here(crate::bots_checks_here::tests::preparing(
            "place-prepares2",
            "w1",
        ));
    let shown = |id: &str, detail: &str| {
        let mut item = notchling_work::bots::WorkItem::new(id, "p", "bug", "t", 1);
        item.state = State::Building;
        item.detail = Some(detail.into());
        let _ = r.store.insert_item(&item);
        let build = BuildState {
            writer_runs: 1,
            ..BuildState::default()
        };
        r.store.save_build_state(id, &build).unwrap();
        r.ops.progress_json(&item).unwrap().unwrap()["detail"].clone()
    };
    assert_eq!(shown("w1", "checking"), "preparing");
    assert_eq!(shown("w1", "checking_repro"), "preparing");
    assert_eq!(shown("w1", "fixing"), "fixing");
    assert_eq!(shown("w2", "checking"), "checking");
}

#[test]
fn a_node_that_is_not_the_home_and_is_active_can_run_checks() {
    let status = crate::bots_checks::tests::status_of(&[("w1", true)]);
    let members = status["members"].as_array().unwrap();
    assert!(!can_run_checks(&status, &members[0]));
    assert!(can_run_checks(&status, &members[1]));
    assert!(!can_run_checks(
        &status,
        &json!({"id": "w2", "state": "removed"})
    ));
}

#[test]
fn checks_read_lists_the_rows_of_an_item() {
    let (r, _) = with_fleet("rows", &[("w1", true)]);
    let out = r.agent(ops::BOTS_CHECKS, json!({"item": "w1"})).unwrap();
    assert_eq!(out["rows"], json!([]));
    assert_eq!(
        r.agent(ops::BOTS_CHECKS, json!({})).unwrap_err().code,
        ErrorCode::BadRequest
    );
}

#[test]
fn with_bots_off_the_reads_answer_and_the_rest_refuse() {
    let (r, _) = with_fleet("off", &[("w1", true)]);
    r.switch.set(false);
    assert!(r.agent(ops::BOTS_MARKS, json!({})).is_ok());
    assert_eq!(
        reason(set(&r, "w1", "checks", true).unwrap_err()),
        "switch_off"
    );
    assert_eq!(
        reason(
            r.app(ops::BOTS_CHECKS_PROBE, json!({"node": "w1"}))
                .unwrap_err()
        ),
        "switch_off"
    );
}

#[test]
fn the_probe_without_a_cluster_is_unavailable() {
    let r = rig("nocluster", true);
    let err = r
        .app(ops::BOTS_CHECKS_PROBE, json!({"node": "w1"}))
        .unwrap_err();
    assert_eq!(reason(err), "no_cluster");
}
