use super::*;
use crate::bots_ops::tests::rig;
use crate::consent_testkit::{agent_caller, app_caller};
use notchling_engine::bots::cost::Found;
use notchling_engine::bots::{BotStore, ItemEvent, Run, RunSession, WorkItem};
use notchling_engine::cost::ledger::Call;
use notchling_local_api::ErrorCode;

struct Fake(Vec<Call>);

impl CallSource for Fake {
    fn calls_of(&self, sessions: &[String]) -> Option<Found> {
        Some(Found {
            calls: self
                .0
                .iter()
                .filter(|c| sessions.contains(&c.session))
                .cloned()
                .collect(),
            complete: true,
        })
    }
}

fn call(session: &str, tokens: u64, cost: f64) -> Call {
    Call {
        ts: 2.0,
        tool: "Claude Code".to_string(),
        session: session.to_string(),
        agent: "main".to_string(),
        sub: false,
        agent_type: None,
        model: "sonnet".to_string(),
        effort: None,
        input: tokens,
        output: 0,
        cache_read: 0,
        write_5m: 0,
        write_1h: 0,
        split: false,
        cost: Some(cost),
    }
}

fn add(store: &BotStore, id: &str, project: &str, org: &str) {
    let mut item = WorkItem::new(id, project, "bug", "Fix", 100);
    item.organization = org.to_string();
    store.insert_item(&item).expect("insert");
    store
        .start_run(&Run {
            id: format!("r-{id}"),
            item: Some(id.to_string()),
            trigger: None,
            machine: "mac".to_string(),
            tool: "claude".to_string(),
            model: "sonnet".to_string(),
            idem_key: format!("k-{id}"),
            started: 1_000,
            ended: None,
            outcome: None,
        })
        .expect("run");
    store
        .record_run_session(&RunSession {
            run: format!("r-{id}"),
            session: format!("s-{id}"),
            tool: "claude".to_string(),
            pid: None,
            bound: 1,
        })
        .expect("bind");
}

fn merge(store: &BotStore, id: &str) {
    for (event, at) in [
        (ItemEvent::QueuedLabel, 110),
        (ItemEvent::Started, 120),
        (ItemEvent::PlanReady, 130),
        (ItemEvent::PlanApproved, 140),
        (ItemEvent::BuildPassed, 150),
        (ItemEvent::Merged, 160),
    ] {
        store.apply(id, event, at, None).expect("apply");
    }
}

fn group(tag: &str, on: bool) -> (Arc<BotsCost>, Arc<BotStore>) {
    let r = rig(tag, on);
    let store = r.store.clone();
    add(&store, "m1", "p", "");
    add(&store, "m2", "p", "");
    add(&store, "open", "p", "");
    add(&store, "gone", "p", "");
    add(&store, "elsewhere", "q", "other");
    merge(&store, "m1");
    merge(&store, "m2");
    store
        .apply("gone", ItemEvent::Closed, 300, None)
        .expect("close");
    let fake = Fake(vec![
        call("s-m1", 100, 1.0),
        call("s-m2", 300, 3.0),
        call("s-open", 1000, 10.0),
        call("s-gone", 2000, 20.0),
        call("s-elsewhere", 5000, 50.0),
    ]);
    (BotsCost::new(r.ops.clone(), Arc::new(fake)), store)
}

#[test]
fn both_ops_are_agent_reads_that_work_with_the_bots_switch_off() {
    let (cost, _) = group("cost-spec", false);
    for op in [ops::WORK_COST, ops::BOTS_COST] {
        assert_eq!(cost.spec(op), Some(OpSpec::AGENT_READ), "{op}");
    }
    assert!(cost.spec(ops::WORK_PROOF).is_none());
    let out = cost
        .call(&agent_caller(), ops::WORK_COST, &json!({"id": "m1"}))
        .expect("cost");
    assert_eq!(out["sum"]["tokens"], 100);
}

