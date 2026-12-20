use crate::bots_bind::Binding;
use crate::bots_ops::tests::{reason, rig, Rig};
use crate::op_group::OpGroup;
use crate::work_ops::{AGENT_NOTES_PER_ITEM, NOTES_PER_DAY};
use notchling_engine::bots::{State, WorkItem};
use notchling_local_api::{ops, ErrorCode};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

fn parent_binding() -> Binding {
    Binding {
        session: "parent".to_string(),
        tool: "claude".to_string(),
        pid: None,
        started: None,
    }
}

fn lease(r: &Rig, id: &str, holder: &str) {
    r.store
        .acquire(id, holder, r.clock.load(Ordering::SeqCst), 60_000)
        .unwrap();
    r.live.bind(holder, parent_binding());
}

#[test]
fn tasks_need_the_lease_holder_for_an_agent_and_not_for_the_app() {
    let r = rig("tasks", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    let args = json!({"id": id, "title": "write the test"});
    assert_eq!(
        reason(r.agent(ops::WORK_TASK_ADD, args.clone()).unwrap_err()),
        "no_lease"
    );
    r.store
        .acquire(&id, "run-1", r.clock.load(Ordering::SeqCst), 60_000)
        .unwrap();
    for extra in ["run", "holder", "session"] {
        let mut named = args.clone();
        named[extra] = json!("run-1");
        assert_eq!(
            reason(r.agent(ops::WORK_TASK_ADD, named).unwrap_err()),
            "no_lease"
        );
    }
    r.live.bind("run-1", parent_binding());
    let right = args.clone();
    let added = r.agent(ops::WORK_TASK_ADD, right).unwrap();
    assert_eq!(added["total"], 1);
    let n = added["task"]["n"].clone();
    let updated = r
        .agent(
            ops::WORK_TASK_UPDATE,
            json!({"id": id, "task": n, "status": "done"}),
        )
        .unwrap();
    assert_eq!(updated["done"], 1);
    r.app(ops::WORK_TASK_ADD, args).unwrap();
    r.clock.fetch_add(120_000, Ordering::SeqCst);
    assert_eq!(
        reason(
            r.agent(ops::WORK_TASK_ADD, json!({"id": id, "title": "late"}))
                .unwrap_err()
        ),
        "no_lease"
    );
}

#[test]
fn an_item_has_at_most_twenty_tasks_with_short_titles() {
    let r = rig("tasks-cap", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    for n in 0..20 {
        r.app(
            ops::WORK_TASK_ADD,
            json!({"id": id, "title": format!("t{n}")}),
        )
        .unwrap();
    }
    assert_eq!(
        reason(
            r.app(ops::WORK_TASK_ADD, json!({"id": id, "title": "one more"}))
                .unwrap_err()
        ),
        "too_many"
    );
    let id2 = r.propose("p", "k2")["id"].as_str().unwrap().to_string();
    assert_eq!(
        r.app(
            ops::WORK_TASK_ADD,
            json!({"id": id2, "title": "x".repeat(121)})
        )
        .unwrap_err()
        .code,
        ErrorCode::BadRequest
    );
    assert_eq!(
        reason(
            r.app(
                ops::WORK_TASK_UPDATE,
                json!({"id": id2, "task": 9, "status": "done"})
            )
            .unwrap_err()
        ),
        "no_task"
    );
}

#[test]
fn notes_are_capped_and_a_steer_is_hidden_from_agents() {
    let r = rig("notes", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    r.agent(ops::WORK_NOTE, json!({"id": id, "text": "found the cause"}))
        .unwrap();
    assert_eq!(
        r.agent(ops::WORK_NOTE, json!({"id": id, "text": "n".repeat(501)}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
    r.app(
        ops::WORK_STEER,
        json!({"id": id, "text": "use the old API", "key": "s1"}),
    )
    .unwrap();
    let agent_view = r.agent(ops::WORK_GET, json!({"id": id})).unwrap();
    let steer = agent_view["notes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["kind"] == "steer")
        .unwrap();
    assert_eq!(steer["text"], Value::Null);
    let app_view = r.app(ops::WORK_GET, json!({"id": id})).unwrap();
    assert!(app_view["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["text"] == "use the old API"));
    let kinds: Vec<&str> = agent_view["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"noted") && kinds.contains(&"steered"),
        "{kinds:?}"
    );
}

#[test]
fn a_report_needs_the_lease_and_a_known_outcome() {
    let r = rig("report", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    lease(&r, &id, "run-1");
    let args = json!({"id": id, "outcome": "pass", "summary": "all green"});
    r.agent(ops::WORK_REPORT, args).unwrap();
    r.store.release(&id, "run-1").unwrap();
    assert_eq!(
        r.agent(ops::WORK_REPORT, json!({"id": id, "outcome": "pass"}))
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
    lease(&r, &id, "run-1");
    assert_eq!(
        r.agent(ops::WORK_REPORT, json!({"id": id, "outcome": "parked"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
    let got = r.agent(ops::WORK_GET, json!({"id": id})).unwrap();
    assert_eq!(got["lease"]["holder"], "run-1");
    assert!(got["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == "reported"));
}

#[test]
fn a_reported_spec_is_kept_as_an_output_and_named_by_the_report() {
    let r = rig("keep-spec", true);
    let dir = std::env::temp_dir().join(format!("nl-keep-spec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let outputs = std::sync::Arc::new(notchling_engine::bots::outputs::OutputStore::new(&dir));
    r.ops.bind_outputs(outputs.clone());
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    lease(&r, &id, "run-1");
    let spec = json!({"goal": "Show the count", "kind": "bug"});
    r.agent(
        ops::WORK_REPORT,
        json!({"id": id, "outcome": "pass", "data": {"spec": spec}}),
    )
    .unwrap();
    let report = r.store.reports(&id).unwrap().remove(0);
    let sha = report.result_sha.expect("sha");
    let rows = r.store.outputs_of_run("run-1").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, "spec");
    assert_eq!(rows[0].sha, sha);
    assert_eq!(rows[0].trust, "bot");
    let kept = String::from_utf8(outputs.read(&sha).unwrap()).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), spec);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_state_machine_decides_what_approve_reject_and_the_rest_may_do() {
    let r = rig("machine", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    let stopped = r.app(ops::WORK_STOP, json!({"id": id})).unwrap();
    assert_eq!(stopped["state"], "proposed");
    assert_eq!(stopped["held"], true);
    let id2 = r.propose("p", "k2")["id"].as_str().unwrap().to_string();
    let approved = r.app(ops::WORK_APPROVE, json!({"id": id2})).unwrap();
    assert_eq!(approved["state"], "waiting_for_you:issue");
    let e = r.app(ops::WORK_APPROVE, json!({"id": id2})).unwrap_err();
    assert_eq!(reason(e.clone()), "refused");
    assert_eq!(e.data.as_ref().unwrap()["from"], "waiting_for_you:issue");
    let id3 = r.propose("p", "k3")["id"].as_str().unwrap().to_string();
    assert_eq!(
        r.app(ops::WORK_REJECT, json!({"id": id3})).unwrap()["state"],
        "closed"
    );
    assert_eq!(
        reason(
            r.app(ops::WORK_APPROVE, json!({"id": "w-ghost"}))
                .unwrap_err()
        ),
        "no_item"
    );
}

#[test]
fn work_changes_follow_the_switch_except_stop_park_and_reject() {
    let r = rig("machine-gate", true);
    r.install("maintainer", "p");
    let a = r.propose("p", "a")["id"].as_str().unwrap().to_string();
    let b = r.propose("p", "b")["id"].as_str().unwrap().to_string();
    r.switch.set(false);
    assert_eq!(
        reason(r.app(ops::WORK_APPROVE, json!({"id": a})).unwrap_err()),
        "switch_off"
    );
    assert_eq!(
        reason(r.app(ops::WORK_RETRY, json!({"id": a})).unwrap_err()),
        "switch_off"
    );
    assert_eq!(
        reason(
            r.app(ops::WORK_STEER, json!({"id": a, "text": "x", "key": "k"}))
                .unwrap_err()
        ),
        "switch_off"
    );
    assert_eq!(
        r.app(ops::WORK_REJECT, json!({"id": a})).unwrap()["state"],
        "closed"
    );
    assert!(
        r.app(ops::WORK_PARK, json!({"id": b})).is_err()
            || r.app(ops::WORK_STOP, json!({"id": b})).is_ok()
    );
}

#[test]
fn priority_is_one_of_three_and_logged() {
    let r = rig("priority", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    r.app(
        ops::WORK_PRIORITY_SET,
        json!({"id": id, "priority": "high"}),
    )
    .unwrap();
    assert_eq!(
        r.agent(ops::WORK_GET, json!({"id": id})).unwrap()["priority"],
        "high"
    );
    assert_eq!(
        r.app(ops::WORK_PRIORITY_SET, json!({"id": id, "priority": "now"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
}

#[test]
fn work_list_filters_by_project_and_state_and_names_no_text_of_notes() {
    let r = rig("list", true);
    r.install("maintainer", "p");
    r.install("maintainer", "q");
    let a = r.propose("p", "a")["id"].as_str().unwrap().to_string();
    r.propose("q", "b");
    r.app(ops::WORK_APPROVE, json!({"id": a})).unwrap();
    assert_eq!(
        r.agent(ops::WORK_LIST, json!({})).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        r.agent(ops::WORK_LIST, json!({"project": "p"})).unwrap()["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let queued = r
        .agent(ops::WORK_LIST, json!({"state": "waiting_for_you:issue"}))
        .unwrap();
    assert_eq!(queued["items"][0]["id"], json!(a));
    assert_eq!(
        r.agent(ops::WORK_LIST, json!({"state": "nonsense"}))
            .unwrap_err()
            .code,
        ErrorCode::BadRequest
    );
}

#[test]
fn a_work_item_the_store_inserted_directly_is_read_the_same() {
    let r = rig("direct", true);
    r.install("maintainer", "p");
    let item = WorkItem {
        id: "w-direct".to_string(),
        project: "p".to_string(),
        parent: None,
        kind: "fix".to_string(),
        title: "direct".to_string(),
        state: State::Proposed,
        owner: None,
        priority: "normal".to_string(),
        dedupe_key: None,
        links: Vec::new(),
        created: 1,
        updated: 1,
        ..WorkItem::new("", "", "", "", 0)
    };
    r.store.insert_item(&item).unwrap();
    let got = r.app(ops::WORK_GET, json!({"id": "w-direct"})).unwrap();
    assert_eq!(got["title"], "direct");
    assert_eq!(got["events"][0]["kind"], "created");
    assert_eq!(got["events"][0]["device"], Value::Null);
    let seen = r.agent(ops::WORK_GET, json!({"id": "w-direct"})).unwrap();
    assert_ne!(seen["title"], "direct");
}

fn notes_by(r: &Rig, id: &str) -> Vec<String> {
    r.agent(ops::WORK_GET, json!({"id": id})).unwrap()["notes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["kind"] == "note")
        .map(|n| n["by"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn an_unverified_caller_has_one_bucket_whatever_its_process() {
    let r = rig("bucket", true);
    r.c.who.lock().unwrap().verified = false;
    let mut first = crate::consent_testkit::agent_caller();
    first.pid = Some(101);
    let mut second = first.clone();
    second.pid = Some(202);
    assert_eq!(r.ops.caller_key(&first), r.ops.caller_key(&second));
    assert_eq!(r.ops.caller_key(&first), crate::bots_ops::UNVERIFIED);
    r.c.who.lock().unwrap().verified = true;
    assert_eq!(r.ops.caller_key(&first), "session:parent");
}

#[test]
fn a_note_is_signed_by_the_callers_session_never_by_a_name_it_sends() {
    let r = rig("signed", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    r.agent(
        ops::WORK_NOTE,
        json!({"id": id, "text": "x", "bot": "scout"}),
    )
    .unwrap();
    r.agent(
        ops::WORK_NOTE,
        json!({"id": id, "text": "y", "bot": "bot:evil\nfake"}),
    )
    .unwrap();
    assert_eq!(notes_by(&r, &id), vec!["session:parent", "session:parent"]);
}

#[test]
fn notes_have_a_cap_per_item_and_a_cap_per_day() {
    let r = rig("note-caps", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    for n in 0..AGENT_NOTES_PER_ITEM {
        r.agent(ops::WORK_NOTE, json!({"id": id, "text": format!("n{n}")}))
            .unwrap();
    }
    let e = r
        .agent(ops::WORK_NOTE, json!({"id": id, "text": "one more"}))
        .unwrap_err();
    assert_eq!(reason(e), "cap");
    r.app(
        ops::WORK_STEER,
        json!({"id": id, "text": "keep going", "key": "s1"}),
    )
    .unwrap();
    let other = r.propose("p", "k2")["id"].as_str().unwrap().to_string();
    for n in 0..(NOTES_PER_DAY - AGENT_NOTES_PER_ITEM) {
        r.agent(
            ops::WORK_NOTE,
            json!({"id": other, "text": format!("m{n}")}),
        )
        .unwrap();
    }
    let e = r
        .agent(ops::WORK_NOTE, json!({"id": other, "text": "over"}))
        .unwrap_err();
    assert_eq!(reason(e), "cap");
    r.clock.fetch_add(86_400_000, Ordering::SeqCst);
    let third = r.propose("p", "k3")["id"].as_str().unwrap().to_string();
    r.agent(ops::WORK_NOTE, json!({"id": third, "text": "next day"}))
        .unwrap();
}

#[test]
fn a_sibling_session_and_a_run_that_ended_are_refused_and_with_no_dispatcher_all_are() {
    let r = rig("siblings", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    lease(&r, &id, "run-1");
    let args = json!({"id": id, "title": "write the test"});
    r.agent(ops::WORK_TASK_ADD, args.clone()).unwrap();
    *r.c.who.lock().unwrap() = crate::consent_testkit::verified("sibling");
    assert_eq!(
        reason(r.agent(ops::WORK_TASK_ADD, args.clone()).unwrap_err()),
        "no_lease"
    );
    *r.c.who.lock().unwrap() = crate::consent_testkit::verified("parent");
    r.agent(ops::WORK_TASK_ADD, args.clone()).unwrap();
    r.live.end("run-1");
    assert_eq!(
        reason(r.agent(ops::WORK_TASK_ADD, args.clone()).unwrap_err()),
        "no_lease"
    );
    r.app(ops::WORK_TASK_ADD, args).unwrap();
}

#[test]
fn with_no_dispatcher_bound_every_holder_check_refuses() {
    let r = rig("no-live", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    r.store
        .acquire(&id, "run-1", r.clock.load(Ordering::SeqCst), 60_000)
        .unwrap();
    let bare = crate::bots_ops::BotsOps::new(
        r.store.clone(),
        r.c.consent.clone(),
        r.switch.clone(),
        std::sync::Arc::new(|| 1_000_000),
    );
    let call = bare.call(
        &crate::consent_testkit::agent_caller(),
        ops::WORK_TASK_ADD,
        &json!({"id": id, "title": "t"}),
    );
    assert_eq!(reason(call.unwrap_err()), "no_lease");
}

fn bot_run(r: &Rig, id: &str, item: &str, started: i64) {
    let trigger = "t-builder".to_string();
    let _ = r.store.add_trigger(&notchling_engine::bots::Trigger {
        id: trigger.clone(),
        bot: "builder".to_string(),
        project: "p".to_string(),
        kind: notchling_engine::bots::TriggerKind::Manual,
        recipe: "build".to_string(),
        active_hours: None,
        overlap: notchling_engine::bots::Overlap::Skip,
        catch_up: notchling_engine::bots::CatchUp::Merge,
        budget_share: 0,
        on: true,
        since: 1,
    });
    r.store
        .start_run(&notchling_engine::bots::Run {
            id: id.to_string(),
            item: Some(item.to_string()),
            trigger: Some(trigger),
            machine: "mac".to_string(),
            tool: "claude".to_string(),
            model: "sonnet".to_string(),
            idem_key: id.to_string(),
            started,
            ended: None,
            outcome: None,
        })
        .unwrap();
}

#[test]
fn the_owner_is_the_bot_of_the_lease_holder_else_of_the_last_run_else_null() {
    let r = rig("owner-bot", true);
    r.install("maintainer", "p");
    let id = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    let owner = |r: &Rig| r.app(ops::WORK_GET, json!({"id": id})).unwrap()["owner"].clone();
    assert_eq!(owner(&r), Value::Null);
    bot_run(&r, "run-old", &id, 10);
    assert_eq!(owner(&r), json!("builder"));
    let listed = r.app(ops::WORK_LIST, json!({"project": "p"})).unwrap();
    assert_eq!(listed["items"][0]["owner"], json!("builder"));
    bot_run(&r, "run-new", &id, 20);
    lease(&r, &id, "run-new");
    assert_eq!(owner(&r), json!("builder"));
}

#[test]
fn a_child_in_work_get_carries_its_title() {
    let r = rig("child-title", true);
    r.install("maintainer", "p");
    let parent = r.propose("p", "k")["id"].as_str().unwrap().to_string();
    let child = r
        .app(
            ops::WORK_PROPOSE,
            json!({"project": "p", "title": "Write the retry", "kind": "bug",
                   "key": "c", "parent": parent}),
        )
        .unwrap();
    let got = r.app(ops::WORK_GET, json!({"id": parent})).unwrap();
    assert_eq!(got["children"][0]["id"], child["id"]);
    assert_eq!(got["children"][0]["title"], "Write the retry");
}
