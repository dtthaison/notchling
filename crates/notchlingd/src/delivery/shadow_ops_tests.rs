use crate::delivery_train::rig_tests::{pull, rig};
use crate::delivery_train::shadow_ops::DeliveryShadowOps;
use crate::op_group::OpGroup;
use notchling_engine::delivery::shadow::End;
use notchling_local_api::{ops, Tier};
use serde_json::json;

#[test]
fn an_agent_may_read_it() {
    let rig = rig("shadow-op-tier", Vec::new(), 3);
    let group = DeliveryShadowOps::new(rig.train.clone());
    assert_eq!(
        group.spec(ops::DELIVERY_SHADOW).expect("spec").tier,
        Tier::Agent
    );
    assert!(group.spec(ops::DELIVERY_STATUS).is_none());
}

#[test]
fn nothing_recorded_gives_a_hint() {
    let rig = rig("shadow-op-none", Vec::new(), 3);
    let reply = DeliveryShadowOps::new(rig.train.clone())
        .shadow(&json!({}))
        .expect("shadow");
    assert_eq!(reply["counts"]["seen"], 0);
    assert_eq!(reply["compared"], false);
    assert!(reply["hint"].is_string());
}

#[test]
fn the_counts_and_every_disagreement_come_back() {
    let rig = rig("shadow-op-rows", vec![pull(1), pull(2)], 3);
    rig.train.shadow(&rig.repo()).expect("record");
    rig.host.with(|s| {
        s.ready.clear();
        s.ends.insert(1, End::Merged);
    });
    rig.clock
        .fetch_add(1_000, std::sync::atomic::Ordering::SeqCst);
    rig.train.shadow(&rig.repo()).expect("settle");
    let group = DeliveryShadowOps::new(rig.train.clone());
    let reply = group
        .shadow(&json!({"project": "octo/hello"}))
        .expect("shadow");
    assert_eq!(reply["counts"]["seen"], 2);
    assert_eq!(reply["counts"]["merged"], 1);
    assert_eq!(reply["counts"]["open"], 1);
    assert_eq!(reply["counts"]["disagree"], 1);
    assert_eq!(reply["disagreements"][0]["pull"], 1);
    assert_eq!(reply["disagreements"][0]["end"], "merged");
    assert!(reply["disagreements"][0]["because"][0].is_string());
    assert!(reply.get("hint").is_none());
}

#[test]
fn another_project_has_none_of_it() {
    let rig = rig("shadow-op-other", vec![pull(1)], 3);
    rig.train.shadow(&rig.repo()).expect("record");
    let reply = DeliveryShadowOps::new(rig.train.clone())
        .shadow(&json!({"project": "octo/other"}))
        .expect("shadow");
    assert_eq!(reply["counts"]["seen"], 0);
}

#[test]
fn a_project_that_is_not_one_is_refused() {
    let rig = rig("shadow-op-bad", Vec::new(), 3);
    let error = DeliveryShadowOps::new(rig.train.clone())
        .shadow(&json!({"project": "nope"}))
        .expect_err("refused");
    assert!(error.message.contains("nope"));
}

#[test]
fn the_text_says_the_counts_and_each_disagreement() {
    let reply = json!({
        "days": 8, "minDays": 7, "compared": true,
        "counts": {"seen": 3, "wouldMerge": 1, "wouldNot": 2, "merged": 1, "closed": 1, "open": 1, "agree": 1, "disagree": 1},
        "disagreements": [{
            "project": "octo/hello", "pull": 4, "wouldMerge": false,
            "because": ["The Verifier's pass", "A merge queue"], "end": "merged",
        }],
    });
    let text = crate::delivery_cli::delivery_text::shadow(&reply);
    assert!(text.contains("3 seen over 8 days"));
    assert!(text.contains("1 agree, 1 disagree"));
    assert!(text.contains("The comparison is long enough."));
    assert!(text.contains(
        "octo/hello #4: would not, because: The Verifier's pass, A merge queue; the maintainer merged"
    ));
}
