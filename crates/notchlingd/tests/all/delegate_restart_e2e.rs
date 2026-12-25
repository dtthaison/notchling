use crate::common;

use common::{home, scratch, Daemon, Dir};
use notchling_engine::organizations::Kind;
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const ANN: &str = "a1a1:0101";
const RUNNING: &str = "running";
const GO: &str = "go";

struct World {
    dir: Dir,
    root: PathBuf,
    home: PathBuf,
}

impl World {
    fn data(&self) -> PathBuf {
        self.root.join("notchling")
    }

    fn jobs(&self) -> Vec<Value> {
        std::fs::read_to_string(self.data().join("delegate-claude-jobs.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn logged(&self) -> Vec<Value> {
        std::fs::read_to_string(self.data().join("delegate-claude-log.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    fn late(&self) -> usize {
        std::fs::read_dir(self.data().join("delegate-claude-late"))
            .map_or(0, |entries| entries.count())
    }

    fn has(&self, name: &str) -> bool {
        self.home.join(name).exists()
    }

    fn start(&self) -> Daemon {
        let daemon = Daemon::start_for_app(&self.root, &self.home);
        app(&self.root)
            .call(
                "settings.set_switch",
                json!({"switch": "accounts", "on": true}),
            )
            .unwrap();
        daemon
    }
}

fn app(root: &Path) -> Client {
    let mut client = common::connect(root, ClientKind::App);
    client.set_timeout(Duration::from_secs(30));
    client
}

fn world(tag: &str) -> World {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch(tag);
    let root = dir.0.join("root");
    let home = home(&dir.0);
    let data = root.join("notchling");
    std::fs::create_dir_all(data.join("daemon")).unwrap();
    std::fs::create_dir_all(dir.0.join("work")).unwrap();
    std::fs::create_dir_all(home.join(".local/bin")).unwrap();
    notchling_engine::store::put_doc(
        &data,
        Kind::Claude.doc(),
        &json!([{"id": ANN, "email": "ann@work.com", "plan": "max"}]).to_string(),
    )
    .unwrap();
    std::fs::write(
        data.join("settings.json"),
        json!({"version": 1, "values": {"delegateClaudeAccounts": [ANN]}}).to_string(),
    )
    .unwrap();
    let lane = root.join(".claude-lanes/ann");
    std::fs::create_dir_all(&lane).unwrap();
    std::fs::write(
        data.join("lanes.json"),
        json!([{"name": "ann", "path": lane, "accountID": ANN, "email": "ann@work.com"}])
            .to_string(),
    )
    .unwrap();
    let claude = home.join(".local/bin/claude");
    let script = [
        "#!/bin/sh",
        "[ -n \"$NL_PROBE\" ] && exit 0",
        "printf '%s\\n' '{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"5f1c-session\",\"model\":\"claude-opus-9\"}'",
        "touch \"$HOME/running\"",
        "i=0",
        "while [ ! -e \"$HOME/go\" ] && [ $i -lt 1200 ]; do sleep 0.1; i=$((i+1)); done",
        "printf '%s\\n' '{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":true,\"session_id\":\"5f1c-session\",\"result\":\"You have hit your weekly limit\"}'",
        "exit 1",
        "",
    ]
    .join("\n");
    std::fs::write(&claude, script).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    common::spawn_retrying(Command::new(&claude).env("NL_PROBE", "1"))
        .wait()
        .unwrap();
    World { dir, root, home }
}

struct Job(Child);

impl Drop for Job {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            common::kill_tree(self.0.id());
            let _ = self.0.wait();
        }
    }
}

impl Job {
    fn start(world: &World) -> Job {
        let child = Command::new(env!("CARGO_BIN_EXE_notchling"))
            .args(["delegate", "claude", "--account", "ann@work.com", "hi"])
            .current_dir(world.dir.0.join("work"))
            .env("HOME", &world.home)
            .env("NOTCHLING_DATA_ROOT", &world.root)
            .env("PATH", "/usr/bin:/bin")
            .env_remove("NOTCHLING_DELEGATE_DEPTH")
            .env_remove("NOTCHLING_DELEGATE_JOB")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove(notchling_local_api::APP_TIER_PATHS_ENV)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(std::fs::File::create(world.home.join("job.err")).unwrap())
            .spawn()
            .unwrap();
        let mut job = Job(child);
        until("the delegated job to run", || {
            if let Ok(Some(status)) = job.0.try_wait() {
                let said = std::fs::read_to_string(world.home.join("job.err")).unwrap_or_default();
                panic!("the job ended early ({status}): {said}");
            }
            world.has(RUNNING) && world.jobs().iter().any(|j| j["child"].is_object())
        });
        job
    }

    fn running(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }

    fn ends(&mut self) {
        until("the delegated job to end", || !self.running());
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn pool(world: &World) -> Vec<Value> {
    let pool = app(&world.root)
        .call(
            "delegate.quota_status",
            json!({"pool": true, "tool": "claude"}),
        )
        .unwrap();
    pool.as_array().cloned().unwrap_or_default()
}

fn counted(world: &World) -> u64 {
    pool(world)
        .iter()
        .filter_map(|account| account["jobs"].as_u64())
        .sum()
}

fn end_and_limit_are_there(world: &World) {
    until("the end of the job to be recorded", || {
        !world.logged().is_empty() && world.late() == 0
    });
    let logged = world.logged();
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert_eq!(logged[0]["ok"], false, "{logged:?}");
    assert!(logged[0]["unknown"].is_null(), "{logged:?}");
    until("the limit to show on the account", || {
        pool(world)
            .iter()
            .any(|account| account["hits"].as_array().is_some_and(|h| !h.is_empty()))
    });
    until("the job record to close", || {
        world.jobs().iter().all(|j| j["finished"] == true)
    });
}

#[test]
fn a_delegated_job_goes_on_while_the_daemon_restarts_and_the_new_one_counts_it() {
    let world = world("dg-goes-on");
    let mut daemon = world.start();
    let mut job = Job::start(&world);
    assert_eq!(counted(&world), 1);

    daemon.stop();
    assert!(job.running(), "the job stopped with the daemon");
    let _daemon = world.start();
    assert!(job.running(), "the job stopped with the new daemon");
    assert_eq!(counted(&world), 1);
    assert!(world.logged().is_empty());

    std::fs::write(world.home.join(GO), "").unwrap();
    job.ends();
    end_and_limit_are_there(&world);
    assert_eq!(counted(&world), 0);
}

#[test]
fn a_delegated_job_that_ends_while_no_daemon_runs_is_recorded_by_the_next_one() {
    let world = world("dg-ends-alone");
    let mut daemon = world.start();
    let mut job = Job::start(&world);

    daemon.stop();
    std::fs::write(world.home.join(GO), "").unwrap();
    job.ends();
    assert_eq!(world.late(), 1);
    assert!(world.logged().is_empty());
    assert!(world.jobs().iter().any(|j| j["finished"] == false));

    let _daemon = world.start();
    end_and_limit_are_there(&world);
    assert_eq!(counted(&world), 0);
}

#[test]
fn a_record_of_a_job_long_gone_is_closed_at_the_start_as_result_unknown() {
    let world = world("dg-long-gone");
    let mut gone = Command::new("/usr/bin/true").spawn().unwrap();
    let pid = gone.id();
    gone.wait().unwrap();
    std::fs::write(
        world.data().join("delegate-claude-jobs.json"),
        json!([{
            "id": "dj-long-gone",
            "account": ANN,
            "email": "ann@work.com",
            "lane": null,
            "started": 1000.0,
            "deadline": 2000.0,
            "cli": {"pid": pid, "start": 1},
            "child": {"pid": pid, "start": 1},
            "format": 2,
        }])
        .to_string(),
    )
    .unwrap();

    let _daemon = Daemon::start_for_app(&world.root, &world.home);
    until("the dead record to close", || !world.logged().is_empty());
    let logged = world.logged();
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert_eq!(logged[0]["unknown"], true, "{logged:?}");
    assert_eq!(logged[0]["ok"], false, "{logged:?}");
    assert!(world.jobs().iter().all(|j| j["finished"] == true));
}
