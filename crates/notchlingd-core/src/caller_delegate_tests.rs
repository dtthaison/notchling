use crate::caller_session::{calling_in, CallerRoots, DelegateProbe};
use crate::vault_caller::Processes;
use notchling_engine::contract::{caller, Tool};
use notchling_engine::sessions::Roots;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const CLAUDE_ID: &str = "claude-one";
const CLAUDE_TWO: &str = "claude-two";
const CODEX_ID: &str = "codex-one";
const CODEX_TWO: &str = "codex-two";
const AGY_ID: &str = "agy-one";
const AGY_TWO: &str = "agy-two";
const AGENT_ID: &str = "agent-one";
const AGENT_TWO: &str = "agent-two";
const CALLER_PID: u32 = 900;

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
        "notchlingd-delegate-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    Scratch(dir)
}

#[derive(Default)]
struct FakeProcs {
    parents: HashMap<u32, u32>,
    names: HashMap<u32, String>,
    exes: HashMap<u32, PathBuf>,
    argvs: HashMap<u32, Vec<String>>,
    files: HashMap<u32, Option<Vec<PathBuf>>>,
}

impl Processes for FakeProcs {
    fn parent(&self, pid: u32) -> Option<u32> {
        self.parents.get(&pid).copied()
    }
    fn name(&self, pid: u32) -> Option<String> {
        self.names.get(&pid).cloned()
    }
    fn cwd(&self, _pid: u32) -> Option<PathBuf> {
        None
    }
    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        Some(path.to_path_buf())
    }
    fn exe(&self, pid: u32) -> Option<PathBuf> {
        self.exes.get(&pid).cloned()
    }
    fn argv(&self, pid: u32) -> Option<Vec<String>> {
        self.argvs.get(&pid).cloned()
    }
    fn open_files(&self, pid: u32) -> Option<Vec<PathBuf>> {
        self.files.get(&pid).cloned().flatten()
    }
}

struct Fixture {
    _scratch: Scratch,
    claude_dir: PathBuf,
    lanes_file: PathBuf,
    codex_sessions: PathBuf,
    agy_root: PathBuf,
    agent_home: PathBuf,
    own_exe: PathBuf,
    work_dir: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Fixture {
        let s = scratch(tag);
        let root = &s.0;
        let claude_dir = root.join(".claude");
        let codex_sessions = root.join(".codex/sessions");
        let agy_root = root.join(".gemini/antigravity-cli");
        let agent_home = root.join("agent");
        let own_exe = root.join("bin/notchling");
        let work_dir = root.join("work/repo");
        let lanes_file = root.join("lanes.json");

        std::fs::create_dir_all(claude_dir.join("sessions")).unwrap();
        std::fs::create_dir_all(codex_sessions.join("2026/12/29")).unwrap();
        std::fs::create_dir_all(agy_root.join("conversations")).unwrap();
        std::fs::create_dir_all(agy_root.join("brain")).unwrap();
        std::fs::create_dir_all(agent_home.join("sessions/2026/12/29")).unwrap();
        std::fs::create_dir_all(&work_dir).unwrap();
        std::fs::write(&lanes_file, "[]").unwrap();

        for id in [CODEX_ID, CODEX_TWO] {
            std::fs::write(
                codex_sessions
                    .join("2026/12/29")
                    .join(format!("rollout-2026-12-29T10-00-00-{id}.jsonl")),
                "",
            )
            .unwrap();
        }
        for id in [AGY_ID, AGY_TWO] {
            std::fs::create_dir_all(agy_root.join("brain").join(id)).unwrap();
            std::fs::write(agy_root.join("conversations").join(format!("{id}.pb")), "").unwrap();
        }
        for id in [AGENT_ID, AGENT_TWO] {
            std::fs::write(
                agent_home
                    .join("sessions/2026/12/29")
                    .join(format!("{id}.jsonl")),
                "",
            )
            .unwrap();
        }
        let project = work_dir.to_string_lossy().replace('/', "-");
        let project_dir = claude_dir.join("projects").join(project);
        std::fs::create_dir_all(&project_dir).unwrap();
        for id in [CLAUDE_ID, CLAUDE_TWO] {
            std::fs::write(project_dir.join(format!("{id}.jsonl")), "").unwrap();
        }

        Fixture {
            _scratch: s,
            claude_dir,
            lanes_file,
            codex_sessions,
            agy_root,
            agent_home,
            own_exe,
            work_dir,
        }
    }

