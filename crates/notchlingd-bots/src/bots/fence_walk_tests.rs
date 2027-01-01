#![cfg(unix)]

use super::*;
use crate::bots_broker::tests::caller;
use notchling_local_api::open_connection;
use std::collections::HashMap;
use std::sync::Mutex;

const RUN: u32 = 40;
const CHILD: u32 = 41;
const OWN_SESSION: u32 = 50;
const SHELL: u32 = 51;

#[derive(Default)]
struct Looked {
    cwd: Mutex<HashMap<u32, PathBuf>>,
    parent: HashMap<u32, u32>,
    parents: Mutex<Vec<u32>>,
    cwds: Mutex<Vec<u32>>,
    resolved: Mutex<Vec<PathBuf>>,
}

impl Processes for Looked {
    fn parent(&self, pid: u32) -> Option<u32> {
        self.parents.lock().expect("parents").push(pid);
        self.parent.get(&pid).copied()
    }

    fn name(&self, _: u32) -> Option<String> {
        None
    }

    fn cwd(&self, pid: u32) -> Option<PathBuf> {
        self.cwds.lock().expect("cwds").push(pid);
        self.cwd.lock().expect("cwd").get(&pid).cloned()
    }

    fn resolve(&self, path: &Path) -> Option<PathBuf> {
        let mut resolved = self.resolved.lock().expect("resolved");
        resolved.push(path.to_path_buf());
        std::fs::canonicalize(path).ok()
    }
}

impl Looked {
    fn taken(&self) -> (Vec<u32>, Vec<u32>, Vec<PathBuf>) {
        let mut parents: Vec<u32> = self.parents.lock().expect("parents").drain(..).collect();
        let mut cwds: Vec<u32> = self.cwds.lock().expect("cwds").drain(..).collect();
        parents.sort_unstable();
        cwds.sort_unstable();
        let resolved = self.resolved.lock().expect("resolved").drain(..).collect();
        (parents, cwds, resolved)
    }
}

struct Rig {
    root: tempfile::TempDir,
    looked: Arc<Looked>,
    fence: BotRunFence,
}

impl Rig {
    fn new() -> Rig {
        let root = tempfile::tempdir().expect("dir");
        let data = root.path().join("data");
        let real = std::fs::canonicalize(root.path()).expect("real");
        let home = homes_root(&real.join("data")).join("personal/assistant");
        let looked = Arc::new(Looked {
            cwd: Mutex::new(HashMap::from([
                (RUN, home),
                (CHILD, real.join("elsewhere")),
                (OWN_SESSION, real.join("elsewhere")),
                (SHELL, real.clone()),
            ])),
            parent: HashMap::from([(CHILD, RUN), (RUN, 1), (OWN_SESSION, SHELL), (SHELL, 1)]),
            ..Looked::default()
        });
        let fence = BotRunFence::of(&data, looked.clone());
        Rig {
            root,
            looked,
            fence,
        }
    }

    fn homes(&self) -> PathBuf {
        homes_root(&self.root.path().join("data"))
    }

    fn install(&self, organization: &str) {
        let home = self.homes().join(organization).join("assistant");
        std::fs::create_dir_all(home).expect("home");
    }

    fn may_list(&self, pid: u32) -> bool {
        let ask = caller(pid, Tier::Agent);
        self.fence.check(&ask, ops::SESSIONS_LIST).is_ok()
    }
}

#[test]
fn a_hundred_calls_on_one_connection_look_up_each_process_once() {
    let r = Rig::new();
    r.install("personal");
    for (pid, parent, open) in [(CHILD, RUN, false), (OWN_SESSION, SHELL, true)] {
        let connection = open_connection();
        for _ in 0..100 {
            assert_eq!(r.may_list(pid), open);
        }
        drop(connection);
        let (parents, cwds, _) = r.looked.taken();
        let mut once = vec![pid, parent];
        once.sort_unstable();
        assert_eq!((parents, cwds), (once.clone(), once), "{pid}");
    }
    let _next = open_connection();
    assert!(!r.may_list(CHILD));
    assert_eq!(r.looked.taken().0, [RUN, CHILD], "a new one looks again");
}

#[test]
fn the_homes_are_resolved_again_only_when_the_list_of_bots_changes() {
    let r = Rig::new();
    r.install("personal");
    for _ in 0..100 {
        assert!(!r.may_list(CHILD));
        assert!(r.may_list(OWN_SESSION));
    }
    assert_eq!(r.looked.taken().2, [r.homes()], "and no other folder");
    r.install("work");
    let homes = std::fs::File::open(r.homes()).expect("homes");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    homes.set_modified(later).expect("a later change");
    for _ in 0..100 {
        assert!(!r.may_list(RUN));
    }
    assert_eq!(r.looked.taken().2, [r.homes()]);
}

#[test]
fn without_a_bot_no_folder_is_resolved_and_the_first_one_is_seen_at_once() {
    let r = Rig::new();
    assert!(r.may_list(OWN_SESSION));
    assert_eq!(r.looked.taken().2, Vec::<PathBuf>::new());
    std::fs::create_dir_all(r.homes()).expect("an empty folder");
    assert!(r.may_list(OWN_SESSION));
    assert_eq!(r.fence.bot_of(OWN_SESSION), None);
    assert_eq!(r.looked.taken().2, Vec::<PathBuf>::new());
    r.install("personal");
    assert!(!r.may_list(CHILD));
    let bot = ("personal".to_string(), "assistant".to_string());
    assert_eq!(r.fence.bot_of(CHILD), Some(bot));
}

#[test]
fn a_run_stays_a_bots_run_when_the_last_home_is_gone() {
    let r = Rig::new();
    r.install("personal");
    let connection = open_connection();
    assert!(!r.may_list(CHILD));
    std::fs::remove_dir_all(r.homes().join("personal")).expect("the run ends");
    assert!(!r.may_list(CHILD), "on the same connection");
    drop(connection);
    assert!(!r.may_list(RUN), "and for a new one");
    assert!(r.may_list(OWN_SESSION));
}

#[test]
fn a_run_on_a_member_machine_stays_one_when_its_folder_is_gone() {
    let r = Rig::new();
    let data = std::fs::canonicalize(r.root.path())
        .expect("real")
        .join("data");
    let home = member_homes(&member_root(&data)).join("b1");
    r.looked.cwd.lock().expect("cwd").insert(RUN, home);
    let fence = BotRunFence::of(&data, r.looked.clone());
    let ask = caller(CHILD, Tier::Agent);
    assert!(fence.check(&ask, ops::SESSIONS_LIST).is_err());
    assert_eq!(r.looked.taken().2, Vec::<PathBuf>::new());
}

#[test]
fn a_caller_whose_folder_could_not_be_read_is_looked_up_again() {
    let r = Rig::new();
    r.install("personal");
    let home = r.looked.cwd.lock().expect("cwd").remove(&RUN);
    let _connection = open_connection();
    assert!(r.may_list(RUN));
    let home = home.expect("home");
    r.looked.cwd.lock().expect("cwd").insert(RUN, home);
    assert!(!r.may_list(RUN));
}

#[test]
fn a_connection_that_another_process_took_over_is_looked_up_again() {
    let r = Rig::new();
    r.install("personal");
    let _connection = open_connection();
    assert!(r.may_list(OWN_SESSION));
    assert!(!r.may_list(CHILD));
}
