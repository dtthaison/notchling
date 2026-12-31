use crate::caller_session::{calling_in, CallerRoots, DelegateProbe};
use crate::vault_caller::Processes;
use notchling_engine::contract::caller;
use notchling_engine::sessions::fresh::Process;
use notchling_engine::sessions::Roots;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const CALLER_PID: u32 = 900;
const CLAUDE_ID: &str = "claude-one";
const CLAUDE_TWO: &str = "claude-two";
const CODEX_ID: &str = "codex-one";
const AGY_A: &str = "agy-outer";
const AGY_B: &str = "agy-inner";
const AGENT_ID: &str = "agent-one";
const BEGAN: &str = "Tue Nov 03 08:00:00 2026";
const BEGAN_MS: i64 = 1_793_692_800_000;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Scratch {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "notchlingd-review-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

#[derive(Default)]
struct Counts {
    name: HashMap<u32, usize>,
    exe: HashMap<u32, usize>,
    argv: HashMap<u32, usize>,
    open_files: HashMap<u32, usize>,
}

#[derive(Default)]
struct FakeProcs {
    parents: HashMap<u32, u32>,
    names: HashMap<u32, String>,
    exes: HashMap<u32, PathBuf>,
    argvs: HashMap<u32, Vec<String>>,
    files: HashMap<u32, Option<Vec<PathBuf>>>,
    envs: HashMap<(u32, String), String>,
    processes: HashMap<u32, Process>,
    counts: Mutex<Counts>,
}

impl Processes for FakeProcs {
    fn parent(&self, pid: u32) -> Option<u32> {
        self.parents.get(&pid).copied()
    }
    fn name(&self, pid: u32) -> Option<String> {
        *self.counts.lock().unwrap().name.entry(pid).or_insert(0) += 1;
        self.names.get(&pid).cloned()
    }
    fn cwd(&self, _pid: u32) -> Option<PathBuf> {
        None
    }
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
    fn exe(&self, pid: u32) -> Option<PathBuf> {
        *self.counts.lock().unwrap().exe.entry(pid).or_insert(0) += 1;
        self.exes.get(&pid).cloned()
    }
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        *self.counts.lock().unwrap().argv.entry(pid).or_insert(0) += 1;
        self.argvs.get(&pid).cloned()
    }
    fn open_files(&self, pid: u32) -> Option<Vec<PathBuf>> {
        *self
            .counts
            .lock()
            .unwrap()
            .open_files
            .entry(pid)
            .or_insert(0) += 1;
        self.files.get(&pid).cloned().flatten()
    }
    fn env_var(&self, pid: u32, name: &str) -> Option<String> {
        self.envs.get(&(pid, name.to_owned())).cloned()
    }
    fn process_info(&self, pid: u32) -> Process {
        self.processes.get(&pid).copied().unwrap_or(Process::Ours {
            started_ms: None,
            ticks: None,
        })
    }
}

struct Fixture {
    _scratch: Scratch,
    root: PathBuf,
    claude_dir: PathBuf,
    lanes_file: PathBuf,
    codex_sessions: PathBuf,
    agy_root: PathBuf,
    agent_home: PathBuf,
    work_dir: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Fixture {
        let s = scratch(tag);
        let root = s.0.clone();
        let claude_dir = root.join(".claude");
        let codex_sessions = root.join(".codex/sessions");
        let agy_root = root.join(".gemini/antigravity-cli");
        let agent_home = root.join("agent");
        let work_dir = root.join("work/repo");
        let lanes_file = root.join("lanes.json");

        std::fs::create_dir_all(claude_dir.join("sessions")).unwrap();
        std::fs::create_dir_all(codex_sessions.join("2026/12/29")).unwrap();
        std::fs::create_dir_all(agy_root.join("conversations")).unwrap();
        std::fs::create_dir_all(agy_root.join("brain")).unwrap();
        std::fs::create_dir_all(agent_home.join("sessions/2026/12/29")).unwrap();
        std::fs::create_dir_all(&work_dir).unwrap();
        std::fs::write(&lanes_file, "[]").unwrap();

        for id in [AGY_A, AGY_B] {
            std::fs::create_dir_all(agy_root.join("brain").join(id)).unwrap();
            std::fs::write(agy_root.join("conversations").join(format!("{id}.pb")), "").unwrap();
        }
        let project = work_dir.to_string_lossy().replace('/', "-");
        let project_dir = claude_dir.join("projects").join(project);
        std::fs::create_dir_all(&project_dir).unwrap();
        std::fs::write(project_dir.join(format!("{CLAUDE_ID}.jsonl")), "").unwrap();
        std::fs::write(
            codex_sessions
                .join("2026/12/29")
                .join(format!("rollout-2026-12-29T10-00-00-{CODEX_ID}.jsonl")),
            "",
        )
        .unwrap();

        Fixture {
            _scratch: s,
            root,
            claude_dir,
            lanes_file,
            codex_sessions,
            agy_root,
            agent_home,
            work_dir,
        }
    }

