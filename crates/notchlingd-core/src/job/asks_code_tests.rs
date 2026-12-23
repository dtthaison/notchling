use super::tests::{args_for, rig, Rig};
use super::*;
use notchling_engine::code_host::{Detection, Flow, HostKind};

fn found(flow: Flow, remote: Option<&str>, host: Option<&str>) -> Detection {
    Detection {
        repo: true,
        kind: match flow {
            Flow::Github => HostKind::Github,
            Flow::Git => HostKind::Git,
            Flow::Bundle => HostKind::None,
        },
        flow: Some(flow),
        remote: remote.map(str::to_string),
        remote_name: remote.map(|_| "origin".to_string()),
        host: host.map(str::to_string),
        branch: Some("main".to_string()),
        root: Some("/work/a".to_string()),
        why: None,
    }
}

fn send(r: &Rig, key: &str) -> Value {
    let mut args = args_for("claude", key);
    args["code"] = json!("send");
    r.call(ops::CLUSTER_DISPATCH, args).unwrap()
}

fn lines(reply: &Value) -> Vec<String> {
    reply["request"]["facts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|f| f["line"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn a_github_project_is_sent_from_github_and_the_reply_says_so() {
    let r = rig("code-github");
    *r.hands.found.lock().unwrap() = Some(found(
        Flow::Github,
        Some("git@github.com:me/app.git"),
        Some("github.com"),
    ));
    let reply = send(&r, "k-github");
    assert_eq!(reply["source"], "github");
    assert_eq!(reply["remote"], "git@github.com:me/app.git");
    assert_eq!(reply["request"]["change"]["source"], "github");
    assert!(lines(&reply).contains(&"consent-job-code-remote".to_string()));
    let id = r.card_of(&reply);
    let done = r.allow(&id, "mac");
    assert_eq!(done.state.as_str(), "applied");
    let args = r.hands.calls.lock().unwrap()[0].1.clone();
    assert_eq!(args["code"], "send");
    assert_eq!(done.result.as_ref().unwrap()["source"], "github");
}

#[test]
fn another_git_host_is_reported_as_git_with_its_url() {
    let r = rig("code-git");
    *r.hands.found.lock().unwrap() = Some(found(
        Flow::Git,
        Some("ssh://git@git.example.org/team/app.git"),
        Some("git.example.org"),
    ));
    let reply = send(&r, "k-git");
    assert_eq!(reply["source"], "git");
    assert_eq!(reply["remote"], "ssh://git@git.example.org/team/app.git");
}

#[test]
fn a_project_with_no_remote_asks_on_a_card_that_says_it_goes_as_a_bundle() {
    let r = rig("code-bundle");
    *r.hands.found.lock().unwrap() = Some(found(Flow::Bundle, None, None));
    let reply = send(&r, "k-bundle");
    assert_eq!(reply["source"], "bundle");
    assert_eq!(reply["remote"], Value::Null);
    assert_eq!(reply["state"], "waiting");
    assert!(lines(&reply).contains(&"consent-job-code-bundle".to_string()));
    assert!(
        r.ran().is_empty(),
        "nothing is sent before the user says yes"
    );
}

#[test]
fn a_dry_run_reports_the_source_and_asks_nothing() {
    let r = rig("code-dry");
    *r.hands.found.lock().unwrap() = Some(found(Flow::Bundle, None, None));
    let mut args = args_for("claude", "k-dry");
    args["code"] = json!("send");
    args["dryRun"] = json!(true);
    let reply = r.call(ops::CLUSTER_DISPATCH, args).unwrap();
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["source"], "bundle");
    assert!(r.ran().is_empty());
}

#[test]
fn a_folder_that_is_no_project_is_refused_with_the_reason() {
    let r = rig("code-none");
    let mut refused = found(Flow::Bundle, None, None);
    refused.flow = None;
    refused.why = Some("That repository has no commits yet".to_string());
    *r.hands.found.lock().unwrap() = Some(refused);
    let mut args = args_for("claude", "k-none");
    args["code"] = json!("send");
    let e = r.call(ops::CLUSTER_DISPATCH, args).unwrap_err();
    assert!(e.message.contains("no commits"), "{}", e.message);
}

#[test]
fn a_dispatch_without_code_send_reads_no_remote() {
    let r = rig("code-folder");
    let reply = r
        .call(ops::CLUSTER_DISPATCH, args_for("claude", "k-plain"))
        .unwrap();
    assert!(reply.get("source").is_none());
    assert!(!lines(&reply)
        .iter()
        .any(|l| l.starts_with("consent-job-code")));
}

#[test]
fn a_code_value_that_is_not_send_or_folder_is_refused() {
    let r = rig("code-bad");
    let mut args = args_for("claude", "k-bad");
    args["code"] = json!("tar");
    assert!(r.call(ops::CLUSTER_DISPATCH, args).is_err());
}
