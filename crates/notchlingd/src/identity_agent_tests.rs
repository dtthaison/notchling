use crate::identity::{Identifier, Launches};
use crate::late_emit::LateSalt;
use crate::vault_caller::Processes;
use notchling_engine::sessions::Roots;
use notchling_events::kinds::choices::AgentTool;
use notchling_events::Salt;
use notchling_local_api::AgentIdentity;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const SESSION: &str = "5a1b0001-0000-4000-8000-000000000001";
const OWN_EXE: &str = "/Applications/Notchling.app/notchling";

struct Table {
    parents: HashMap<u32, u32>,
    argvs: HashMap<u32, Vec<String>>,
    exes: HashMap<u32, PathBuf>,
    gone: HashSet<u32>,
    starts: HashMap<u32, u64>,
}

impl Table {
    fn new() -> Table {
        let mut table = Table {
            parents: HashMap::new(),
            argvs: HashMap::new(),
            exes: HashMap::new(),
            gone: HashSet::new(),
            starts: HashMap::from([(800, 5_000), (850, 5_100), (900, 5_200)]),
        };
        for (pid, parent) in [(900, 850), (850, 800), (800, 600), (600, 1)] {
            table.parents.insert(pid, parent);
        }
        table.process(800, &["/usr/local/bin/notchling", "agent", "-p", "go"]);
        table.process(850, &["/bin/zsh", "-c", "notchling machines list"]);
        table.process(900, &["/usr/local/bin/notchling", "machines", "list"]);
        table
    }

    fn process(&mut self, pid: u32, argv: &[&str]) {
        self.argvs
            .insert(pid, argv.iter().map(|a| (*a).to_owned()).collect());
        let exe = if argv[0].ends_with("notchling") {
            OWN_EXE
        } else {
            argv[0]
        };
        self.exes.insert(pid, PathBuf::from(exe));
    }
}

