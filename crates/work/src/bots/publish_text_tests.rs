use super::*;

#[test]
fn the_pull_request_text_names_the_excused_tests_and_has_room_for_the_most() {
    let mut proof = proof();
    let mut check = serde_json::json!({"kind": "full", "node": "this Mac", "result": "pass",
        "ms": 1, "log": "x", "excused": ["net::port"], "missing": ["cargo-deny"]});
    proof.checks = vec![serde_json::from_value(check.clone()).expect("check")];
    let body = text::draft_body(&proof, None).expect("body");
    for part in ["excused", "net::port", "cargo-deny"] {
        assert!(body.contains(part), "{part}");
    }
    check["excused"] = serde_json::json!(vec!["p".repeat(60); 400]);
    proof.checks = vec![serde_json::from_value(check).expect("check")];
    assert!(text::draft_body(&proof, None).is_ok());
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
