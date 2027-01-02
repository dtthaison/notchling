use crate::bots_ops::tests::{reason, rig};
use crate::bots_plan_card::RealPlanCards;
use crate::bots_plan_card_port::{PlanCardInput, PlanCards};
use notchling_local_api::ops;
use notchling_work::bots::preflight::text_sha256;
use notchling_work::bots::templates;
use notchling_work::bots::{Ask, State, WorkItem};
use serde_json::json;

#[test]
fn a_trigger_cannot_be_added_for_a_bot_the_template_keeps_off() {
    let r = rig("trigger-disabled", true);
    for (instance, _) in
        templates::find("maintainer")
            .unwrap()
            .instances("p", "personal", &["scout".to_string()])
    {
        r.store.upsert_instance(&instance).unwrap();
    }
    let err = r
        .app(
            ops::BOTS_TRIGGER_ADD,
            json!({"bot": "scout", "project": "p", "recipe": "scout", "kind": "manual"}),
        )
        .unwrap_err();
    assert_eq!(reason(err), "bot_off");
}

#[test]
fn rejecting_a_plan_item_withdraws_its_open_plan_card() {
    let r = rig("reject-plan-card", true);
    let spec = json!({"v": 1, "goal": "g", "kind": "bug", "where": [], "adds": [],
        "doneWhen": ["x"], "agentPath": "", "outOfScope": [], "size": "S", "split": [],
        "protected": [], "outside": false});
    let mut item = WorkItem::new("w-1", "p", "bug", "Fix", 1);
    item.state = State::WaitingForYou(Ask::Plan);
    item.origin = "issue".to_string();
    item.organization = "personal".to_string();
    item.issue = Some(5);
    item.pinned_sha = Some(text_sha256("Fix", "body"));
    item.spec = Some(spec.to_string());
    r.store.insert_item(&item).unwrap();
    let plan = PlanCardInput {
        project: "p".to_string(),
        issue: 5,
        issue_sha: text_sha256("Fix", "body"),
        spec,
        outside: false,
    };
    let card = RealPlanCards::new(r.c.consent.clone())
        .open(&item, &plan)
        .unwrap();
    assert_eq!(
        r.c.consent.get_row(&card).unwrap().state.as_str(),
        "waiting"
    );
    r.app(ops::WORK_REJECT, json!({"id": "w-1"})).unwrap();
    assert_eq!(
        r.c.consent.get_row(&card).unwrap().state.as_str(),
        "withdrawn"
    );
}