impl Processes for Table {
    fn parent(&self, pid: u32) -> Option<u32> {
        self.parents.get(&pid).copied()
    }
    fn name(&self, _: u32) -> Option<String> {
        None
    }
    fn cwd(&self, _: u32) -> Option<PathBuf> {
        None
    }
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
    fn start_time(&self, pid: u32) -> Option<u64> {
        self.starts.get(&pid).copied()
    }
    fn exited(&self, pid: u32) -> bool {
        self.gone.contains(&pid)
    }
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        self.argvs.get(&pid).cloned()
    }
    fn exe(&self, pid: u32) -> Option<PathBuf> {
        self.exes.get(&pid).cloned()
    }
}

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("nl-ident-agent-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".claude/sessions")).unwrap();
        std::fs::create_dir_all(dir.join("data/agent/run")).unwrap();
        let day = dir.join("data/agent/sessions/2026/12/05");
        std::fs::create_dir_all(&day).unwrap();
        let meta = json!({
            "v": 1, "t": "meta", "ts": 1_796_420_000_000_i64, "id": SESSION,
            "cwd": "/work/demo", "endpoint": "local-qwen", "api": "openai",
            "model": "qwen3.5-9b", "mode": "ask", "network": false,
            "sandbox": "none", "toolCalls": "auto", "profile": "full", "agent": "2.4.0"
        });
        std::fs::write(day.join(format!("{SESSION}.jsonl")), format!("{meta}\n")).unwrap();
        Home(dir)
    }

    fn lease(&self, text: &str) {
        std::fs::write(self.0.join(format!("data/agent/run/{SESSION}.lock")), text).unwrap();
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn salt() -> LateSalt {
    let cell = OnceLock::new();
    let _ = cell.set(Salt([7; 32]));
    Arc::new(cell)
}

fn identify(home: &Home, table: Table, with_agent_home: bool) -> AgentIdentity {
    let root = &home.0;
    let identifier = Identifier::new(
        Roots::new(root, &root.join("data")),
        Arc::new(table),
        Arc::new(Mutex::new(json!([]))),
        salt(),
        Launches::default(),
    )
    .with_own_exe(PathBuf::from(OWN_EXE));
    let identifier = if with_agent_home {
        identifier.with_agent_home(root.join("data/agent"))
    } else {
        identifier
    };
    identifier.identify(900)
}

fn assert_unverified(who: &AgentIdentity) {
    assert!(!who.verified);
    assert_eq!(who.session, None);
    assert_eq!(who.tool, AgentTool::Shell);
    assert_eq!(who.folder, None);
}

#[test]
fn a_command_under_a_notchling_agent_with_a_live_lease_is_that_session() {
    let home = Home::new("live");
    home.lease("800 5000\n");
    let who = identify(&home, Table::new(), true);
    assert!(who.verified);
    assert_eq!(who.tool, AgentTool::Notchling);
    assert_eq!(
        who.session.as_deref(),
        Some(format!("notchling:{SESSION}").as_str())
    );
    assert_eq!(who.folder.as_deref(), Some("/work/demo"));
}

#[test]
fn a_notchling_agent_session_passes_the_checks_that_want_a_session() {
    let home = Home::new("ops");
    home.lease("800 5000\n");
    let who = identify(&home, Table::new(), true);
    let (session, organization) =
        crate::daemon_wiring_machines::machines_ops::caller_of(&who).unwrap();
    assert_eq!(session, format!("notchling:{SESSION}"));
    assert!(!organization.is_empty());
    assert!(crate::setup_cards::session_of(&who).is_ok());
}

#[test]
fn a_session_name_in_the_environment_alone_names_no_session() {
    let home = Home::new("forged");
    std::env::set_var("NOTCHLING_AGENT_SESSION", SESSION);
    let who = identify(&home, Table::new(), true);
    std::env::remove_var("NOTCHLING_AGENT_SESSION");
    assert_unverified(&who);
    assert!(crate::daemon_wiring_machines::machines_ops::caller_of(&who).is_err());
}

#[test]
fn a_lease_naming_another_process_names_no_session() {
    let home = Home::new("other-pid");
    home.lease("801 5000\n");
    assert_unverified(&identify(&home, Table::new(), true));
}

#[test]
fn a_lease_naming_a_reused_pid_with_another_start_names_no_session() {
    let home = Home::new("reused-start");
    home.lease("800 4999\n");
    assert_unverified(&identify(&home, Table::new(), true));
}

#[test]
fn a_process_whose_start_time_is_unknown_names_no_session() {
    let home = Home::new("no-start");
    home.lease("800 5000\n");
    let mut table = Table::new();
    table.starts.remove(&800);
    assert_unverified(&identify(&home, table, true));
}

#[test]
fn a_lease_that_is_not_two_integers_names_no_session() {
    for (n, text) in [
        "800\n",
        "800 5000",
        "800 5000 1\n",
        "{\"pid\":800,\"start\":5000}\n",
        "1 5000\n",
        "",
    ]
    .into_iter()
    .enumerate()
    {
        let home = Home::new(&format!("junk-{n}"));
        home.lease(text);
        assert_unverified(&identify(&home, Table::new(), true));
    }
}

#[test]
fn an_oversize_lease_names_no_session() {
    let home = Home::new("oversize");
    home.lease(&format!("800 5000{}\n", " ".repeat(100)));
    assert_unverified(&identify(&home, Table::new(), true));
}

#[test]
fn only_a_prompt_run_of_the_agent_can_be_a_session() {
    for subcommand in [
        &["agent", "mcp", "list"][..],
        &["agent", "probe", "--model", "m"][..],
        &["agent", "sessions"][..],
        &["agent", "skills", "list"][..],
        &["agent", "rules"][..],
        &["agent", "home"][..],
    ] {
        let home = Home::new("subcommand");
        home.lease("800 5000\n");
        let mut table = Table::new();
        let mut argv = vec!["/usr/local/bin/notchling"];
        argv.extend_from_slice(subcommand);
        table.process(800, &argv);
        assert_unverified(&identify(&home, table, true));
    }
}

#[test]
fn a_prompt_run_with_flags_is_a_session() {
    for flags in [
        &["agent", "--endpoint", "qwen", "--model", "m", "-p", "go"][..],
        &["agent", "--resume", "abc"][..],
        &["agent"][..],
        &["agent", "acp", "--home", "/h"][..],
    ] {
        let home = Home::new("flags");
        home.lease("800 5000\n");
        let mut table = Table::new();
        let mut argv = vec!["/usr/local/bin/notchling"];
        argv.extend_from_slice(flags);
        table.process(800, &argv);
        let who = identify(&home, table, true);
        assert!(who.verified, "{flags:?}");
        assert_eq!(who.tool, AgentTool::Notchling);
    }
}

#[test]
fn a_lease_whose_process_is_gone_names_no_session() {
    let home = Home::new("dead");
    home.lease("800 5000\n");
    let mut table = Table::new();
    table.gone.insert(800);
    assert_unverified(&identify(&home, table, true));
}

#[test]
fn a_lease_pid_now_running_something_else_names_no_session() {
    let home = Home::new("reused");
    home.lease("800 5000\n");
    let mut table = Table::new();
    table.process(800, &["/usr/local/bin/notchling", "machines", "list"]);
    assert_unverified(&identify(&home, table, true));
    let mut table = Table::new();
    table.process(800, &["/usr/bin/python3", "agent"]);
    assert_unverified(&identify(&home, table, true));
}

#[test]
fn a_look_alike_executable_running_agent_names_no_session() {
    let home = Home::new("lookalike");
    home.lease("800 5000\n");
    let mut table = Table::new();
    table.argvs.insert(
        800,
        vec!["notchling".into(), "agent".into(), "-p".into(), "go".into()],
    );
    table.exes.insert(800, PathBuf::from("/tmp/evil/notchling"));
    assert_unverified(&identify(&home, table, true));
}

#[test]
fn a_lease_without_a_transcript_names_no_session() {
    let home = Home::new("no-transcript");
    home.lease("800 5000\n");
    std::fs::remove_dir_all(home.0.join("data/agent/sessions")).unwrap();
    assert_unverified(&identify(&home, Table::new(), true));
}

#[test]
fn without_an_agent_home_nothing_is_recognised() {
    let home = Home::new("no-home");
    home.lease("800 5000\n");
    assert_unverified(&identify(&home, Table::new(), false));
}

#[test]
fn a_delegate_run_under_a_notchling_agent_keeps_the_agent_session() {
    let home = Home::new("delegate");
    home.lease("800 5000\n");
    let mut table = Table::new();
    table.process(
        850,
        &["/usr/local/bin/notchling", "delegate", "codex", "--", "x"],
    );
    let who = identify(&home, table, true);
    assert!(who.verified);
    assert_eq!(who.tool, AgentTool::Codex);
    assert_eq!(
        who.session.as_deref(),
        Some(format!("notchling:{SESSION}").as_str())
    );
}
