use super::agent::{AgentGroup, AgentTarget};
use super::blocker::{Blocker, BlockerKind};
use super::jobs::agent_from_job;
use serde_json::{json, Value};

fn none(_: &str) -> Option<f64> {
    None
}

fn job(state: &str, needs: &str) -> Value {
    json!({
        "state": state, "tempo": "blocked", "needs": needs, "detail": "restarted",
        "template": "bg", "name": "content",
        "sessionId": "be50d36a-4348-4ba6-ab58-96959399a893",
        "cwd": "/Users/me/app", "updatedAt": "2026-11-14T14:56:40.293Z"
    })
}

fn blocker_of(state: &str, needs: &str) -> Option<Blocker> {
    agent_from_job(&job(state, needs), "be50d36a", None, &none).blocker
}

#[test]
fn a_new_project_mcp_server_is_an_mcp_approval_that_names_the_server() {
    let blocker = blocker_of(
        "blocked",
        "approve 1 new project MCP server (lingeva-content) — attach to respond",
    )
    .expect("blocker");
    assert_eq!(blocker.kind, BlockerKind::McpApproval);
    assert_eq!(blocker.text, "new MCP server lingeva-content");
    assert_eq!(blocker.attach, "claude attach be50d36a");
}

#[test]
fn several_new_servers_are_listed_in_one_text() {
    let blocker = blocker_of(
        "blocked",
        "approve 2 new project MCP servers (alpha, beta) — attach to respond",
    )
    .expect("blocker");
    assert_eq!(blocker.kind, BlockerKind::McpApproval);
    assert_eq!(blocker.text, "new MCP servers alpha, beta");
}

#[test]
fn trust_and_login_prompts_have_their_own_kinds() {
    let trust = blocker_of("blocked", "trust this folder? — attach to respond").unwrap();
    assert_eq!(trust.kind, BlockerKind::TrustFolder);
    assert_eq!(trust.text, "trust this folder?");
    let login = blocker_of("blocked", "sign in with /login — attach to respond").unwrap();
    assert_eq!(login.kind, BlockerKind::Login);
}

#[test]
fn an_unknown_startup_prompt_is_other_with_its_own_words() {
    let other = blocker_of("blocked", "pick a theme — attach to respond").unwrap();
    assert_eq!(other.kind, BlockerKind::Other);
    assert_eq!(other.text, "pick a theme");
}

#[test]
fn a_hyphen_before_the_attach_words_counts_too() {
    let blocker = blocker_of(
        "blocked",
        "approve 1 new project MCP server (a) - attach to respond",
    );
    assert_eq!(blocker.unwrap().text, "new MCP server a");
}

#[test]
fn a_question_the_agent_wrote_is_not_a_blocker() {
    assert_eq!(
        blocker_of("blocked", "OK to run gitlab-ctl reconfigure on the server?"),
        None
    );
    assert_eq!(
        blocker_of(
            "blocked",
            "should I attach to respond to the MCP server (x) review?"
        ),
        None
    );
}

#[test]
fn only_a_session_that_needs_input_has_a_blocker() {
    let working = json!({
        "state": "working", "tempo": "active",
        "detail": "approve 1 new project MCP server (a) — attach to respond",
        "cwd": "/w", "updatedAt": "2026-11-14T14:56:40.293Z"
    });
    let agent = agent_from_job(&working, "ab12", None, &none);
    assert_eq!(agent.group, AgentGroup::Working);
    assert_eq!(agent.blocker, None);
}

#[test]
fn the_detail_field_is_read_when_there_is_no_needs() {
    let mut value = job("blocked", "");
    value.as_object_mut().unwrap().remove("needs");
    value["detail"] = json!("approve 1 new project MCP server (x) — attach to respond");
    let agent = agent_from_job(&value, "ab12", None, &none);
    assert_eq!(agent.blocker.unwrap().text, "new MCP server x");
    assert!(matches!(agent.target, AgentTarget::Job(_)));
}

#[test]
fn the_blocker_serializes_snake_case_and_stays_out_of_rows_without_one() {
    let agent = agent_from_job(
        &job(
            "blocked",
            "approve 1 new project MCP server (lingeva-content) — attach to respond",
        ),
        "be50d36a",
        None,
        &none,
    );
    let wire = serde_json::to_value(&agent).unwrap();
    assert_eq!(
        wire["blocker"],
        json!({
            "kind": "mcp_approval",
            "text": "new MCP server lingeva-content",
            "attach": "claude attach be50d36a"
        })
    );
    let back: super::agent::Agent = serde_json::from_value(wire).unwrap();
    assert_eq!(back, agent);
    let plain = agent_from_job(&job("blocked", "OK to go?"), "ab", None, &none);
    assert!(serde_json::to_value(&plain)
        .unwrap()
        .get("blocker")
        .is_none());
}