    fn write_claude_session(&self, dir: &Path, pid: u32, id: &str, started: Option<(&str, i64)>) {
        let cwd = self.work_dir.to_string_lossy();
        std::fs::create_dir_all(dir.join("sessions")).unwrap();
        let body = match started {
            Some((proc_start, started_at)) => serde_json::json!({
                "pid": pid,
                "sessionId": id,
                "cwd": cwd,
                "procStart": proc_start,
                "startedAt": started_at,
            }),
            None => serde_json::json!({
                "pid": pid,
                "sessionId": id,
                "cwd": cwd,
            }),
        };
        std::fs::write(
            dir.join("sessions").join(format!("{pid}.json")),
            serde_json::to_vec(&body).unwrap(),
        )
        .unwrap();
    }

    fn agy_pb(&self, id: &str) -> PathBuf {
        self.agy_root.join("conversations").join(format!("{id}.pb"))
    }

    fn run(
        &self,
        procs: &FakeProcs,
        pairs: &[(&str, &str)],
        agy_pids: Option<Vec<u32>>,
        live_claude: &[u32],
    ) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let env = |name: &str| map.get(name).cloned();
        let claude = Roots {
            main_dir: self.claude_dir.clone(),
            lanes_file: self.lanes_file.clone(),
        };
        let roots = CallerRoots {
            claude: &claude,
            codex_home: self.codex_sessions.parent(),
            agy_root: Some(&self.agy_root),
            agent_home: Some(&self.agent_home),
        };
        calling_in(
            &roots,
            &DelegateProbe {
                pid: CALLER_PID,
                procs,
                env: &env,
                cwd: Some(&self.work_dir),
                agy_pids: &|| agy_pids.clone(),
                live_claude: &|pid| live_claude.contains(&pid),
            },
        )
        .map(|hit| hit.session)
    }
}

#[test]
fn orphan_with_outer_variable_is_refused_when_live_agy_holds_the_same_pair() {
    let f = Fixture::new("orphan-agy-env");
    f.write_claude_session(&f.claude_dir, 222, CLAUDE_ID, None);

    for (var, id) in [(caller::CLAUDE, CLAUDE_ID), (caller::CODEX, CODEX_ID)] {
        let mut orphan = FakeProcs::default();
        orphan.parents.insert(CALLER_PID, 1);
        orphan.envs.insert((777, var.into()), id.into());
        assert_eq!(
            f.run(&orphan, &[(var, id)], Some(vec![777]), &[222]),
            None,
            "orphan pid 1 with {var}"
        );

        let mut unreadable = FakeProcs::default();
        unreadable.envs.insert((777, var.into()), id.into());
        assert_eq!(
            f.run(&unreadable, &[(var, id)], Some(vec![777]), &[222]),
            None,
            "unreadable tree with {var}"
        );
    }

    let mut unrelated = FakeProcs::default();
    unrelated.parents.insert(CALLER_PID, 1);
    unrelated
        .envs
        .insert((777, caller::CLAUDE.into()), CLAUDE_TWO.into());
    assert_eq!(
        f.run(
            &unrelated,
            &[(caller::CLAUDE, CLAUDE_ID)],
            Some(vec![777]),
            &[222]
        )
        .as_deref(),
        Some(CLAUDE_ID)
    );

    let mut own_agy = FakeProcs::default();
    own_agy.parents.insert(CALLER_PID, 1);
    own_agy
        .envs
        .insert((777, caller::NOTCHLING.into()), AGY_A.into());
    assert_eq!(
        f.run(
            &own_agy,
            &[(caller::NOTCHLING, AGY_A)],
            Some(vec![777]),
            &[222]
        )
        .as_deref(),
        Some(AGY_A)
    );

    own_agy
        .envs
        .insert((778, caller::NOTCHLING.into()), AGY_A.into());
    assert_eq!(
        f.run(
            &own_agy,
            &[(caller::NOTCHLING, AGY_A)],
            Some(vec![777, 778]),
            &[222]
        ),
        None,
        "a second agy inherited the variable"
    );
}