#[test]
fn work_cost_lists_each_run_and_the_sum() {
    let (cost, _) = group("cost-work", true);
    let out = cost
        .call(&agent_caller(), ops::WORK_COST, &json!({"id": "m2"}))
        .expect("cost");
    assert_eq!(out["id"], "m2");
    assert_eq!(out["merged"], true);
    assert_eq!(out["unit"], "api_usd");
    assert_eq!(out["complete"], true);
    let runs = out["runs"].as_array().expect("runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["run"], "r-m2");
    assert_eq!(runs[0]["tool"], "claude");
    assert_eq!(runs[0]["model"], "sonnet");
    assert_eq!(runs[0]["tokens"], 300);
    assert_eq!(runs[0]["units"], 3.0);
    assert_eq!(runs[0]["source"], "ledger");
    assert_eq!(out["sum"]["units"], 3.0);
    assert_eq!(out["sum"]["runs"], 1);
}

#[test]
fn work_cost_hides_another_organizations_item_and_unknown_ids() {
    let (cost, _) = group("cost-org", true);
    for id in ["elsewhere", "nope"] {
        let err = cost
            .call(&agent_caller(), ops::WORK_COST, &json!({"id": id}))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{id}");
    }
    let err = cost
        .call(&agent_caller(), ops::WORK_COST, &json!({}))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    let seen = cost
        .call(&app_caller(), ops::WORK_COST, &json!({"id": "elsewhere"}))
        .expect("app sees all");
    assert_eq!(seen["sum"]["units"], 50.0);
}

#[test]
fn bots_cost_gives_the_mean_over_merged_items_only() {
    let (cost, _) = group("cost-mean", true);
    let out = cost
        .call(&agent_caller(), ops::BOTS_COST, &json!({"project": "p"}))
        .expect("cost");
    assert_eq!(out["items"].as_array().expect("items").len(), 4);
    assert_eq!(out["mergedMean"]["merged"], 2);
    assert_eq!(out["mergedMean"]["units"], 2.0);
    assert_eq!(out["mergedMean"]["tokens"], 200);
    assert_eq!(out["total"]["units"], 34.0);
    let only = cost
        .call(
            &agent_caller(),
            ops::BOTS_COST,
            &json!({"project": "p", "merged": true}),
        )
        .expect("merged");
    let ids: Vec<&str> = only["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&"m1") && ids.contains(&"m2"));
    assert_eq!(only["total"]["units"], 4.0);
}

#[test]
fn bots_cost_keeps_other_organizations_out_for_an_agent() {
    let (cost, _) = group("cost-scope", true);
    let agent = cost
        .call(&agent_caller(), ops::BOTS_COST, &json!({}))
        .expect("agent");
    assert_eq!(agent["items"].as_array().expect("items").len(), 4);
    let other = cost
        .call(&agent_caller(), ops::BOTS_COST, &json!({"project": "q"}))
        .expect("empty");
    assert!(other["items"].as_array().expect("items").is_empty());
    assert_eq!(other["total"]["units"], 0.0);
    let app = cost
        .call(&app_caller(), ops::BOTS_COST, &json!({}))
        .expect("app");
    assert_eq!(app["items"].as_array().expect("items").len(), 5);
}

#[test]
fn since_takes_a_date_or_milliseconds_and_refuses_the_rest() {
    let (cost, _) = group("cost-since", true);
    for since in [json!("1970-01-01"), json!(0), json!("0")] {
        let out = cost
            .call(&agent_caller(), ops::BOTS_COST, &json!({"since": since}))
            .expect("all");
        assert_eq!(out["items"].as_array().expect("items").len(), 4);
    }
    let late = cost
        .call(
            &agent_caller(),
            ops::BOTS_COST,
            &json!({"since": "2000-01-01"}),
        )
        .expect("none");
    assert!(late["items"].as_array().expect("items").is_empty());
    for bad in [
        json!("yesterday"),
        json!("2026-13-01"),
        json!(true),
        json!(1.5),
    ] {
        let err = cost
            .call(&agent_caller(), ops::BOTS_COST, &json!({"since": bad}))
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{bad}");
    }
    let err = cost
        .call(&agent_caller(), ops::BOTS_COST, &json!({"merged": "yes"}))
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
}
