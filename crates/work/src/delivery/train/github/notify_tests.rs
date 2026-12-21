use super::fake::{host, repo, Script, B};
use crate::delivery::train::host::{Host, HostError};
use crate::delivery::train::types::Eject;
use serde_json::json;

fn eject() -> Eject {
    Eject {
        number: 9,
        head: B.to_string(),
        reason: "failed rust-test twice".to_string(),
    }
}

#[test]
fn eject_comments_labels_and_posts_a_failure_status_on_the_head() {
    let script = Script::new();
    script.on("POST", "/issues/9/comments", 201, json!({}));
    script.on("POST", "/issues/9/labels", 200, json!([]));
    script.on("POST", &format!("/statuses/{B}"), 201, json!({}));
    host(&script).eject(&repo(), &eject()).unwrap();
    let comment = &script.bodies("POST", "/issues/9/comments")[0];
    assert!(comment["body"]
        .as_str()
        .unwrap()
        .contains("failed rust-test twice"));
    assert_eq!(
        script.bodies("POST", "/issues/9/labels"),
        vec![json!({"labels": ["notchling:ejected"]})]
    );
    assert_eq!(
        script.bodies("POST", &format!("/statuses/{B}")),
        vec![json!({
            "state": "failure",
            "context": "delivery-train",
            "description": "failed rust-test twice",
        })]
    );
}

#[test]
fn eject_still_does_the_rest_when_one_step_fails_and_says_so() {
    let script = Script::new();
    script.on("POST", "/issues/9/comments", 403, json!({}));
    script.on("POST", "/issues/9/labels", 200, json!([]));
    script.on("POST", &format!("/statuses/{B}"), 201, json!({}));
    let err = host(&script).eject(&repo(), &eject()).unwrap_err();
    assert!(matches!(err, HostError::Refused(_)));
    assert_eq!(script.repo_calls().len(), 3);
}

#[test]
fn eject_strips_control_characters_and_caps_the_description() {
    let script = Script::new();
    script.on("POST", "/issues/9/comments", 201, json!({}));
    script.on("POST", "/issues/9/labels", 200, json!([]));
    script.on("POST", &format!("/statuses/{B}"), 201, json!({}));
    let mut long = eject();
    long.reason = format!("bad\u{7}\n{}", "x".repeat(400));
    host(&script).eject(&repo(), &long).unwrap();
    let status = &script.bodies("POST", &format!("/statuses/{B}"))[0];
    let text = status["description"].as_str().unwrap();
    assert_eq!(text.chars().count(), 140);
    assert!(!text.chars().any(char::is_control));
}