#[test]
fn nested_agy_prefers_its_own_open_file_and_refuses_inherited_variable() {
    let f = Fixture::new("nested-agy");
    let mut procs = FakeProcs::default();
    procs.parents.insert(CALLER_PID, 300);
    procs.parents.insert(300, 200);
    procs.parents.insert(200, 1);
    procs.names.insert(200, "agy".into());
    procs.names.insert(300, "agy".into());
    procs.files.insert(200, Some(vec![f.agy_pb(AGY_A)]));
    procs.files.insert(300, Some(vec![f.agy_pb(AGY_B)]));

    assert_eq!(
        f.run(
            &procs,
            &[(caller::NOTCHLING, AGY_A)],
            Some(vec![200, 300]),
            &[]
        )
        .as_deref(),
        Some(AGY_B)
    );

    procs.files.insert(300, Some(vec![]));
    assert_eq!(
        f.run(
            &procs,
            &[(caller::NOTCHLING, AGY_A)],
            Some(vec![200, 300]),
            &[]
        ),
        None
    );

    procs
        .files
        .insert(300, Some(vec![f.agy_pb(AGY_A), f.agy_pb(AGY_B)]));
    assert_eq!(
        f.run(
            &procs,
            &[(caller::NOTCHLING, AGY_A)],
            Some(vec![200, 300]),
            &[]
        ),
        None
    );

    let mut under_claude = FakeProcs::default();
    under_claude.parents.insert(CALLER_PID, 300);
    under_claude.parents.insert(300, 200);
    under_claude.parents.insert(200, 1);
    under_claude.names.insert(200, "claude".into());
    under_claude.names.insert(300, "agy".into());
    under_claude.files.insert(300, Some(vec![]));
    assert_eq!(
        f.run(
            &under_claude,
            &[(caller::NOTCHLING, AGY_B)],
            Some(vec![300]),
            &[]
        )
        .as_deref(),
        Some(AGY_B)
    );
}

#[test]
fn matched_tool_accepts_well_formed_variable_without_a_file_and_orphan_checks_config_dir() {
    let f = Fixture::new("no-file");
    let unlisted = f.root.join("custom-claude");
    f.write_claude_session(&unlisted, 444, "unlisted-sess", None);

    let mut claude_proc = FakeProcs::default();
    claude_proc.parents.insert(CALLER_PID, 300);
    claude_proc.parents.insert(300, 1);
    claude_proc.names.insert(300, "claude".into());
    assert_eq!(
        f.run(
            &claude_proc,
            &[
                (caller::CLAUDE, "unlisted-sess"),
                ("CLAUDE_CONFIG_DIR", &unlisted.to_string_lossy()),
            ],
            Some(vec![]),
            &[],
        )
        .as_deref(),
        Some("unlisted-sess")
    );
    assert_eq!(
        f.run(
            &claude_proc,
            &[(caller::CLAUDE, "../escape")],
            Some(vec![]),
            &[],
        ),
        None
    );

    let mut codex_proc = FakeProcs::default();
    codex_proc.parents.insert(CALLER_PID, 300);
    codex_proc.parents.insert(300, 1);
    codex_proc.names.insert(300, "codex".into());
    assert_eq!(
        f.run(
            &codex_proc,
            &[(caller::CODEX, "thread-without-rollout")],
            Some(vec![]),
            &[],
        )
        .as_deref(),
        Some("thread-without-rollout")
    );

    let mut orphan = FakeProcs::default();
    orphan.parents.insert(CALLER_PID, 1);
    assert_eq!(
        f.run(
            &orphan,
            &[
                (caller::CLAUDE, "unlisted-sess"),
                ("CLAUDE_CONFIG_DIR", &unlisted.to_string_lossy()),
            ],
            Some(vec![]),
            &[444],
        )
        .as_deref(),
        Some("unlisted-sess")
    );
    assert_eq!(
        f.run(
            &orphan,
            &[
                (caller::CLAUDE, "really-missing"),
                ("CLAUDE_CONFIG_DIR", &unlisted.to_string_lossy()),
            ],
            Some(vec![]),
            &[444],
        ),
        None
    );
}

#[test]
fn notchling_agent_from_another_binary_stops_the_walk() {
    let f = Fixture::new("other-notchling");
    let mut procs = FakeProcs::default();
    procs.parents.insert(CALLER_PID, 400);
    procs.parents.insert(400, 300);
    procs.parents.insert(300, 1);
    procs.names.insert(400, "notchling".into());
    procs.exes.insert(400, f.root.join("dev/notchling"));
    procs.argvs.insert(
        400,
        vec![
            "notchling".into(),
            "agent".into(),
            "-p".into(),
            "work".into(),
        ],
    );
    procs.names.insert(300, "claude".into());

    assert_eq!(
        f.run(
            &procs,
            &[
                (caller::CLAUDE, CLAUDE_ID),
                (caller::NOTCHLING_AGENT, AGENT_ID),
            ],
            Some(vec![]),
            &[],
        )
        .as_deref(),
        Some(AGENT_ID)
    );
    assert_eq!(
        f.run(&procs, &[(caller::CLAUDE, CLAUDE_ID)], Some(vec![]), &[]),
        None
    );
}

