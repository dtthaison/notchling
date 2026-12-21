use super::fake::{host, repo, Script, A, B, C, D};
use crate::delivery::train::host::{Built, Host, HostError, Moved};
use crate::delivery::train::types::Member;
use serde_json::json;

fn member(n: u64, head: &str) -> Member {
    Member {
        number: n,
        head: head.to_string(),
    }
}

fn ref_body(sha: &str) -> serde_json::Value {
    json!({"ref": "refs/heads/main", "object": {"sha": sha, "type": "commit"}})
}

#[test]
fn main_tip_reads_the_branch_ref() {
    let script = Script::new();
    script.on("GET", "/git/ref/heads/main", 200, ref_body(A));
    assert_eq!(host(&script).main_tip(&repo(), "main").unwrap(), A);
    assert_eq!(
        script.repo_calls(),
        vec![("GET".to_string(), "/git/ref/heads/main".to_string())]
    );
}

#[test]
fn main_tip_refuses_a_bad_branch_and_a_bad_sha() {
    let script = Script::new();
    script.on("GET", "/git/ref/heads/", 200, ref_body("nothex"));
    let host = host(&script);
    assert!(matches!(
        host.main_tip(&repo(), "../x"),
        Err(HostError::Refused(_))
    ));
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::Refused(_))
    ));
}

#[test]
fn one_token_serves_many_calls_and_asks_for_the_delivery_permissions() {
    let script = Script::new();
    script.on("GET", "/git/ref/heads/main", 200, ref_body(A));
    let host = host(&script);
    host.main_tip(&repo(), "main").unwrap();
    host.main_tip(&repo(), "main").unwrap();
    assert_eq!(script.mints(), 1);
    let asked = script.minted().unwrap();
    assert_eq!(asked["repositories"], json!(["n"]));
    assert_eq!(asked["permissions"]["checks"], "read");
    assert_eq!(asked["permissions"]["statuses"], "write");
    assert_eq!(asked["permissions"]["actions"], "write");
    assert_eq!(asked["permissions"]["contents"], "write");
}

#[test]
fn build_opens_the_train_branch_and_merges_each_head_in_order() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    script.then(
        "POST",
        "/merges",
        vec![(201, json!({"sha": C})), (201, json!({"sha": D}))],
    );
    let built = host(&script)
        .build(&repo(), "main", 7, A, &[member(1, B), member(2, C)])
        .unwrap();
    assert_eq!(
        built,
        Built::Done {
            sha: D.into(),
            included: vec![1, 2],
            ejected: vec![]
        }
    );
    assert_eq!(
        script.bodies("POST", "/git/refs"),
        vec![json!({"ref": "refs/heads/train/main/7", "sha": A})]
    );
    assert_eq!(
        script.bodies("POST", "/merges"),
        vec![
            json!({"base": "train/main/7", "head": B, "commit_message": "Merge #1"}),
            json!({"base": "train/main/7", "head": C, "commit_message": "Merge #2"}),
        ]
    );
}

#[test]
fn build_ejects_a_conflict_and_goes_on() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    script.then(
        "POST",
        "/merges",
        vec![(409, json!({})), (201, json!({"sha": D}))],
    );
    let built = host(&script)
        .build(&repo(), "main", 1, A, &[member(1, B), member(2, C)])
        .unwrap();
    let Built::Done {
        sha,
        included,
        ejected,
    } = built
    else {
        panic!("a build");
    };
    assert_eq!((sha.as_str(), included), (D, vec![2]));
    assert_eq!(ejected.len(), 1);
    assert_eq!((ejected[0].number, ejected[0].head.as_str()), (1, B));
    assert!(ejected[0].reason.contains("rebase"));
}

#[test]
fn build_that_conflicts_everywhere_builds_nothing_and_removes_its_branch() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    script.on("POST", "/merges", 409, json!({}));
    script.on("DELETE", "/git/refs/heads/train/main/3", 204, json!({}));
    let built = host(&script)
        .build(&repo(), "main", 3, A, &[member(1, B)])
        .unwrap();
    let Built::Done {
        sha,
        included,
        ejected,
    } = built
    else {
        panic!("a build");
    };
    assert!(sha.is_empty() && included.is_empty());
    assert_eq!(ejected.len(), 1);
    assert!(script.repo_calls().contains(&(
        "DELETE".to_string(),
        "/git/refs/heads/train/main/3".to_string()
    )));
}

#[test]
fn build_resets_a_train_branch_that_already_exists_and_only_that_one() {
    let script = Script::new();
    script.on("POST", "/git/refs", 422, json!({}));
    script.on("PATCH", "/git/refs/heads/train/main/4", 200, json!({}));
    script.on("POST", "/merges", 201, json!({"sha": C}));
    host(&script)
        .build(&repo(), "main", 4, A, &[member(1, B)])
        .unwrap();
    assert_eq!(
        script.bodies("PATCH", "/git/refs/heads/train/main/4"),
        vec![json!({"sha": A, "force": true})]
    );
    assert!(!script
        .repo_calls()
        .iter()
        .any(|(_, tail)| tail == "/git/refs/heads/main"));
}

