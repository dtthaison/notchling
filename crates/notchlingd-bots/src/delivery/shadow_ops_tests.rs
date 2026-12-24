use crate::delivery_train::rig_tests::{rig, seed_shadow, NOW};
use crate::delivery_train::shadow_ops::DeliveryShadowOps;
use crate::delivery_train::shadow_sweep::LastPass;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, Tier};
use notchling_work::delivery::shadow::{self, End};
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
    let rig = rig("shadow-op-rows", Vec::new(), 3);
    seed_shadow(&rig, &[1, 2]);
    shadow::settle(
        rig.tmp.path(),
        "octo/hello",
        1,
        "h1",
        End::Merged,
        NOW + 1_000,
    )
    .expect("settle");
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
    let rig = rig("shadow-op-other", Vec::new(), 3);
    seed_shadow(&rig, &[1]);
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
fn the_text_says_both_levels_the_days_what_is_pending_and_the_last_pass() {
    let row = json!({
        "project": "octo/hello", "pull": 4, "wouldMerge": false,
        "because": ["The Verifier's pass", "A merge queue"], "end": "merged",
    });
    let reply = json!({
        "days": 8, "minDays": 7, "passes": 3, "compared": true, "now": 1000,
        "counts": {"seen": 3, "wouldMerge": 1, "wouldNot": 2, "merged": 1, "closed": 1, "open": 1, "agree": 1, "disagree": 1},
        "disagreements": [row],
        "full": {
            "compared": false,
            "counts": {"seen": 3, "wouldMerge": 2, "wouldNot": 1, "merged": 1, "closed": 1, "open": 1, "agree": 0, "disagree": 2},
            "disagreements": [],
        },
        "pending": {"pulls": 2, "items": ["Smoke test on m1"]},
        "lastPass": {"project": "octo/hello", "at": 400, "complete": false, "error": "no App"},
    });
    let text = crate::delivery_cli::delivery_text::shadow(&reply);
    assert!(text.contains("3 seen over 8 days"), "{text}");
    assert!(text.contains("3 of 7 days"), "{text}");
    assert!(
        text.contains("Tiered: 1 would merge, 2 would not"),
        "{text}"
    );
    assert!(text.contains("Full: 2 would merge, 1 would not"), "{text}");
    assert!(text.contains("1 agree, 1 disagree"), "{text}");
    assert!(text.contains("0 agree, 2 disagree"), "{text}");
    assert!(text.contains("The comparison is long enough."), "{text}");
    assert!(text.contains(
        "octo/hello #4: would not, because: The Verifier's pass, A merge queue; the maintainer merged"
    ));
    assert!(
        text.contains("Pending on 2 pull requests: Smoke test on m1"),
        "{text}"
    );
    assert!(
        text.contains("Last pass: octo/hello, 10 min ago, incomplete: no App"),
        "{text}"
    );
}

#[test]
fn the_last_pass_comes_back_with_the_record() {
    let rig = rig("shadow-op-last", Vec::new(), 3);
    let group = DeliveryShadowOps::new(rig.train.clone());
    assert!(group.shadow(&json!({})).expect("shadow")["lastPass"].is_null());
    rig.train.keep_shadow_pass(
        "Octo/Hello",
        LastPass {
            at: NOW,
            complete: false,
            error: Some("why".into()),
        },
    );
    let reply = group
        .shadow(&json!({"project": "octo/hello"}))
        .expect("shadow");
    assert_eq!(reply["lastPass"]["at"], NOW);
    assert_eq!(reply["lastPass"]["complete"], false);
    assert_eq!(reply["lastPass"]["error"], "why");
}

#[test]
fn every_open_pull_says_who_reviewed_it_and_who_wrote_it() {
    let rig = rig("shadow-op-review", Vec::new(), 3);
    seed_shadow(&rig, &[1, 2]);
    shadow::settle(
        rig.tmp.path(),
        "octo/hello",
        1,
        "h1",
        End::Merged,
        NOW + 1_000,
    )
    .expect("settle");
    let reply = DeliveryShadowOps::new(rig.train.clone())
        .shadow(&json!({"project": "octo/hello"}))
        .expect("shadow");
    assert_eq!(reply["reviews"].as_array().map(Vec::len), Some(1));
    assert_eq!(reply["reviews"][0]["pull"], 2);
    let reply = json!({"reviews": [
        {"project": "octo/hello", "pull": 4, "reviewer": "sonnet", "author": "opus", "why": null},
        {"project": "octo/hello", "pull": 5, "reviewer": null, "author": null, "why": "no review"},
    ]});
    let text = crate::delivery_cli::delivery_text::shadow(&reply);
    assert!(
        text.contains("octo/hello #4: reviewed by sonnet, written by opus"),
        "{text}"
    );
    assert!(
        text.contains(
            "octo/hello #5: reviewed by nobody, written by unknown. Not counted: no review"
        ),
        "{text}"
    );
}
