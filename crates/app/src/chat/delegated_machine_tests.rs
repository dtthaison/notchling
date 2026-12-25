use super::*;
use crate::testutil::Scratch;
use notchling_engine::delegate::options::{Options, Tool};
use std::time::Duration;

fn job(tool: Tool, machine: Option<&str>) -> Delegation {
    let options = Options {
        tool,
        prompt: "Review the diff".into(),
        model: Some("gemini-4-carbon".into()),
        effort: Some("high".into()),
        folder: "/work".into(),
        out: None,
        write: false,
        commands: Vec::new(),
        map: false,
        session: None,
        timeout: Duration::from_secs(30),
    };
    let mut d = Delegation::new("mine", "/work", &options, 100.0, 1);
    d.machine = machine.map(str::to_owned);
    d
}

fn cluster_of(names: &[&str]) -> ClusterModel {
    let members: Vec<serde_json::Value> = names
        .iter()
        .map(|n| serde_json::json!({"id": format!("id-{n}"), "name": n, "state": "active"}))
        .collect();
    ClusterModel::from_status(
        &serde_json::json!({"cluster": {"name": "c"}, "members": members}),
        &format!("id-{}", names[0]),
    )
}

fn detail_of(record: Delegation, machines: &Machines) -> String {
    let s = Scratch::new("deleg-machine");
    let (codex, agy) = (s.path().join("codex/sessions"), s.path().join("agy"));
    let p = Places {
        codex_sessions: &codex,
        antigravity: &agy,
        claude_projects: &[],
    };
    let records = vec![record];
    let agents = subagents(&records, &["mine".into()], &p, 130.0, &|_| true);
    let names = machine_labels(&records, machines);
    crate::chat::subagent_rows::subagent_row_on(&agents[0], None, names.get(&agents[0].id)).detail
}

#[test]
fn a_remote_job_row_names_its_machine_after_the_tool() {
    let detail = detail_of(
        job(Tool::Agy, Some("m1")),
        &Machines::of(&cluster_of(&["mac", "m1"])),
    );
    let parts: Vec<&str> = detail.split(" · ").collect();
    assert_eq!(parts[1], notchling_locale::chat::delegated_antigravity());
    assert_eq!(parts[2], "m1", "{detail}");
    assert!(parts[3].starts_with("gemini-4-carbon"), "{detail}");
}

#[test]
fn a_local_job_names_this_mac_only_when_the_cluster_has_several_machines() {
    let one = detail_of(job(Tool::Agy, None), &Machines::of(&cluster_of(&["mac"])));
    assert!(!one.contains("mac"), "{one}");
    let unknown = detail_of(job(Tool::Agy, None), &Machines::default());
    assert_eq!(unknown, one);
    let many = detail_of(
        job(Tool::Agy, None),
        &Machines::of(&cluster_of(&["mac", "m1"])),
    );
    assert_eq!(many.split(" · ").nth(2), Some("mac"), "{many}");
}

#[test]
fn a_remote_job_keeps_its_machine_in_a_one_machine_cluster_view() {
    let detail = detail_of(
        job(Tool::Agy, Some("m1")),
        &Machines::of(&cluster_of(&["mac"])),
    );
    assert_eq!(detail.split(" · ").nth(2), Some("m1"), "{detail}");
}

#[test]
fn removed_and_pending_machines_do_not_count_as_cluster_members() {
    let status = serde_json::json!({"cluster": {"name": "c"}, "members": [
        {"id": "a", "name": "mac", "state": "active"},
        {"id": "b", "name": "old", "state": "removed"},
        {"id": "c", "name": "new", "state": "pending"},
    ]});
    let machines = Machines::of(&ClusterModel::from_status(&status, "a"));
    assert_eq!(machines.count, 1);
    assert_eq!(machines.local.as_deref(), Some("mac"));
}

#[test]
fn a_claude_code_row_puts_the_machine_between_the_tool_and_the_account() {
    let mut remote = job(Tool::Claude, Some("m1"));
    remote.account = Some("me@work.test".into());
    let detail = detail_of(remote, &Machines::of(&cluster_of(&["mac", "m1"])));
    let parts: Vec<&str> = detail.split(" · ").collect();
    assert_eq!(parts[1], notchling_locale::chat::delegated_claude_bare());
    assert_eq!(parts[2], "m1", "{detail}");
    assert_eq!(parts[3], "me@work.test", "{detail}");
}

#[test]
fn a_claude_code_row_of_an_agents_job_shows_the_masked_name() {
    let mut local = job(Tool::Claude, None);
    local.account = Some("acct-1".into());
    local.account_label = Some("m***@w***.test".into());
    let detail = detail_of(local, &Machines::of(&cluster_of(&["mac"])));
    let title = notchling_locale::chat::delegated_claude("m***@w***.test");
    assert!(detail.contains(&title), "{detail}");
    assert!(!detail.contains("acct-1"), "{detail}");
}

#[test]
fn a_claude_code_row_without_a_machine_keeps_its_title() {
    let mut local = job(Tool::Claude, None);
    local.account = Some("me@work.test".into());
    let detail = detail_of(local, &Machines::of(&cluster_of(&["mac"])));
    let title = notchling_locale::chat::delegated_claude("me@work.test");
    assert!(detail.contains(&title), "{detail}");
    assert!(!detail.contains("mac"), "{detail}");
}