#[test]
fn reused_pid_with_stale_claude_session_file_is_ignored() {
    let f = Fixture::new("stale-start");
    f.write_claude_session(
        &f.claude_dir,
        300,
        CLAUDE_ID,
        Some((BEGAN, BEGAN_MS + 1_600)),
    );

    let mut procs = FakeProcs::default();
    procs.parents.insert(CALLER_PID, 300);
    procs.parents.insert(300, 200);
    procs.parents.insert(200, 1);
    procs.names.insert(300, "zsh".into());
    procs.names.insert(200, "codex".into());
    procs.processes.insert(
        300,
        Process::Ours {
            started_ms: Some(BEGAN_MS + 3_600_000),
            ticks: None,
        },
    );
    assert_eq!(
        f.run(&procs, &[(caller::CODEX, CODEX_ID)], Some(vec![]), &[])
            .as_deref(),
        Some(CODEX_ID)
    );

    procs.parents.insert(300, 1);
    procs.names.insert(300, "claude".into());
    assert_eq!(f.run(&procs, &[], Some(vec![]), &[]), None);

    procs.processes.insert(
        300,
        Process::Ours {
            started_ms: Some(BEGAN_MS + 500),
            ticks: None,
        },
    );
    assert_eq!(
        f.run(&procs, &[], Some(vec![]), &[]).as_deref(),
        Some(CLAUDE_ID)
    );
}

#[test]
fn claude_without_its_name_and_matched_by_session_file_work() {
    let f = Fixture::new("claude-names");

    let mut versioned = FakeProcs::default();
    versioned.parents.insert(CALLER_PID, 300);
    versioned.parents.insert(300, 1);
    versioned.names.insert(300, "2.1.329".into());
    versioned
        .exes
        .insert(300, f.root.join(".local/share/claude/versions/2.1.329"));
    assert_eq!(
        f.run(
            &versioned,
            &[(caller::CLAUDE, "no-file-of-its-own")],
            Some(vec![]),
            &[]
        )
        .as_deref(),
        Some("no-file-of-its-own")
    );

    let mut node_in_install = FakeProcs::default();
    node_in_install.parents.insert(CALLER_PID, 300);
    node_in_install.parents.insert(300, 1);
    node_in_install.names.insert(300, "node".into());
    node_in_install
        .exes
        .insert(300, f.root.join(".claude/local/node"));
    assert_eq!(
        f.run(
            &node_in_install,
            &[(caller::CLAUDE, "no-file-of-its-own")],
            Some(vec![]),
            &[],
        )
        .as_deref(),
        Some("no-file-of-its-own")
    );

    f.write_claude_session(
        &f.claude_dir,
        301,
        CLAUDE_ID,
        Some((BEGAN, BEGAN_MS + 1_600)),
    );
    let mut by_file = FakeProcs::default();
    by_file.parents.insert(CALLER_PID, 301);
    by_file.parents.insert(301, 1);
    by_file.names.insert(301, "wrapper".into());
    by_file.processes.insert(
        301,
        Process::Ours {
            started_ms: Some(BEGAN_MS + 500),
            ticks: None,
        },
    );
    assert_eq!(
        f.run(&by_file, &[], Some(vec![]), &[]).as_deref(),
        Some(CLAUDE_ID)
    );
}

#[test]
fn process_facts_are_read_once_per_ancestor_and_open_files_only_for_agy() {
    let f = Fixture::new("once");
    let mut procs = FakeProcs::default();
    procs.parents.insert(CALLER_PID, 500);
    procs.parents.insert(500, 300);
    procs.parents.insert(300, 1);
    procs.names.insert(500, "zsh".into());
    procs.names.insert(300, "claude".into());

    assert_eq!(f.run(&procs, &[], Some(vec![]), &[]), None);
    let counts = procs.counts.lock().unwrap();
    for pid in [500, 300] {
        assert_eq!(counts.name.get(&pid).copied().unwrap_or(0), 1, "name {pid}");
        assert_eq!(counts.exe.get(&pid).copied().unwrap_or(0), 1, "exe {pid}");
        assert_eq!(counts.argv.get(&pid).copied().unwrap_or(0), 1, "argv {pid}");
        assert_eq!(
            counts.open_files.get(&pid).copied().unwrap_or(0),
            0,
            "open_files {pid}"
        );
    }
    drop(counts);

    let mut agy = FakeProcs::default();
    agy.parents.insert(CALLER_PID, 300);
    agy.parents.insert(300, 1);
    agy.names.insert(300, "agy".into());
    agy.files.insert(300, Some(vec![f.agy_pb(AGY_A)]));
    assert_eq!(
        f.run(&agy, &[], Some(vec![300]), &[]).as_deref(),
        Some(AGY_A)
    );
    assert_eq!(
        agy.counts
            .lock()
            .unwrap()
            .open_files
            .get(&300)
            .copied()
            .unwrap_or(0),
        1
    );
}
