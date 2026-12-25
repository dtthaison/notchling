use super::*;
use crate::vault_caller::Processes;
use notchling_local_api::ClientKind;
use std::path::{Path, PathBuf};

struct Tree(Vec<(u32, u32, &'static str)>);

impl Processes for Tree {
    fn parent(&self, pid: u32) -> Option<u32> {
        self.0.iter().find(|p| p.0 == pid).map(|p| p.1)
    }
    fn name(&self, pid: u32) -> Option<String> {
        self.0.iter().find(|p| p.0 == pid).map(|p| p.2.to_string())
    }
    fn cwd(&self, _pid: u32) -> Option<PathBuf> {
        None
    }
    fn resolve(&self, _path: &Path) -> Option<PathBuf> {
        None
    }
}

fn caller(tier: Tier) -> Caller {
    Caller {
        tier,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(50),
    }
}

fn who(tool: AgentTool, verified: bool) -> AgentIdentity {
    AgentIdentity {
        tool,
        verified,
        ..AgentIdentity::shell()
    }
}

fn row(id: &str, active: bool, off: bool) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.com"),
        active,
        off,
        reachable: true,
        session: Some(10.0),
        ..PoolAccount::default()
    }
}

fn shown(rows: Vec<PoolAccount>) -> Vec<PoolAccount> {
    pool(rows, &|row| !row.off, &|id| Some(format!("acct-{id}")))
}

#[test]
fn an_agent_is_told_from_the_app_and_the_users_own_terminal() {
    let agent = caller(Tier::Agent);
    let typed = |who: &AgentIdentity| asks_as_agent(&agent, Some(who), &|_| false);
    assert!(typed(&who(AgentTool::Claude, true)));
    assert!(typed(&who(AgentTool::Claude, false)));
    assert!(!typed(&who(AgentTool::Shell, false)));
    assert!(!typed(&who(AgentTool::Antigravity, false)));
    let under = |who: &AgentIdentity| asks_as_agent(&agent, Some(who), &|_| true);
    assert!(under(&who(AgentTool::Shell, false)));
    assert!(under(&who(AgentTool::Codex, false)));
    assert!(asks_as_agent(&agent, None, &|_| false));
    let app = caller(Tier::App);
    let claude = who(AgentTool::Claude, true);
    assert!(!asks_as_agent(&app, Some(&claude), &|_| true));
}

#[test]
fn a_command_under_an_agent_or_the_daemon_is_not_typed_by_the_user() {
    let tree = Tree(vec![
        (50, 40, "notchling"),
        (40, 30, "zsh"),
        (30, 1, "Terminal"),
        (51, 41, "notchling"),
        (41, 31, "codex"),
        (31, 1, "notchling"),
        (52, 9, "notchling"),
        (9, 1, "notchling"),
    ]);
    assert!(!agent_above(&tree, 50, 9));
    assert!(agent_above(&tree, 51, 9));
    assert!(agent_above(&tree, 52, 9));
}

#[test]
fn a_pool_for_an_agent_masks_the_names_and_leaves_out_what_is_off() {
    let rows = shown(vec![row("ana", true, false), row("bea", false, true)]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "acct-ana");
    assert_eq!(rows[0].label, "a***@e***.com");
    assert!(rows[0].usage_text().starts_with("a***@e***.com"));
}

#[test]
fn an_active_account_that_is_off_blocks_the_shared_login_without_a_name() {
    let rows = shown(vec![row("ana", true, true), row("bea", false, false)]);
    let stand_in = rows.iter().find(|r| r.active).unwrap();
    assert!(stand_in.unnamed() && !stand_in.reachable);
    assert_eq!(stand_in.label, "");
    assert_eq!(stand_in.session, None);
    let none = shown(vec![row("bea", false, true)]);
    assert_eq!(none.len(), 1);
    assert!(none[0].unnamed() && !none[0].active);
    assert!(shown(Vec::new()).is_empty());
}

#[test]
fn quota_replies_leave_out_the_accounts_that_are_off() {
    let hidden = vec!["acct-off".to_string()];
    let mut status = json!({"account": "acct-off", "hits": [{"model": "m"}]});
    quota(&mut status, &hidden);
    assert_eq!(status, json!({"account": UNNAMED, "hits": []}));
    let mut report =
        json!({"id": 1, "progress": {"state": "noRoom", "tried": ["acct-on", "acct-off"]}});
    quota(&mut report, &hidden);
    assert_eq!(report["progress"]["tried"], json!(["acct-on"]));
    let mut progress = json!({"state": "switched", "account": "acct-off"});
    quota(&mut progress, &hidden);
    assert_eq!(progress, json!({"state": "noRoom", "tried": []}));
    let mut on = json!({"account": "acct-on", "hits": []});
    quota(&mut on, &hidden);
    assert_eq!(on["account"], "acct-on");
}
