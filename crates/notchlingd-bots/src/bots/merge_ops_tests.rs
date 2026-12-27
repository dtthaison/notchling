use super::*;
use crate::bots_merge::tests::{green, pull, red, rig, running, Rig, APP};
use crate::consent_testkit::agent_caller;
use notchling_engine::inbox::State;

fn group(r: &Rig) -> Arc<MergeOps> {
    MergeOps::new(r.cards.clone(), r.ops.ops.clone())
}

fn reason(e: ApiError) -> String {
    e.data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

#[test]
fn it_is_an_agent_op_that_acts() {
    let r = rig("merge-op-spec");
    let g = group(&r);
    assert_eq!(g.spec(ops::BOTS_PR_READY), Some(OpSpec::AGENT_ACTS));
    assert_eq!(g.spec(ops::BOTS_STOP), None);
}

#[test]
fn it_puts_a_card_in_the_inbox_and_never_runs_gh() {
    let r = rig("merge-op-card");
    r.forge.put(pull(9, APP, false), green());
    let first = group(&r)
        .call(&agent_caller(), ops::BOTS_PR_READY, &json!({"number": 9}))
        .unwrap();
    assert_eq!(first["checks"], "passing");
    assert!(r.items().is_empty());
    r.later(60_000);
    let got = group(&r)
        .call(&agent_caller(), ops::BOTS_PR_READY, &json!({"number": 9}))
        .unwrap();
    assert_eq!(got["id"], first["id"]);
    assert_eq!(got["number"], 9);
    assert_eq!(got["approved"], false);
    let id = got["id"].as_str().unwrap().to_string();
    let card = r.card_of(9);
    assert_eq!(card.id, id);
    assert_eq!(card.state, State::Open);
    let again = group(&r)
        .call(
            &agent_caller(),
            ops::BOTS_PR_READY,
            &json!({"number": 9, "project": "acme/app"}),
        )
        .unwrap();
    assert_eq!(again["id"], id);
    assert_eq!(r.items().len(), 1);
    r.run_jobs();
    assert!(r.gh_calls().is_empty());
}

#[test]
fn it_refuses_what_is_not_the_apps_ready_pull() {
    let r = rig("merge-op-refuse");
    r.forge.put(pull(1, "maker", false), green());
    r.forge.put(pull(2, APP, true), green());
    r.forge.put(pull(3, APP, false), red());
    let g = group(&r);
    let call = |n: u64| g.call(&agent_caller(), ops::BOTS_PR_READY, &json!({"number": n}));
    assert_eq!(reason(call(1).unwrap_err()), "not_app");
    assert_eq!(reason(call(2).unwrap_err()), "draft");
    assert_eq!(reason(call(3).unwrap_err()), "failing");
    assert_eq!(reason(call(4).unwrap_err()), "no_pull");
    assert!(r.items().is_empty());
    assert!(r.gh_calls().is_empty());
    assert!(g
        .call(&agent_caller(), ops::BOTS_PR_READY, &json!({}))
        .is_err());
}

#[test]
fn asking_while_the_checks_run_answers_running_and_the_card_comes_when_they_pass() {
    let r = rig("merge-op-running");
    r.forge.put(pull(9, APP, false), running());
    let g = group(&r);
    let ask = || {
        g.call(&agent_caller(), ops::BOTS_PR_READY, &json!({"number": 9}))
            .unwrap()
    };
    let got = ask();
    assert_eq!(got["checks"], "running");
    assert!(r.items().is_empty());
    assert_eq!(ask()["id"], got["id"]);
    r.forge.recheck(9, green());
    r.looks();
    assert_eq!(r.card_of(9).id, got["id"].as_str().unwrap());
}

#[test]
fn a_pull_nothing_reports_on_answers_unreported_after_ten_minutes() {
    let r = rig("merge-op-silent");
    r.forge.put(pull(9, APP, false), Default::default());
    let ask = || {
        group(&r)
            .call(&agent_caller(), ops::BOTS_PR_READY, &json!({"number": 9}))
            .unwrap()
    };
    assert_eq!(ask()["checks"], "running");
    r.later(600_000);
    ask();
    r.later(60_000);
    let got = ask();
    assert_eq!(got["checks"], "unreported");
    assert_eq!(r.card_of(9).id, got["id"].as_str().unwrap());
}

#[test]
fn it_follows_the_bots_switch() {
    let r = rig("merge-op-off");
    r.forge.put(pull(9, APP, false), green());
    r.ops.switch.set(false);
    let err = group(&r)
        .call(&agent_caller(), ops::BOTS_PR_READY, &json!({"number": 9}))
        .unwrap_err();
    assert!(
        err.message.to_lowercase().contains("bots"),
        "{}",
        err.message
    );
    assert!(r.items().is_empty());
}
