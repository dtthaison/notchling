use super::*;
use notchling_engine::bots::proof::{CheckKind, CheckLock};
use notchling_engine::control::{Command, LaunchError, LaunchOutput, PtyScript};
use std::time::Instant;

struct Runner {
    root: PathBuf,
    seen: Mutex<Vec<Vec<String>>>,
    write: bool,
    fail: Option<LaunchError>,
}

impl Launcher for Runner {
    fn run(&self, command: &Command, _timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        self.seen.lock().unwrap().push(command.argv.clone());
        if let Some(LaunchError::Timeout(s)) = &self.fail {
            return Err(LaunchError::Timeout(*s));
        }
        let job = command.argv.last().cloned().unwrap_or_default();
        if self.write {
            let manifest: CheckV1 = serde_json::from_slice(
                &std::fs::read(self.root.join(&job).join("check.json")).unwrap(),
            )
            .unwrap();
            let steps: Vec<Value> = manifest
                .kinds
                .iter()
                .map(|k| json!({"name": k.as_str(), "result": "pass", "ms": 1, "log": format!("{}.log", k.as_str())}))
                .collect();
            let out = self.root.join(&job).join("out");
            let doc = json!({"job": job, "sha": manifest.sha, "steps": steps});
            std::fs::write(out.join("result.json"), doc.to_string()).unwrap();
            std::fs::write(out.join("full.log"), "ok").unwrap();
            std::fs::write(out.join("self_test.log"), "ok").unwrap();
        }
        Ok(LaunchOutput::ok(""))
    }

    fn run_pty(&self, _script: &PtyScript) -> Result<bool, LaunchError> {
        Ok(true)
    }
}

struct Rig {
    node: CheckNode,
    root: PathBuf,
    launcher: Arc<Runner>,
    blobs: Arc<Blobs>,
}

fn rig(tag: &str, write: bool) -> Rig {
    let base = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-node-{tag}-{}", std::process::id())),
    );
    let _ = fs::remove_dir_all(&base);
    let root = base.join("drop");
    fs::create_dir_all(&root).unwrap();
    let blobs = Blobs::new(base.join("cluster"));
    let launcher = Arc::new(Runner {
        root: root.clone(),
        seen: Mutex::default(),
        write,
        fail: None,
    });
    let node = CheckNode::new(root.clone(), launcher.clone(), blobs.clone());
    Rig {
        node,
        root,
        launcher,
        blobs,
    }
}

fn manifest(job: &str, kinds: Vec<CheckKind>) -> CheckV1 {
    CheckV1 {
        job: job.into(),
        sha: "a".repeat(40),
        base: "b".repeat(40),
        kinds,
        test: None,
        timeout_s: 30,
        lock: CheckLock {
            cargo: None,
            r#pub: None,
        },
    }
}

