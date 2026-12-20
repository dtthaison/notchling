use super::{profile::GuardLevel, wire};
use notchling_local_api::ops;
use serde_json::json;

#[test]
fn a_preset_choice_clears_the_edits() {
    let r = wire::preset("saver");
    assert_eq!(r.op, "cost.profile.set");
    assert_eq!(r.args, json!({"preset": "saver", "reset": true}));
}

#[test]
fn a_pick_is_role_dot_tool_with_model_and_effort() {
    let r = wire::pick("judge", "claude", "opus xhigh");
    assert_eq!(r.args, json!({"picks": {"judge.claude": "opus xhigh"}}));
    let r = wire::clear_pick("image", "agy");
    assert_eq!(r.args, json!({"picks": {"image.agy": null}}));
}

#[test]
fn a_habit_edit_sends_only_that_number() {
    let r = wire::habit("parallelCap", 7);
    assert_eq!(r.op, "cost.profile.set");
    assert_eq!(r.args, json!({"habits": {"parallelCap": 7}}));
}

#[test]
fn each_guard_choice_sends_only_its_level() {
    for level in GuardLevel::ALL {
        let key = level.key();
        let r = wire::guard(key);
        assert_eq!(r.op, ops::COST_PROFILE_SET);
        assert_eq!(r.args, json!({"guard": key}));
    }
}

#[test]
fn a_delegation_choice_sends_the_order_or_null_for_default() {
    let r = wire::delegation("codex,agy");
    assert_eq!(r.op, ops::COST_PROFILE_SET);
    assert_eq!(r.args, json!({"delegationOrder": ["codex", "agy"]}));
    let r = wire::delegation("agy");
    assert_eq!(r.args, json!({"delegationOrder": ["agy"]}));
    let r = wire::delegation("default");
    assert_eq!(r.args, json!({"delegationOrder": null}));
}

#[test]
fn setup_calls_carry_the_consent_names() {
    let consent = vec!["orchestrator_new".to_owned()];
    assert_eq!(wire::plan(&consent).op, "cost.setup.plan");
    assert_eq!(
        wire::apply(&consent).args,
        json!({"consent": ["orchestrator_new"]})
    );
    assert_eq!(wire::undo("codex").args, json!({"tool": "codex"}));
}

#[test]
fn resolving_goes_through_check() {
    let r = wire::resolve("claude.rule", "keep");
    assert_eq!(r.op, "cost.setup.check");
    assert_eq!(
        r.args,
        json!({"resolve": {"id": "claude.rule", "choice": "keep"}})
    );
}