#[test]
fn build_stops_on_a_server_error_instead_of_guessing() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    script.on("POST", "/merges", 500, json!({}));
    assert!(host(&script)
        .build(&repo(), "main", 1, A, &[member(1, B)])
        .is_err());
}

#[test]
fn build_refuses_a_head_that_is_not_a_commit_id() {
    let script = Script::new();
    let err = host(&script)
        .build(&repo(), "main", 1, A, &[member(1, "main")])
        .unwrap_err();
    assert!(matches!(err, HostError::Refused(_)));
    assert!(script.repo_calls().is_empty());
}

fn landing(script: &Script) {
    script.then("GET", "/git/ref/heads/main", vec![(200, ref_body(A))]);
    script.on("POST", &format!("/statuses/{C}"), 201, json!({}));
}

#[test]
fn fast_forward_moves_main_without_force_to_the_tested_commit() {
    let script = Script::new();
    landing(&script);
    script.on("PATCH", "/git/refs/heads/main", 200, ref_body(C));
    let moved = host(&script).fast_forward(&repo(), "main", A, C).unwrap();
    assert_eq!(moved, Moved::Landed);
    assert_eq!(
        script.bodies("PATCH", "/git/refs/heads/main"),
        vec![json!({"sha": C, "force": false})]
    );
    let status = script.bodies("POST", &format!("/statuses/{C}"));
    assert_eq!(status.len(), 1);
    assert_eq!(status[0]["context"], "delivery-landed");
    assert_eq!(status[0]["state"], "success");
    let order: Vec<String> = script.repo_calls().into_iter().map(|(m, _)| m).collect();
    assert_eq!(order, vec!["GET", "POST", "PATCH"]);
}

#[test]
fn fast_forward_sees_that_main_already_moved_and_changes_nothing() {
    let script = Script::new();
    script.on("GET", "/git/ref/heads/main", 200, ref_body(B));
    let moved = host(&script).fast_forward(&repo(), "main", A, C).unwrap();
    assert_eq!(moved, Moved::MainMoved);
    assert_eq!(script.repo_calls().len(), 1);
}

#[test]
fn fast_forward_that_finds_main_at_the_tested_commit_is_landed() {
    let script = Script::new();
    script.on("GET", "/git/ref/heads/main", 200, ref_body(C));
    let moved = host(&script).fast_forward(&repo(), "main", A, C).unwrap();
    assert_eq!(moved, Moved::Landed);
    assert_eq!(script.repo_calls().len(), 1);
}

#[test]
fn fast_forward_422_with_main_moved_is_main_moved() {
    let script = Script::new();
    script.then(
        "GET",
        "/git/ref/heads/main",
        vec![(200, ref_body(A)), (200, ref_body(B))],
    );
    script.on("POST", &format!("/statuses/{C}"), 201, json!({}));
    script.on("PATCH", "/git/refs/heads/main", 422, json!({}));
    let moved = host(&script).fast_forward(&repo(), "main", A, C).unwrap();
    assert_eq!(moved, Moved::MainMoved);
}

#[test]
fn fast_forward_422_with_main_unmoved_is_a_refusal_not_a_move() {
    let script = Script::new();
    script.on("GET", "/git/ref/heads/main", 200, ref_body(A));
    script.on("POST", &format!("/statuses/{C}"), 201, json!({}));
    script.on("PATCH", "/git/refs/heads/main", 422, json!({}));
    let err = host(&script)
        .fast_forward(&repo(), "main", A, C)
        .unwrap_err();
    assert!(matches!(err, HostError::Refused(_)));
}

#[test]
fn fast_forward_403_is_a_refusal_naming_the_app_and_rulesets() {
    let script = Script::new();
    landing(&script);
    script.on("PATCH", "/git/refs/heads/main", 403, json!({}));
    let err = host(&script)
        .fast_forward(&repo(), "main", A, C)
        .unwrap_err();
    assert!(matches!(&err, HostError::Refused(t) if t.contains("ruleset")));
}

#[test]
fn fast_forward_422_after_a_lost_answer_finds_main_already_there() {
    let script = Script::new();
    script.then(
        "GET",
        "/git/ref/heads/main",
        vec![(200, ref_body(A)), (200, ref_body(C))],
    );
    script.on("POST", &format!("/statuses/{C}"), 201, json!({}));
    script.on("PATCH", "/git/refs/heads/main", 422, json!({}));
    let moved = host(&script).fast_forward(&repo(), "main", A, C).unwrap();
    assert_eq!(moved, Moved::Landed);
}

