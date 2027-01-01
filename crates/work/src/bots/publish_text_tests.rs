use super::*;

const OTHERS: &str = "The other crates' tests did not run there.";

fn body_of(more: serde_json::Value) -> String {
    let mut check = serde_json::json!({"kind": "full", "node": "this Mac", "result": "pass",
        "ms": 1, "log": "x"});
    for (key, value) in more.as_object().expect("fields") {
        check[key] = value.clone();
    }
    let mut proof = proof();
    proof.checks = vec![serde_json::from_value(check).expect("check")];
    text::draft_body(&proof, None).expect("body")
}

#[test]
fn the_pull_request_text_counts_the_excused_tests_and_names_ten_at_most() {
    let body = body_of(serde_json::json!({"excused": ["net::port"], "missing": ["cargo-deny"]}));
    let one = "1 test also fails without this change, so it did not count: net::port.";
    assert!(body.contains(one), "{body}");
    assert!(body.contains("cargo-deny"));

    let most: Vec<String> = (0..1_000)
        .map(|n| format!("t{n:03}_{}", "p".repeat(195)))
        .collect();
    let body = body_of(serde_json::json!({"excused": most}));
    let told = "1,000 tests also fail without this change, so they did not count: t000_";
    assert!(body.contains(told));
    assert!(body.contains(", …."));
    assert!(body.contains("t009_") && !body.contains("t010_"));
    assert!(!body_of(serde_json::json!({})).contains("without this change"));
}

#[test]
fn the_pull_request_text_names_the_tests_that_passed_when_run_again() {
    let body = body_of(serde_json::json!({"again": ["net::slow"]}));
    let one = "1 test failed, then passed when run again: net::slow.";
    assert!(body.contains(one), "{body}");
    let most: Vec<String> = (0..1_000).map(|n| format!("t{n:03}")).collect();
    let body = body_of(serde_json::json!({"again": most, "excused": ["net::port"]}));
    let told = "1,000 tests failed, then passed when run again: t000, ";
    assert!(body.contains(told) && body.contains("t009, …."), "{body}");
    assert!(body.contains("net::port") && !body.contains("t010"));
    assert!(!body_of(serde_json::json!({})).contains("run again"));
}

#[test]
fn the_pull_request_text_claims_only_the_tests_that_ran() {
    let part = |crates: &[&str], wide: bool| {
        body_of(serde_json::json!({"part": {"crates": crates, "wide": wide}}))
    };
    let body = part(&["a", "b", "c"], false);
    assert!(body.contains(&format!("The tests of 3 crates ran on this Mac. {OTHERS}")));
    let body = part(&["a"], false);
    assert!(body.contains(&format!("The tests of 1 crate ran on this Mac. {OTHERS}")));
    let body = part(&[], false);
    assert!(body.contains("No crate's tests ran on this Mac.") && !body.contains(OTHERS));
    let body = part(&["a", "b"], true);
    assert!(body.contains(&format!("{OTHERS} This change can affect every crate.")));
    assert!(!body.contains("GitHub"), "{body}");
    assert!(!body_of(serde_json::json!({})).contains("ran on"));

    let every = serde_json::json!({"crates": ["a", "b"], "wide": true, "all": true});
    let body = body_of(serde_json::json!({"part": every, "node": "m1"}));
    let told = "The tests of 2 crates ran on m1. This change can affect every crate.";
    assert!(body.contains(told) && !body.contains(OTHERS), "{body}");
    let some = body_of(serde_json::json!({"part": {"crates": ["a"], "all": false}}));
    assert!(!some.contains("\"all\""), "{some}");
}

#[test]
fn a_proof_with_four_hundred_long_crate_names_still_fits() {
    let crates: Vec<String> = (0..400)
        .map(|n| format!("c{n:03}{}", "x".repeat(60)))
        .collect();
    let body = body_of(serde_json::json!({"part": {"crates": crates, "wide": true}}));
    assert!(body.contains("The tests of 400 crates ran on this Mac"));
}

fn push_of(rig: &Rig, index: u32, sha: &'static str) {
    rig.run(Some(index), Action::Push(Head { sha, ..head() }))
        .expect("pushed");
}

#[test]
fn a_branch_somebody_else_moved_keeps_its_pull_request_text() {
    const NEXT: &str = "dddddddddddddddddddddddddddddddddddddddd";
    const OTHER: &str = "cccccccccccccccccccccccccccccccccccccccc";
    let rig = Rig::new();
    let draft = |index, proof: &ProofV1| {
        rig.run(
            Some(index),
            Action::Draft {
                branch: BRANCH,
                title: "Fix",
                proof,
                summary: None,
            },
        )
    };
    push_of(&rig, 10, HEAD);
    let made = draft(1, &proof()).expect("draft");
    let mut second = proof();
    second.head = NEXT.into();
    push_of(&rig, 11, NEXT);
    rig.write.set_pull_head(made.number.unwrap_or(0), OTHER);
    let acts = rig.write.acts().len();
    assert_eq!(draft(2, &second), Err(Failure::Refused("pull_moved")));
    assert_eq!(rig.write.acts().len(), acts);
}

#[test]
fn a_later_push_rewrites_the_proof_in_the_pull_request_text() {
    const NEXT: &str = "dddddddddddddddddddddddddddddddddddddddd";
    let rig = Rig::new();
    let draft = |index, proof: &ProofV1| {
        rig.run(
            Some(index),
            Action::Draft {
                branch: BRANCH,
                title: "Fix",
                proof,
                summary: None,
            },
        )
    };
    push_of(&rig, 10, HEAD);
    let made = draft(1, &proof()).expect("draft");
    let mut second = proof();
    second.head = NEXT.into();
    push_of(&rig, 11, NEXT);
    let told = draft(2, &second).expect("told");
    assert_eq!(told.number, made.number);
    let pull = rig.write.pulls().remove(0);
    let body = pull["body"].as_str().unwrap_or_default();
    assert!(body.contains(&format!("\"head\": \"{NEXT}\"")), "{body}");

    rig.write.set_pull_head(made.number.unwrap_or(0), NEXT);
    let acts = rig.write.acts().len();
    draft(3, &second).expect("nothing new to say");
    assert_eq!(rig.write.acts().len(), acts);
}
