use super::fake::{host, repo, Script, A, B, C, D};
use crate::delivery::train::host::{Branched, Host, HostError, RevertPullAsk};
use crate::github::Error;
use serde_json::{json, Value};

const NAME: &str = "agent/delivery-revert-7";

fn at(sha: &str) -> Value {
    json!({"object": {"sha": sha}})
}

fn wrote(script: &std::sync::Arc<Script>, method: &str) -> Vec<String> {
    script
        .repo_calls()
        .into_iter()
        .filter(|(m, _)| m == method)
        .map(|(_, tail)| tail)
        .collect()
}

#[test]
fn the_revert_commit_has_the_tree_of_the_base_on_top_of_the_landed_commit() {
    let script = Script::new();
    script
        .on(
            "GET",
            &format!("/git/commits/{A}"),
            200,
            json!({"sha": A, "tree": {"sha": D}}),
        )
        .on("POST", "/git/commits", 201, json!({"sha": C}));
    let made = host(&script).revert_commit(&repo(), B, A).unwrap();
    assert_eq!(made, C);
    let sent = script.bodies("POST", "/git/commits");
    assert_eq!(sent[0]["tree"], D);
    assert_eq!(sent[0]["parents"], json!([B]));
}

#[test]
fn a_branch_for_a_main_that_has_not_moved_points_at_the_revert_commit() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({}));
    let made = host(&script).revert_branch(&repo(), NAME, B, B, C).unwrap();
    assert_eq!(made, Branched::Head(C.to_string()));
    assert_eq!(script.bodies("POST", "/git/refs")[0]["sha"], C);
    assert!(script.bodies("POST", "/merges").is_empty());
}

#[test]
fn a_branch_for_a_main_that_moved_merges_the_revert_into_the_new_tip() {
    let script = Script::new();
    script
        .on("POST", "/git/refs", 201, json!({}))
        .on("POST", "/merges", 201, json!({"sha": D}));
    let made = host(&script).revert_branch(&repo(), NAME, B, A, C).unwrap();
    assert_eq!(made, Branched::Head(D.to_string()));
    assert_eq!(script.bodies("POST", "/git/refs")[0]["sha"], A);
    let merge = &script.bodies("POST", "/merges")[0];
    assert_eq!((&merge["base"], &merge["head"]), (&json!(NAME), &json!(C)));
    assert!(wrote(&script, "PATCH").is_empty(), "nothing is forced");
}

#[test]
fn a_conflict_is_an_answer_of_its_own() {
    let script = Script::new();
    script.on("POST", "/git/refs", 201, json!({})).on(
        "POST",
        "/merges",
        409,
        json!({"message": "Merge conflict"}),
    );
    let made = host(&script).revert_branch(&repo(), NAME, B, A, C);
    assert_eq!(made, Ok(Branched::Conflict));
}

#[test]
fn a_branch_made_before_a_restart_is_taken_up_as_it_is() {
    let script = Script::new();
    script
        .on("GET", &format!("/git/ref/heads/{NAME}"), 200, at(D))
        .on(
            "GET",
            &format!("/git/commits/{D}"),
            200,
            json!({"sha": D, "parents": [{"sha": A}, {"sha": C}]}),
        );
    let made = host(&script).revert_branch(&repo(), NAME, B, A, C);
    assert_eq!(made, Ok(Branched::Head(D.to_string())));
    assert!(wrote(&script, "POST").is_empty());
}

#[test]
fn a_branch_that_holds_something_else_is_left_alone() {
    let script = Script::new();
    script
        .on("GET", &format!("/git/ref/heads/{NAME}"), 200, at(D))
        .on(
            "GET",
            &format!("/git/commits/{D}"),
            200,
            json!({"sha": D, "parents": [{"sha": B}]}),
        );
    let made = host(&script).revert_branch(&repo(), NAME, B, A, C);
    assert!(matches!(made, Err(HostError::Refused(_))), "{made:?}");
    assert!(wrote(&script, "POST").is_empty());
    assert!(wrote(&script, "PATCH").is_empty());
}

fn row(number: u64, head: &str, kind: &str) -> Value {
    json!({
        "number": number,
        "head": {"ref": NAME, "sha": head, "repo": {"full_name": "o/n"}},
        "base": {"ref": "main"},
        "user": {"type": kind},
    })
}

fn ask(head: &str) -> RevertPullAsk<'_> {
    RevertPullAsk {
        name: NAME,
        into: "main",
        head,
        title: "Revert #7",
        body: "why",
    }
}

fn files() -> Value {
    json!([{"filename": "src/a.rs", "previous_filename": "src/b.rs"}])
}

#[test]
fn a_revert_pull_request_that_is_already_there_is_not_opened_again() {
    let script = Script::new();
    script
        .on("GET", "/pulls", 200, json!([row(31, C, "Bot")]))
        .on("GET", "/pulls/31/files", 200, files());
    let pull = host(&script).revert_pull(&repo(), &ask(C)).unwrap();
    assert_eq!(pull.number, 31);
    assert_eq!(pull.paths, vec!["src/a.rs", "src/b.rs"]);
    assert!(!pull.cut);
    assert!(wrote(&script, "POST").is_empty());
}

#[test]
fn a_pull_request_with_another_head_or_from_a_person_is_not_taken_for_ours() {
    let script = Script::new();
    script
        .on(
            "GET",
            "/pulls",
            200,
            json!([row(31, D, "Bot"), row(32, C, "User")]),
        )
        .on("GET", "/pulls/33/files", 200, files())
        .on("POST", "/pulls", 201, json!({"number": 33}));
    let pull = host(&script).revert_pull(&repo(), &ask(C)).unwrap();
    assert_eq!(pull.number, 33);
    assert_eq!(script.bodies("POST", "/pulls")[0]["head"], NAME);
}

#[test]
fn a_landed_commit_is_on_main_when_main_is_at_it_or_ahead_of_it() {
    for (tip, status, want) in [
        (B, "identical", true),
        (C, "ahead", true),
        (C, "diverged", false),
        (C, "behind", false),
    ] {
        let script = Script::new();
        script.on("GET", "/git/ref/heads/main", 200, at(tip)).on(
            "GET",
            "/compare/",
            200,
            json!({"status": status}),
        );
        let found = host(&script).on_main(&repo(), "main", B);
        assert_eq!(found, Ok(want), "{tip} {status}");
    }
}

#[test]
fn an_answer_that_does_not_parse_is_an_error_not_a_yes() {
    let script = Script::new();
    script
        .on("GET", "/git/ref/heads/main", 200, at(C))
        .on("GET", "/compare/", 200, json!({}));
    assert!(host(&script).on_main(&repo(), "main", B).is_err());
    let script = Script::new();
    script.on("GET", &format!("/git/commits/{A}"), 200, json!({"sha": A}));
    assert!(host(&script).revert_commit(&repo(), B, A).is_err());
    assert!(wrote(&script, "POST").is_empty());
}

#[test]
fn a_switch_that_is_off_is_a_refusal_with_its_own_words() {
    let off = notchling_locale::github::permissions_off_pr();
    assert_eq!(
        HostError::from(Error::Refused(off)),
        HostError::Refused(off.to_string())
    );
}
