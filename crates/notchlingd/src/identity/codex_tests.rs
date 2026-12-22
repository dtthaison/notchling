use super::job_tests::{rig, Rig};
use crate::identity::{Identifier, Launches};
use crate::late_emit::LateSalt;
use crate::vault_caller::Processes;
use notchling_engine::organizations::Organizations;
use notchling_engine::sessions::Roots;
use notchling_events::kinds::choices::AgentTool;
use notchling_events::Salt;
use notchling_local_api::AgentIdentity;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const A: &str = "0199e0c5-7a31-7c52-9d4e-5b8a1f2c3d01";
const B: &str = "0199e0c5-7a31-7c52-9d4e-5b8a1f2c3d02";

#[derive(Clone, Default)]
struct Proc {
    pid: u32,
    parent: u32,
    exe: Option<PathBuf>,
    writes: Vec<PathBuf>,
    thread: Option<String>,
    unsigned: bool,
    reused: bool,
}

struct Tree(Vec<Proc>, std::sync::atomic::AtomicBool);

impl Tree {
    fn get(&self, pid: u32) -> Option<&Proc> {
        self.0.iter().find(|p| p.pid == pid)
    }
}

impl Processes for Tree {
    fn parent(&self, pid: u32) -> Option<u32> {
        self.get(pid).map(|p| p.parent)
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
    fn exe(&self, pid: u32) -> Option<PathBuf> {
        self.get(pid)?.exe.clone()
    }
    fn start_time(&self, pid: u32) -> Option<u64> {
        let read = self.1.load(std::sync::atomic::Ordering::SeqCst);
        self.get(pid).map(|p| u64::from(p.reused && read))
    }
    fn written_files(&self, pid: u32) -> Vec<PathBuf> {
        self.1.store(true, std::sync::atomic::Ordering::SeqCst);
        self.get(pid).map(|p| p.writes.clone()).unwrap_or_default()
    }
    fn signed_by(&self, pid: u32, team: &str, identifier: &str) -> bool {
        team == "2DC432GLL2" && identifier == "codex" && self.get(pid).is_some_and(|p| !p.unsigned)
    }
    fn env_var(&self, pid: u32, name: &str) -> Option<String> {
        self.get(pid)?
            .thread
            .clone()
            .filter(|_| name == "CODEX_THREAD_ID")
    }
}

fn codex_exe(r: &Rig) -> PathBuf {
    r.home
        .0
        .join(".codex/packages/standalone/releases/0.1.0/bin/codex")
}

fn rollout_in(sessions: &Path, id: &str, parent: Option<&str>, cwd: &Path) -> PathBuf {
    let day = sessions.join("2026/12/22");
    std::fs::create_dir_all(&day).expect("day");
    let path = day.join(format!("rollout-2026-12-22T10-00-00-{id}.jsonl"));
    let mut payload = json!({"id": id, "cwd": cwd.to_string_lossy()});
    if let Some(parent) = parent {
        payload["parent_thread_id"] = json!(parent);
        payload["thread_source"] = json!("subagent");
    }
    let line = json!({"type": "session_meta", "payload": payload});
    std::fs::write(&path, format!("{line}\n")).expect("rollout");
    path
}

fn rollout(r: &Rig, id: &str, parent: Option<&str>) -> PathBuf {
    let cwd = r.work.join("app");
    rollout_in(&r.home.0.join(".codex/sessions"), id, parent, &cwd)
}

fn tree(exe: PathBuf, writes: Vec<PathBuf>, thread: Option<&str>) -> Vec<Proc> {
    vec![
        Proc {
            pid: 900,
            parent: 800,
            thread: thread.map(str::to_owned),
            ..Proc::default()
        },
        Proc {
            pid: 800,
            parent: 700,
            ..Proc::default()
        },
        Proc {
            pid: 700,
            parent: 1,
            exe: Some(exe),
            writes,
            ..Proc::default()
        },
    ]
}

fn identify(r: &Rig, procs: Vec<Proc>) -> AgentIdentity {
    let home = &r.home.0;
    let salt: LateSalt = Arc::new(OnceLock::new());
    let _ = salt.set(Salt([7; 32]));
    Identifier::new(
        Roots::new(home, &home.join("data")),
        Arc::new(Tree(procs, Default::default())),
        Arc::new(Mutex::new(json!([]))),
        salt,
        Launches::default(),
    )
    .with_own_exe(home.join("Notchling.app/notchling"))
    .with_codex_home(home.join(".codex"))
    .with_organizations(Organizations::new(&home.join("data")).with_home(home))
    .identify(900)
}

fn unverified(who: &AgentIdentity) {
    assert!(!who.verified, "{who:?}");
    assert_eq!(who.session, None);
}

#[cfg(unix)]
#[test]
fn a_codex_call_is_verified_by_the_thread_its_process_writes() {
    let r = rig("codex-one", json!({}));
    let held = rollout(&r, A, None);
    let who = identify(&r, tree(codex_exe(&r), vec![held], Some(A)));
    assert!(who.verified);
    assert_eq!(who.tool, AgentTool::Codex);
    assert_eq!(who.session.as_deref(), Some(A));
    assert_eq!(
        who.folder.as_deref(),
        Some(r.work.join("app").to_string_lossy().as_ref())
    );
    assert_eq!(who.organization.as_deref(), Some(r.acme.as_str()));
}

#[cfg(unix)]
#[test]
fn a_thread_id_the_process_does_not_write_stays_unverified() {
    let r = rig("codex-forged", json!({}));
    let held = rollout(&r, A, None);
    rollout(&r, B, None);
    unverified(&identify(
        &r,
        tree(codex_exe(&r), vec![held.clone()], Some(B)),
    ));
    unverified(&identify(&r, tree(codex_exe(&r), vec![held], None)));
    unverified(&identify(&r, tree(codex_exe(&r), Vec::new(), Some(A))));
}

#[cfg(unix)]
#[test]
fn a_program_outside_codexs_install_folders_is_not_codex() {
    let r = rig("codex-fake", json!({}));
    let held = rollout(&r, A, None);
    let fake = r.home.0.join("bin/codex");
    unverified(&identify(&r, tree(fake, vec![held], Some(A))));
}

#[cfg(unix)]
#[test]
fn a_rollout_outside_the_codex_sessions_folder_proves_nothing() {
    let r = rig("codex-elsewhere", json!({}));
    let cwd = r.work.join("app");
    let held = rollout_in(&r.home.0.join("tmp/sessions"), A, None, &cwd);
    unverified(&identify(&r, tree(codex_exe(&r), vec![held], Some(A))));
}

#[cfg(unix)]
#[test]
fn a_process_writing_two_sessions_is_not_guessed() {
    let r = rig("codex-two", json!({}));
    let held = vec![rollout(&r, A, None), rollout(&r, B, None)];
    unverified(&identify(&r, tree(codex_exe(&r), held.clone(), Some(A))));
    unverified(&identify(&r, tree(codex_exe(&r), held, Some(B))));
}

#[cfg(unix)]
#[test]
fn a_subagent_thread_counts_as_its_session() {
    let r = rig("codex-subagent", json!({}));
    let held = vec![rollout(&r, A, None), rollout(&r, B, Some(A))];
    for thread in [A, B] {
        let who = identify(&r, tree(codex_exe(&r), held.clone(), Some(thread)));
        assert!(who.verified);
        assert_eq!(who.session.as_deref(), Some(A));
    }
}

#[cfg(unix)]
#[test]
fn only_the_nearest_codex_process_can_prove_the_call() {
    let r = rig("codex-nearest", json!({}));
    let held = rollout(&r, A, None);
    let mut procs = tree(codex_exe(&r), vec![held], Some(A));
    procs[1].exe = Some(codex_exe(&r));
    unverified(&identify(&r, procs));
}

#[cfg(unix)]
#[test]
fn an_unsigned_program_in_codexs_folder_proves_nothing() {
    let r = rig("codex-unsigned", json!({}));
    let held = rollout(&r, A, None);
    let planted = r.home.0.join(".codex/packages/codex-x");
    let mut procs = tree(planted, vec![held.clone()], Some(A));
    procs[2].unsigned = true;
    unverified(&identify(&r, procs));

    let mut procs = tree(codex_exe(&r), vec![held.clone()], Some(A));
    procs[1].exe = Some(r.home.0.join(".codex/packages/codex-x"));
    procs[1].writes = vec![held];
    procs[1].unsigned = true;
    unverified(&identify(&r, procs));
}

#[cfg(unix)]
#[test]
fn a_pid_taken_by_another_process_during_the_check_proves_nothing() {
    let r = rig("codex-reused", json!({}));
    let held = rollout(&r, A, None);
    let mut procs = tree(codex_exe(&r), vec![held], Some(A));
    procs[2].reused = true;
    unverified(&identify(&r, procs));
}

#[test]
fn fdinfo_flags_name_a_descriptor_held_for_writing_that_no_child_inherits() {
    let held = |flags: &str| {
        crate::process_facts::held_for_writing(&format!("pos:\t0\nflags:\t{flags}\nmnt_id:\t9\n"))
    };
    assert!(held("02100001"), "write only, append, close on exec");
    assert!(held("02100002"), "read and write, close on exec");
    assert!(!held("0100001"), "a child inherits it");
    assert!(!held("02100000"), "read only");
    assert!(!held("nine"));
    assert!(!crate::process_facts::held_for_writing("pos:\t0\n"));
}

#[cfg(unix)]
#[test]
fn the_nearest_of_claude_and_codex_is_the_caller() {
    let r = rig("codex-claude", json!({}));
    let held = rollout(&r, A, None);
    let claude = r.home.0.join(".local/share/claude/versions/1.0.0");
    let sessions = r.home.0.join(".claude/sessions");
    std::fs::create_dir_all(&sessions).expect("sessions");
    let record = json!({"sessionId": "claude-1", "cwd": r.work.join("app")}).to_string();

    let mut outer = tree(codex_exe(&r), vec![held.clone()], Some(A));
    outer[2].parent = 600;
    outer.push(Proc {
        pid: 600,
        parent: 1,
        exe: Some(claude.clone()),
        ..Proc::default()
    });
    std::fs::write(sessions.join("600.json"), &record).expect("record");
    let who = identify(&r, outer);
    assert_eq!(who.tool, AgentTool::Codex);
    assert_eq!(who.session.as_deref(), Some(A));

    let mut inner = tree(codex_exe(&r), vec![held], Some(A));
    inner[1].exe = Some(claude);
    std::fs::write(sessions.join("800.json"), &record).expect("record");
    let who = identify(&r, inner);
    assert_eq!(who.tool, AgentTool::Claude);
    assert_eq!(who.session.as_deref(), Some("claude-1"));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn only_files_open_for_writing_are_reported() {
    let r = rig("codex-writes", json!({}));
    std::fs::create_dir_all(r.work.join("app")).expect("app");
    let read = r.work.join("app/read.txt");
    let written = r.work.join("app/written.txt");
    std::fs::write(&read, "r").expect("read");
    let reading = std::fs::File::open(&read).expect("open");
    let writing = std::fs::File::create(&written).expect("create");
    let held = crate::process_facts::written_files(std::process::id());
    let has = |path: &Path| {
        let real = std::fs::canonicalize(path).expect("real");
        held.iter().any(|p| p == &real)
    };
    assert!(has(&written));
    assert!(!has(&read));
    drop((reading, writing));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_descriptor_a_child_would_inherit_is_not_reported() {
    use std::os::fd::AsRawFd;
    let r = rig("codex-inherited", json!({}));
    std::fs::create_dir_all(r.work.join("app")).expect("app");
    let path = r.work.join("app/inherited.txt");
    let file = std::fs::File::create(&path).expect("create");
    let real = std::fs::canonicalize(&path).expect("real");
    let reported = || crate::process_facts::written_files(std::process::id()).contains(&real);
    assert!(reported());
    // SAFETY: the descriptor is open for the whole test; F_SETFD only changes its flags.
    let cleared = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) };
    assert_eq!(cleared, 0);
    assert!(!reported());
    drop(file);
}