fn wait_state(node: &CheckNode, job: &str, want: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while node.status(&json!({"job": job})).unwrap()["state"] != want {
        assert!(Instant::now() < deadline, "never reached {want}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn put_bundle(r: &Rig, transfer: &str) {
    use notchling_engine::bridge::net::crypto::{base64, sha256_hex};
    let bytes = b"bundle".to_vec();
    r.blobs
        .put(&json!({"transfer": transfer, "offset": 0, "data": base64(&bytes)}))
        .unwrap();
    r.blobs
        .end(&json!({"transfer": transfer, "sha256": sha256_hex(&bytes)}))
        .unwrap();
}

#[test]
fn the_self_test_runs_through_the_fixed_sudo_command_with_only_the_job() {
    let r = rig("self", true);
    let m = manifest("probe-1", vec![CheckKind::SelfTest]);
    r.node.start(&json!({"manifest": m})).unwrap();
    wait_state(&r.node, "probe-1", "done");
    let seen = r.launcher.seen.lock().unwrap();
    assert_eq!(
        seen[0],
        [
            "/usr/bin/sudo",
            "-n",
            "-u",
            "notchling-agent",
            RUNNER,
            "probe-1"
        ]
    );
    assert!(r.root.join("probe-1").join("check.json").is_file());
    assert!(r.root.join("probe-1").join("out").is_dir());
}

#[test]
fn a_job_name_or_manifest_that_is_not_valid_is_refused_before_anything_is_written() {
    let r = rig("bad", false);
    for job in ["../x", "a/b", ""] {
        let mut m = manifest("x", vec![CheckKind::SelfTest]);
        m.job = job.into();
        assert!(r.node.start(&json!({"manifest": m})).is_err(), "{job}");
    }
    let mut m = manifest("ok-1", vec![CheckKind::Full, CheckKind::SelfTest]);
    assert!(r.node.start(&json!({"manifest": m.clone()})).is_err());
    m.kinds = vec![CheckKind::Full];
    assert!(r.node.start(&json!({"manifest": m.clone()})).is_err());
    assert!(r
        .node
        .start(&json!({"manifest": m, "transfer": "other"}))
        .is_err());
    assert!(r.launcher.seen.lock().unwrap().is_empty());
    assert_eq!(fs::read_dir(&r.root).unwrap().count(), 0);
}

#[test]
fn a_repeated_start_does_not_run_twice_and_a_different_manifest_cannot_reuse_the_job() {
    let r = rig("again", true);
    let m = manifest("probe-2", vec![CheckKind::SelfTest]);
    r.node.start(&json!({"manifest": m})).unwrap();
    wait_state(&r.node, "probe-2", "done");
    r.node.start(&json!({"manifest": m})).unwrap();
    let mut other = m.clone();
    other.timeout_s = 31;
    assert!(r.node.start(&json!({"manifest": other})).is_err());
    assert_eq!(r.launcher.seen.lock().unwrap().len(), 1);
}

#[test]
fn a_timeout_or_a_missing_result_is_not_done() {
    let r = rig("nores", false);
    r.node
        .start(&json!({"manifest": manifest("probe-3", vec![CheckKind::SelfTest])}))
        .unwrap();
    wait_state(&r.node, "probe-3", "failed");
    assert!(r
        .node
        .files(&json!({"job": "probe-3", "paths": ["out/result.json"]}))
        .is_err());
}

#[test]
fn a_restarted_node_reports_an_unknown_job_as_lost() {
    let r = rig("restart", true);
    r.node
        .start(&json!({"manifest": manifest("probe-4", vec![CheckKind::SelfTest])}))
        .unwrap();
    wait_state(&r.node, "probe-4", "done");
    let fresh = CheckNode::new(r.root.clone(), r.launcher.clone(), r.blobs.clone());
    assert_eq!(
        fresh.status(&json!({"job": "probe-4"})).unwrap()["state"],
        "lost"
    );
    assert!(job_arg(&json!({"job": "../x"})).is_err());
}

#[test]
fn files_come_back_by_hash_inside_out_only() {
    let r = rig("files", true);
    r.node
        .start(&json!({"manifest": manifest("probe-5", vec![CheckKind::SelfTest])}))
        .unwrap();
    wait_state(&r.node, "probe-5", "done");
    let ok = r
        .node
        .files(&json!({"job": "probe-5", "paths": ["out/result.json", "out/self_test.log"]}))
        .unwrap();
    let files = ok["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let sha = files[1]["sha"].as_str().unwrap();
    let chunk = r
        .node
        .files(&json!({"job": "probe-5", "sha": sha, "from": 0}))
        .unwrap();
    assert_eq!(chunk["size"], 2);
    for bad in [
        "../check.json",
        "out/../check.json",
        "check.json",
        "out/sub/x",
        "/etc/passwd",
        "out/.hidden",
        "out/",
    ] {
        assert!(
            r.node
                .files(&json!({"job": "probe-5", "paths": [bad]}))
                .is_err(),
            "{bad}"
        );
    }
    assert!(r
        .node
        .files(&json!({"job": "probe-5", "paths": []}))
        .is_err());
    assert!(r
        .node
        .files(&json!({"job": "other", "paths": ["out/result.json"]}))
        .is_err());
}

#[cfg(unix)]
#[test]
fn a_link_or_an_oversized_file_in_out_is_refused() {
    let r = rig("links", true);
    r.node
        .start(&json!({"manifest": manifest("probe-6", vec![CheckKind::SelfTest])}))
        .unwrap();
    wait_state(&r.node, "probe-6", "done");
    let out = r.root.join("probe-6").join("out");
    std::fs::write(r.root.join("secret"), "s").unwrap();
    std::os::unix::fs::symlink(r.root.join("secret"), out.join("link.log")).unwrap();
    std::fs::hard_link(r.root.join("secret"), out.join("hard.log")).unwrap();
    std::fs::write(out.join("big.log"), vec![b'x'; MAX_FILE as usize + 1]).unwrap();
    for name in ["link.log", "hard.log", "big.log"] {
        let path = format!("out/{name}");
        assert!(
            r.node
                .files(&json!({"job": "probe-6", "paths": [path]}))
                .is_err(),
            "{name}"
        );
    }
}

#[test]
fn remove_deletes_the_drop_folder_and_is_safe_to_repeat() {
    let r = rig("remove", true);
    r.node
        .start(&json!({"manifest": manifest("probe-7", vec![CheckKind::SelfTest])}))
        .unwrap();
    wait_state(&r.node, "probe-7", "done");
    r.node
        .files(&json!({"job": "probe-7", "paths": ["out/result.json"]}))
        .unwrap();
    assert!(r.node.remove("probe-7").unwrap());
    assert!(!r.root.join("probe-7").exists());
    assert!(!r.node.remove("probe-7").unwrap());
    assert_eq!(
        r.node.status(&json!({"job": "probe-7"})).unwrap()["state"],
        "lost"
    );
}

#[test]
fn tools_are_empty_without_a_root_owned_runner() {
    let r = rig("tools", false);
    assert_eq!(r.node.tools(), json!({"tools": []}));
}

#[test]
fn a_real_check_needs_its_bundle_under_the_job_name_and_puts_it_in_the_drop_folder() {
    let r = rig("bundle", true);
    let m = manifest("chk-9", vec![CheckKind::Full]);
    assert!(r.node.start(&json!({"manifest": m})).is_err());
    put_bundle(&r, "chk-9");
    r.node
        .start(&json!({"manifest": m, "transfer": "chk-9"}))
        .unwrap();
    wait_state(&r.node, "chk-9", "done");
    assert_eq!(
        std::fs::read(r.root.join("chk-9").join("code.bundle")).unwrap(),
        b"bundle"
    );
    assert!(r.blobs.finished("chk-9").is_err());
}

struct Held;

impl Launcher for Held {
    fn run(&self, _command: &Command, _timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        Ok(LaunchOutput::ok(""))
    }

    fn run_capped_until(
        &self,
        _command: &Command,
        _timeout: Duration,
        _max_bytes: usize,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<(LaunchOutput, bool), LaunchError> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !stop() {
            if Instant::now() > deadline {
                return Ok((LaunchOutput::ok(""), false));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(LaunchError::Stopped)
    }

    fn run_pty(&self, _script: &PtyScript) -> Result<bool, LaunchError> {
        Ok(true)
    }
}

#[test]
fn a_stop_ends_a_running_check_and_only_then_may_its_folder_go() {
    let r = rig("stop", false);
    let node = CheckNode::new(r.root.clone(), Arc::new(Held), r.blobs.clone());
    node.start(&json!({"manifest": manifest("probe-9", vec![CheckKind::SelfTest])}))
        .unwrap();
    assert_eq!(
        node.status(&json!({"job": "probe-9"})).unwrap()["state"],
        "running"
    );
    assert!(node.remove("probe-9").is_err());
    assert_eq!(
        node.stop(&json!({"job": "probe-9"})).unwrap()["state"],
        "stopping"
    );
    wait_state(&node, "probe-9", "stopped");
    assert_eq!(
        node.stop(&json!({"job": "probe-9"})).unwrap()["state"],
        "stopped"
    );
    assert!(node.remove("probe-9").unwrap());
    assert_eq!(
        node.stop(&json!({"job": "probe-9"})).unwrap()["state"],
        "lost"
    );
    assert!(node.stop(&json!({"job": "../x"})).is_err());
}