    fn claude_roots(&self) -> Roots {
        Roots {
            main_dir: self.claude_dir.clone(),
            lanes_file: self.lanes_file.clone(),
        }
    }

    fn caller_roots<'a>(&'a self, claude: &'a Roots) -> CallerRoots<'a> {
        CallerRoots {
            claude,
            codex_home: self.codex_sessions.parent(),
            agy_root: Some(&self.agy_root),
            agent_home: Some(&self.agent_home),
        }
    }

    fn write_claude_session(&self, pid: u32, id: &str) {
        let cwd = self.work_dir.to_string_lossy();
        std::fs::write(
            self.claude_dir.join("sessions").join(format!("{pid}.json")),
            serde_json::json!({"sessionId": id, "cwd": cwd}).to_string(),
        )
        .unwrap();
    }

    fn place_tool(&self, procs: &mut FakeProcs, pid: u32, tool: Tool, agy_open: &[&str]) {
        match tool {
            Tool::Claude => {
                procs.names.insert(pid, "claude".into());
            }
            Tool::Codex => {
                procs.names.insert(pid, "codex".into());
            }
            Tool::Antigravity => {
                procs.names.insert(pid, "agy".into());
                let files: Vec<PathBuf> = agy_open
                    .iter()
                    .map(|id| self.agy_root.join("conversations").join(format!("{id}.pb")))
                    .collect();
                procs.files.insert(pid, Some(files));
            }
            Tool::Notchling => {
                procs.names.insert(pid, "notchling".into());
                procs.exes.insert(pid, self.own_exe.clone());
                procs.argvs.insert(
                    pid,
                    vec![
                        "notchling".into(),
                        "agent".into(),
                        "-p".into(),
                        "work".into(),
                    ],
                );
            }
        }
    }

    fn run(
        &self,
        procs: &FakeProcs,
        pairs: &[(&str, &str)],
        agy_alive: bool,
        live_claude: &[u32],
    ) -> Option<String> {
        self.caller(procs, pairs, agy_alive, live_claude)
            .map(|hit| hit.session)
    }

    fn caller(
        &self,
        procs: &FakeProcs,
        pairs: &[(&str, &str)],
        agy_alive: bool,
        live_claude: &[u32],
    ) -> Option<caller::Caller> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let env = |name: &str| map.get(name).cloned();
        let claude = self.claude_roots();
        let roots = self.caller_roots(&claude);
        let agy_pids = || Some(if agy_alive { vec![777] } else { Vec::new() });
        calling_in(
            &roots,
            &DelegateProbe {
                pid: CALLER_PID,
                procs,
                env: &env,
                cwd: Some(&self.work_dir),
                agy_pids: &agy_pids,
                live_claude: &|pid| live_claude.contains(&pid),
            },
        )
    }
}

fn id_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => CLAUDE_ID,
        Tool::Codex => CODEX_ID,
        Tool::Antigravity => AGY_ID,
        Tool::Notchling => AGENT_ID,
    }
}

fn outer_id_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => CLAUDE_TWO,
        Tool::Codex => CODEX_TWO,
        Tool::Antigravity => AGY_TWO,
        Tool::Notchling => AGENT_TWO,
    }
}

fn var_of(tool: Tool) -> &'static str {
    caller::variable(tool).unwrap()
}