#[test]
fn fast_forward_409_with_main_moved_is_main_moved_and_not_a_stuck_error() {
    let script = Script::new();
    script.then(
        "GET",
        "/git/ref/heads/main",
        vec![(200, ref_body(A)), (200, ref_body(B))],
    );
    script.on("POST", &format!("/statuses/{C}"), 201, json!({}));
    script.on("PATCH", "/git/refs/heads/main", 409, json!({}));
    let moved = host(&script).fast_forward(&repo(), "main", A, C).unwrap();
    assert_eq!(moved, Moved::MainMoved);
}

#[test]
fn an_answer_without_a_commit_id_is_unavailable_not_a_refusal() {
    let script = Script::new();
    landing(&script);
    script.on(
        "PATCH",
        "/git/refs/heads/main",
        200,
        serde_json::Value::Null,
    );
    let err = host(&script)
        .fast_forward(&repo(), "main", A, C)
        .unwrap_err();
    assert!(matches!(err, HostError::Unavailable(_)));
    let script = Script::new();
    script.on("GET", "/git/ref/heads/main", 200, json!({}));
    let err = host(&script).main_tip(&repo(), "main").unwrap_err();
    assert!(matches!(err, HostError::Unavailable(_)));
}

#[test]
fn build_ejects_a_head_that_github_will_not_merge_422_and_goes_on() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    script.then(
        "POST",
        "/merges",
        vec![(422, json!({})), (201, json!({"sha": C}))],
    );
    let built = host(&script)
        .build(&repo(), "main", 1, A, &[member(1, B), member(2, D)])
        .unwrap();
    let Built::Done {
        sha,
        included,
        ejected,
    } = built
    else {
        panic!("not done");
    };
    assert_eq!((sha.as_str(), included), (C, vec![2]));
    assert_eq!(ejected.len(), 1);
    assert_eq!(ejected[0].number, 1);
}

#[test]
fn a_410_is_a_gone_answer_and_a_rate_limited_403_is_a_wait_not_a_refusal() {
    let script = Script::new();
    script.on("GET", "/git/ref/heads/main", 410, json!({}));
    let err = host(&script).main_tip(&repo(), "main").unwrap_err();
    assert!(matches!(err, HostError::Unavailable(t) if t == crate::delivery::train::host::GONE));
    let script = Script::new();
    script.on(
        "GET",
        "/git/ref/heads/main",
        403,
        json!({"message": "API rate limit exceeded for installation"}),
    );
    let err = host(&script).main_tip(&repo(), "main").unwrap_err();
    assert!(matches!(&err, HostError::Unavailable(t) if t.contains("rate limiting")));
    let script = Script::new();
    script.on("GET", "/git/ref/heads/main", 429, json!({}));
    assert!(matches!(
        host(&script).main_tip(&repo(), "main"),
        Err(HostError::Unavailable(_))
    ));
}

#[test]
fn an_empty_201_from_merges_is_not_an_already_merged_204() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    script.on("POST", "/merges", 201, serde_json::Value::Null);
    script.on("DELETE", "/git/refs/heads/train/main/3", 204, json!({}));
    let err = host(&script)
        .build(&repo(), "main", 3, A, &[member(5, B)])
        .unwrap_err();
    assert!(matches!(err, HostError::Unavailable(_)));
}

#[test]
fn a_204_from_merges_is_already_merged_and_moves_no_tip() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    script.on("POST", "/merges", 204, serde_json::Value::Null);
    script.on("DELETE", "/git/refs/heads/train/main/3", 204, json!({}));
    let built = host(&script)
        .build(&repo(), "main", 3, A, &[member(5, B)])
        .unwrap();
    assert!(matches!(built, Built::Done { ref sha, .. } if sha.is_empty()));
}

#[test]
fn a_merge_answer_without_a_commit_id_removes_the_train_branch_before_failing() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    script.on("POST", "/merges", 201, serde_json::Value::Null);
    script.on("DELETE", "/git/refs/heads/train/main/3", 204, json!({}));
    let err = host(&script)
        .build(&repo(), "main", 3, A, &[member(5, B)])
        .unwrap_err();
    assert!(matches!(err, HostError::Unavailable(_)));
    assert!(script.repo_calls().contains(&(
        "DELETE".to_string(),
        "/git/refs/heads/train/main/3".to_string()
    )));
}

struct Shut;

impl notchling_engine::forge::permission::Gate for Shut {
    fn allows(&self, _: &str, _: notchling_engine::forge::permission::Permission) -> bool {
        false
    }
}

#[test]
fn the_train_moves_no_ref_while_the_push_switch_is_off() {
    let script = Script::new();
    landing(&script);
    script.on("PATCH", "/git/refs/heads/main", 200, ref_body(C));
    let err = host(&script)
        .with_gate(std::sync::Arc::new(Shut))
        .fast_forward(&repo(), "main", A, C)
        .unwrap_err();
    assert!(format!("{err:?}").contains("push"), "{err:?}");
    assert!(script.bodies("PATCH", "/git/refs/heads/main").is_empty());
}
