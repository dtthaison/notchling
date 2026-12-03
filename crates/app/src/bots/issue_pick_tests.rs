use super::issue_pick::{options, request, tip, title};
use notchling_engine::bots::issue_policy::Policy;
use notchling_local_api::ops;

#[test]
fn the_picker_offers_ask_small_and_off_in_that_order() {
    let keys: Vec<String> = options().into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys, ["ask", "small", "off"]);
}

#[test]
fn every_choice_has_a_title_and_a_tip() {
    for policy in Policy::ALL {
        assert!(!title(policy).is_empty());
        assert!(!tip(policy).is_empty());
    }
}

#[test]
fn a_choice_sets_the_project_policy_and_a_stranger_sets_nothing() {
    let r = request("acme", "small").unwrap();
    assert_eq!(r.op, ops::PROJECTS_SET);
    assert_eq!(r.args["project"], "acme");
    assert_eq!(r.args["issuePolicy"], "small");
    assert!(request("acme", "always").is_none());
}