#[test]
fn table_each_tool_alone_with_and_without_its_variable() {
    let f = Fixture::new("alone");
    let cases = [
        (Tool::Claude, true, true, Some(CLAUDE_ID)),
        (Tool::Claude, false, true, Some(CLAUDE_ID)),
        (Tool::Claude, false, false, None),
        (Tool::Codex, true, false, Some(CODEX_ID)),
        (Tool::Codex, false, false, None),
        (Tool::Antigravity, true, false, Some(AGY_ID)),
        (Tool::Antigravity, false, true, Some(AGY_ID)),
        (Tool::Antigravity, false, false, None),
        (Tool::Notchling, true, false, Some(AGENT_ID)),
        (Tool::Notchling, false, false, None),
    ];
    for (tool, with_var, with_fallback, expected) in cases {
        let mut procs = FakeProcs::default();
        procs.parents.insert(CALLER_PID, 500);
        procs.parents.insert(500, 300);
        procs.parents.insert(300, 1);
        let open = if tool == Tool::Antigravity && with_fallback {
            &[AGY_ID][..]
        } else {
            &[]
        };
        if tool == Tool::Claude {
            let _ = std::fs::remove_file(f.claude_dir.join("sessions/300.json"));
            if with_fallback {
                f.write_claude_session(300, CLAUDE_ID);
            }
        }
        f.place_tool(&mut procs, 300, tool, open);
        let env: Vec<(&str, &str)> = if with_var {
            vec![(var_of(tool), id_of(tool))]
        } else {
            vec![]
        };
        let got = f.run(&procs, &env, tool == Tool::Antigravity, &[]);
        assert_eq!(
            got.as_deref(),
            expected,
            "tool={tool:?} var={with_var} fallback={with_fallback}"
        );
        let caller = f.caller(&procs, &env, tool == Tool::Antigravity, &[]);
        assert_eq!(caller.map(|hit| hit.tool), expected.map(|_| tool));
    }
}

#[test]
fn table_all_twelve_nested_pairs_pick_the_inner_tool_and_never_climb() {
    let f = Fixture::new("pairs");
    for outer in Tool::PROVIDERS {
        for inner in Tool::PROVIDERS {
            if outer == inner {
                continue;
            }
            let _ = std::fs::remove_file(f.claude_dir.join("sessions/200.json"));
            let _ = std::fs::remove_file(f.claude_dir.join("sessions/300.json"));
            let mut procs = FakeProcs::default();
            procs.parents.insert(CALLER_PID, 500);
            procs.parents.insert(500, 300);
            procs.parents.insert(300, 200);
            procs.parents.insert(200, 1);
            f.place_tool(&mut procs, 200, outer, &[outer_id_of(outer)]);
            f.place_tool(&mut procs, 300, inner, &[]);

            let both = [
                (var_of(outer), outer_id_of(outer)),
                (var_of(inner), id_of(inner)),
            ];
            let got = f.run(&procs, &both, false, &[]);
            assert_eq!(
                got.as_deref(),
                Some(id_of(inner)),
                "outer={outer:?} inner={inner:?} (both vars)"
            );

            let outer_only = [(var_of(outer), outer_id_of(outer))];
            let got_no_inner = f.run(&procs, &outer_only, false, &[]);
            assert_eq!(
                got_no_inner, None,
                "outer={outer:?} inner={inner:?} (outer var only, no inner fallback)"
            );

            if inner == Tool::Claude {
                f.write_claude_session(300, CLAUDE_ID);
                assert_eq!(
                    f.run(&procs, &outer_only, false, &[]).as_deref(),
                    Some(CLAUDE_ID),
                    "outer={outer:?} inner=Claude fallback"
                );
            }
            if inner == Tool::Antigravity {
                f.place_tool(&mut procs, 300, inner, &[AGY_ID]);
                assert_eq!(
                    f.run(&procs, &outer_only, true, &[]).as_deref(),
                    Some(AGY_ID),
                    "outer={outer:?} inner=Antigravity single open fallback"
                );
                f.place_tool(&mut procs, 300, inner, &[AGY_ID, AGY_TWO]);
                assert_eq!(
                    f.run(&procs, &outer_only, true, &[]),
                    None,
                    "outer={outer:?} inner=Antigravity two open refuses to climb"
                );
            }
        }
    }
}

#[test]
fn three_deep_stops_at_the_innermost_tool() {
    let f = Fixture::new("three-deep");
    let mut procs = FakeProcs::default();
    procs.parents.insert(CALLER_PID, 600);
    procs.parents.insert(600, 400);
    procs.parents.insert(400, 300);
    procs.parents.insert(300, 200);
    procs.parents.insert(200, 1);
    f.place_tool(&mut procs, 200, Tool::Claude, &[]);
    f.place_tool(&mut procs, 300, Tool::Codex, &[]);
    f.place_tool(&mut procs, 400, Tool::Antigravity, &[AGY_ID]);

    let all = [
        (var_of(Tool::Claude), CLAUDE_ID),
        (var_of(Tool::Codex), CODEX_ID),
        (var_of(Tool::Antigravity), AGY_ID),
    ];
    assert_eq!(f.run(&procs, &all, true, &[]).as_deref(), Some(AGY_ID));
    assert_eq!(
        f.run(
            &procs,
            &[
                (var_of(Tool::Claude), CLAUDE_ID),
                (var_of(Tool::Codex), CODEX_ID),
            ],
            true,
            &[],
        )
        .as_deref(),
        Some(AGY_ID)
    );
    procs.files.insert(
        400,
        Some(vec![
            f.agy_root
                .join("conversations")
                .join(format!("{AGY_ID}.pb")),
            f.agy_root
                .join("conversations")
                .join(format!("{AGY_TWO}.pb")),
        ]),
    );
    assert_eq!(
        f.run(
            &procs,
            &[
                (var_of(Tool::Claude), CLAUDE_ID),
                (var_of(Tool::Codex), CODEX_ID),
            ],
            true,
            &[],
        ),
        None
    );

    let mut procs2 = FakeProcs::default();
    procs2.parents.insert(CALLER_PID, 400);
    procs2.parents.insert(400, 300);
    procs2.parents.insert(300, 200);
    procs2.parents.insert(200, 1);
    f.place_tool(&mut procs2, 200, Tool::Antigravity, &[AGY_ID]);
    f.place_tool(&mut procs2, 300, Tool::Claude, &[]);
    f.place_tool(&mut procs2, 400, Tool::Notchling, &[]);
    let all2 = [
        (var_of(Tool::Antigravity), AGY_ID),
        (var_of(Tool::Claude), CLAUDE_ID),
        (var_of(Tool::Notchling), AGENT_ID),
    ];
    assert_eq!(f.run(&procs2, &all2, true, &[]).as_deref(), Some(AGENT_ID));
    assert_eq!(
        f.run(
            &procs2,
            &[
                (var_of(Tool::Antigravity), AGY_ID),
                (var_of(Tool::Claude), CLAUDE_ID),
            ],
            true,
            &[],
        ),
        None
    );
}

#[test]
fn orphan_and_unreadable_process_list_follow_the_rule() {
    let f = Fixture::new("orphan");
    f.write_claude_session(222, CLAUDE_ID);

    let mut orphan = FakeProcs::default();
    orphan.parents.insert(CALLER_PID, 1);

    for tool in Tool::PROVIDERS {
        assert_eq!(
            f.run(&orphan, &[(var_of(tool), id_of(tool))], false, &[222])
                .as_deref(),
            Some(id_of(tool)),
            "orphan single var {tool:?}"
        );
    }
    assert_eq!(
        f.run(
            &orphan,
            &[
                (var_of(Tool::Claude), CLAUDE_ID),
                (var_of(Tool::Codex), CODEX_ID),
            ],
            false,
            &[222],
        ),
        None
    );
    assert_eq!(
        f.run(&orphan, &[], false, &[222]).as_deref(),
        Some(CLAUDE_ID)
    );
    assert_eq!(f.run(&orphan, &[], true, &[222]), None);

    let unreadable = FakeProcs::default();
    for tool in Tool::PROVIDERS {
        assert_eq!(
            f.run(&unreadable, &[(var_of(tool), id_of(tool))], false, &[222])
                .as_deref(),
            Some(id_of(tool)),
            "unreadable single var {tool:?}"
        );
    }
    assert_eq!(
        f.run(
            &unreadable,
            &[
                (var_of(Tool::Antigravity), AGY_ID),
                (var_of(Tool::Notchling), AGENT_ID),
            ],
            false,
            &[222],
        ),
        None
    );
    assert_eq!(f.run(&unreadable, &[], false, &[222]), None);
    assert_eq!(f.run(&unreadable, &[], true, &[222]), None);
}

#[test]
fn agy_with_two_sessions_open_refuses_to_guess_unless_named_by_its_variable() {
    let f = Fixture::new("agy-two");
    let mut procs = FakeProcs::default();
    procs.parents.insert(CALLER_PID, 300);
    procs.parents.insert(300, 1);
    f.place_tool(&mut procs, 300, Tool::Antigravity, &[AGY_ID, AGY_TWO]);
    assert_eq!(f.run(&procs, &[], true, &[]), None);
    assert_eq!(
        f.run(&procs, &[(var_of(Tool::Antigravity), AGY_ID)], true, &[])
            .as_deref(),
        Some(AGY_ID)
    );
    procs.files.insert(300, None);
    assert_eq!(f.run(&procs, &[], true, &[]), None);
}

#[test]
fn stale_or_unknown_ids_give_no_caller() {
    let f = Fixture::new("stale");
    f.write_claude_session(222, CLAUDE_ID);
    for tool in Tool::PROVIDERS {
        let mut procs = FakeProcs::default();
        procs.parents.insert(CALLER_PID, 300);
        procs.parents.insert(300, 1);
        let open = if tool == Tool::Antigravity {
            &[AGY_ID][..]
        } else {
            &[]
        };
        if tool == Tool::Claude {
            f.write_claude_session(300, CLAUDE_ID);
        } else {
            let _ = std::fs::remove_file(f.claude_dir.join("sessions/300.json"));
        }
        f.place_tool(&mut procs, 300, tool, open);
        let expected = if tool == Tool::Antigravity {
            Some(AGY_ID)
        } else {
            Some("no-such-session")
        };
        assert_eq!(
            f.run(&procs, &[(var_of(tool), "no-such-session")], false, &[222])
                .as_deref(),
            expected,
            "tree well-formed {tool:?}"
        );
        assert_eq!(
            f.run(&procs, &[(var_of(tool), "../escape")], false, &[222]),
            if tool == Tool::Antigravity {
                Some(AGY_ID.to_owned())
            } else {
                None
            },
            "tree malformed {tool:?}"
        );

        let mut orphan = FakeProcs::default();
        orphan.parents.insert(CALLER_PID, 1);
        assert_eq!(
            f.run(&orphan, &[(var_of(tool), "no-such-session")], false, &[222]),
            None,
            "orphan stale {tool:?}"
        );
        assert_eq!(
            f.run(&orphan, &[(var_of(tool), "../escape")], false, &[222]),
            None,
            "orphan traversal {tool:?}"
        );
    }
}

#[test]
fn notchling_non_session_subcommands_are_ignored() {
    let f = Fixture::new("agent-subcmd");
    let mut procs = FakeProcs::default();
    procs.parents.insert(CALLER_PID, 400);
    procs.parents.insert(400, 300);
    procs.parents.insert(300, 1);
    procs.names.insert(400, "notchling".into());
    procs.exes.insert(400, f.own_exe.clone());
    procs.argvs.insert(
        400,
        vec!["notchling".into(), "agent".into(), "sessions".into()],
    );
    f.place_tool(&mut procs, 300, Tool::Claude, &[]);
    assert_eq!(
        f.run(
            &procs,
            &[
                (var_of(Tool::Claude), CLAUDE_ID),
                (var_of(Tool::Notchling), AGENT_ID),
            ],
            false,
            &[],
        )
        .as_deref(),
        Some(CLAUDE_ID)
    );
}

#[test]
fn reused_pid_with_stale_claude_session_file_picks_the_live_tool() {
    let f = Fixture::new("reused-pid");
    f.write_claude_session(300, CLAUDE_ID);
    let mut procs = FakeProcs::default();
    procs.parents.insert(CALLER_PID, 300);
    procs.parents.insert(300, 1);
    f.place_tool(&mut procs, 300, Tool::Codex, &[]);
    assert_eq!(
        f.run(&procs, &[(var_of(Tool::Codex), CODEX_ID)], false, &[])
            .as_deref(),
        Some(CODEX_ID)
    );
    assert_eq!(
        f.run(&procs, &[(var_of(Tool::Claude), CLAUDE_ID)], false, &[]),
        None
    );
}
