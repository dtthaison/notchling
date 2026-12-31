use super::*;
use crate::bots_build_ports::BuildItem;
use notchling_engine::bridge::net::crypto::base64;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_work::bots::marks::Mark;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

pub(crate) type Call = (String, String, Value);

#[derive(Default)]
pub(crate) struct FakeFleet {
    pub status: Mutex<Value>,
    pub tools: Mutex<Vec<String>>,
    pub script: Mutex<BTreeMap<String, VecDeque<&'static str>>>,
    pub manifests: Mutex<BTreeMap<String, Value>>,
    pub calls: Mutex<Vec<Call>>,
    pub pushed: Mutex<Vec<String>>,
    pub outcome: Mutex<Option<CheckResult>>,
    pub corrupt: Mutex<bool>,
    pub bad_path: Mutex<bool>,
    pub push_fails: Mutex<bool>,
    pub status_fails: Mutex<bool>,
    pub stop_ignored: Mutex<bool>,
}

pub(crate) fn status_of(extra: &[(&str, bool)]) -> Value {
    let mut members = vec![json!({"id": "mac", "state": "active", "online": true})];
    for (id, online) in extra {
        members.push(json!({"id": id, "state": "active", "online": online, "sandbox": 1}));
    }
    json!({"me": "mac", "cluster": {"home": "mac"}, "members": members})
}

impl FakeFleet {
    pub(crate) fn new(extra: &[(&str, bool)]) -> Arc<FakeFleet> {
        let fleet = FakeFleet::default();
        *fleet.status.lock().unwrap() = status_of(extra);
        *fleet.tools.lock().unwrap() = vec!["runner".into()];
        Arc::new(fleet)
    }

    pub(crate) fn ops_called(&self, op: &str) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.1 == op)
            .cloned()
            .collect()
    }

    fn file(&self, job: &str, name: &str) -> Option<Vec<u8>> {
        let manifest = self.manifests.lock().unwrap().get(job)?.clone();
        let outcome = self.outcome.lock().unwrap().unwrap_or(CheckResult::Pass);
        if name == RESULT_FILE {
            let kinds: Vec<String> = serde_json::from_value(manifest["kinds"].clone()).ok()?;
            let steps: Vec<Value> = kinds
                .iter()
                .map(|k| json!({"name": k, "result": outcome, "ms": 5, "log": format!("{k}.log")}))
                .collect();
            let repro = if kinds.iter().any(|k| k == "repro_main")
                && kinds.iter().any(|k| k == "repro_branch")
            {
                json!({"main": outcome, "branch": outcome})
            } else {
                Value::Null
            };
            let mut doc = json!({"job": job, "sha": manifest["sha"], "steps": steps});
            if !repro.is_null() {
                doc["repro"] = repro;
            }
            return Some(doc.to_string().into_bytes());
        }
        name.strip_suffix(".log")
            .map(|k| format!("log of {k}\n").into_bytes())
    }
}

impl Fleet for FakeFleet {
    fn status(&self) -> Value {
        self.status.lock().unwrap().clone()
    }

    fn call(&self, node: &str, op: &str, args: Value) -> Result<Value, ApiError> {
        self.calls
            .lock()
            .unwrap()
            .push((node.into(), op.into(), args.clone()));
        let job = args["job"].as_str().unwrap_or_default().to_string();
        match op {
            NODE_CHECK_TOOLS => Ok(json!({"tools": *self.tools.lock().unwrap()})),
            NODE_CHECK_START => {
                let manifest = args["manifest"].clone();
                let job = manifest["job"].as_str().unwrap_or_default().to_string();
                self.manifests.lock().unwrap().insert(job, manifest);
                Ok(json!({"state": "running"}))
            }
            NODE_CHECK_STOP => {
                if !*self.stop_ignored.lock().unwrap() {
                    self.script
                        .lock()
                        .unwrap()
                        .insert(job, VecDeque::from(["stopped"]));
                }
                Ok(json!({"state": "stopping"}))
            }
            NODE_CHECK_STATUS => {
                if *self.status_fails.lock().unwrap() {
                    return Err(ApiError::bad_request("unreachable"));
                }
                let mut script = self.script.lock().unwrap();
                let next = script.get_mut(&job).and_then(|q| {
                    if q.len() > 1 {
                        q.pop_front()
                    } else {
                        q.front().copied()
                    }
                });
                Ok(json!({"state": next.unwrap_or("done")}))
            }
            "cluster.job.files" => {
                if let Some(paths) = args["paths"].as_array() {
                    let mut files = Vec::new();
                    for path in paths {
                        let path = path.as_str().unwrap_or_default();
                        let name = path.strip_prefix("out/").unwrap_or(path);
                        let bytes = self.file(&job, name).ok_or_else(|| {
                            ApiError::bad_request("no file").with_reason("bad_paths")
                        })?;
                        let shown = if *self.bad_path.lock().unwrap() {
                            "out/../escape"
                        } else {
                            path
                        };
                        files.push(
                            json!({"path": shown, "sha": sha256_hex(&bytes), "size": bytes.len()}),
                        );
                    }
                    return Ok(json!({"files": files}));
                }
                let sha = args["sha"].as_str().unwrap_or_default();
                let from = args["from"].as_u64().unwrap_or(0) as usize;
                let manifest = self
                    .manifests
                    .lock()
                    .unwrap()
                    .get(&job)
                    .cloned()
                    .unwrap_or_default();
                let kinds: Vec<String> =
                    serde_json::from_value(manifest["kinds"].clone()).unwrap_or_default();
                let mut names: Vec<String> = kinds.iter().map(|k| format!("{k}.log")).collect();
                names.push(RESULT_FILE.into());
                let found = names
                    .iter()
                    .filter_map(|n| self.file(&job, n))
                    .find(|b| sha256_hex(b) == sha);
                let mut bytes = found.ok_or_else(|| ApiError::bad_request("no hash"))?;
                if *self.corrupt.lock().unwrap() {
                    bytes[0] ^= 1;
                }
                Ok(
                    json!({"data": base64(&bytes[from..]), "next": bytes.len(), "size": bytes.len()}),
                )
            }
            "workspace.remove" => Ok(json!({"removed": true})),
            _ => Err(ApiError::bad_request("unexpected op")),
        }
    }

    fn push(&self, node: &str, transfer: &str, _file: &Path) -> Result<(), ApiError> {
        if *self.push_fails.lock().unwrap() {
            return Err(ApiError::bad_request("push"));
        }
        self.pushed
            .lock()
            .unwrap()
            .push(format!("{node}:{transfer}"));
        Ok(())
    }
}

pub(crate) struct FakeBundler;

impl Bundler for FakeBundler {
    fn locks(&self, clone: &Path, sha: &str) -> Result<CheckLock, &'static str> {
        Ok(CheckLock {
            cargo: clone.ends_with("edits-the-lock").then(|| sha.to_string()),
            r#pub: clone
                .ends_with("edits-the-pub-lock")
                .then(|| sha.to_string()),
        })
    }

    fn bundle(
        &self,
        _clone: &Path,
        sha: &str,
        _base: &str,
        _job: &str,
        dest: &Path,
    ) -> Result<(), &'static str> {
        std::fs::write(dest, sha).map_err(|_| "bundle_failed")
    }
}

pub(crate) struct Rig {
    pub fleet: Arc<FakeFleet>,
    pub store: Arc<BotStore>,
    pub checks: NodeChecks,
    pub outputs: Arc<OutputStore>,
    pub dir: PathBuf,
}

pub(crate) fn temp(tag: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-bots-checks-{tag}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn rig(tag: &str, extra: &[(&str, bool)], marked: &[&str]) -> Rig {
    let fleet = FakeFleet::new(extra);
    let store = Arc::new(BotStore::in_memory_for_tests());
    for node in marked {
        let mark = Mark {
            node: (*node).into(),
            kind: MarkKind::Checks,
            at_once: 2,
        };
        store.set_mark(PERSONAL_ID, &mark, true, 1).unwrap();
    }
    let dir = temp(tag);
    let outputs = Arc::new(OutputStore::new(&dir));
    let checks = NodeChecks::new(
        store.clone(),
        fleet.clone(),
        outputs.clone(),
        Arc::new(FakeBundler),
        dir.join("bundles"),
        Arc::new(|| 1_000),
    )
    .with_poll(Duration::from_millis(1));
    Rig {
        fleet,
        store,
        checks,
        outputs,
        dir,
    }
}

pub(crate) fn request(kinds: Vec<CheckKind>) -> CheckRequest {
    let test = kinds
        .iter()
        .any(|k| matches!(k, CheckKind::ReproMain | CheckKind::ReproBranch))
        .then(|| notchling_work::bots::proof::CheckTest {
            kind: notchling_work::bots::proof::TestKind::Cargo,
            package: "notchling-engine".into(),
            filter: "marks".into(),
        });
    CheckRequest {
        item: BuildItem {
            organization: PERSONAL_ID.into(),
            project: "p".into(),
            item: "w1".into(),
            run: Some("r1".into()),
        },
        repo: "o/r".into(),
        clone: PathBuf::from("/nonexistent"),
        attempt: 1,
        only: None,
        manifest: CheckV1 {
            job: "chk-1".into(),
            sha: "a".repeat(40),
            base: "b".repeat(40),
            kinds,
            test,
            timeout_s: 60,
            lock: CheckLock {
                cargo: None,
                r#pub: None,
            },
        },
    }
}

#[test]
fn a_check_runs_on_the_marked_node_and_its_logs_come_home_with_trust_bot() {
    let r = rig("done", &[("w1", true)], &["w1"]);
    let out = r.checks.check(request(vec![CheckKind::Full])).unwrap();
    let ChecksResult::Completed {
        node,
        result,
        outputs,
    } = out
    else {
        panic!("{out:?}")
    };
    assert_eq!(node, "w1");
    assert_eq!(result.steps[0].result, CheckResult::Pass);
    assert_eq!(outputs.len(), 1);
    assert_eq!(*r.fleet.pushed.lock().unwrap(), ["w1:chk-1"]);
    let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].state.as_str(), rows[0].node.as_deref()),
        ("passed", Some("w1"))
    );
    let n = notchling_work::bots::outputs::parse_id(&outputs[0]).unwrap();
    let row = r.store.output(n).unwrap().unwrap();
    assert_eq!(row.trust, Trust::Bot.as_str());
    assert_eq!(r.outputs.read(&row.sha).unwrap(), b"log of full\n");
    assert_eq!(r.fleet.ops_called("workspace.remove").len(), 1);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn the_start_call_carries_only_the_manifest_and_the_job_as_transfer() {
    let r = rig("start", &[("w1", true)], &["w1"]);
    r.checks.check(request(vec![CheckKind::Full])).unwrap();
    let started = r.fleet.ops_called(NODE_CHECK_START);
    assert_eq!(started.len(), 1);
    let keys: Vec<_> = started[0].2.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["manifest", "transfer"]);
    assert_eq!(started[0].2["transfer"], "chk-1");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn no_machine_without_a_mark_an_online_worker_or_the_tools() {
    let none = rig("nomark", &[("w1", true)], &[]);
    assert_eq!(
        none.checks.check(request(vec![CheckKind::Full])).unwrap(),
        ChecksResult::NoMachine
    );
    let rows = none
        .store
        .checks(PERSONAL_ID, "w1", None, None, 10)
        .unwrap();
    assert_eq!(rows[0].state, "no_machine");
    let offline = rig("offline", &[("w1", false)], &["w1"]);
    assert_eq!(
        offline
            .checks
            .check(request(vec![CheckKind::Full]))
            .unwrap(),
        ChecksResult::NoMachine
    );
    let flutter = rig("flutter", &[("w1", true)], &["w1"]);
    assert_eq!(
        flutter
            .checks
            .check(request(vec![CheckKind::Flutter]))
            .unwrap(),
        ChecksResult::NoMachine
    );
    assert!(flutter.fleet.ops_called(NODE_CHECK_START).is_empty());
    let mac = rig("mac", &[], &["mac"]);
    assert_eq!(
        mac.checks.check(request(vec![CheckKind::Full])).unwrap(),
        ChecksResult::NoMachine
    );
    for r in [none, offline, flutter, mac] {
        let _ = std::fs::remove_dir_all(&r.dir);
    }
}

#[test]
fn a_pinned_check_goes_only_to_the_named_machine() {
    let r = rig("pinned", &[("w1", true), ("w2", true)], &["w1", "w2"]);
    let mut pinned = request(vec![CheckKind::ReproMain]);
    pinned.only = Some("w2".into());
    let out = r.checks.check(pinned).unwrap();
    let ChecksResult::Completed { node, .. } = out else {
        panic!("{out:?}")
    };
    assert_eq!(node, "w2");
    assert_eq!(*r.fleet.pushed.lock().unwrap(), ["w2:chk-1"]);
    let elsewhere = rig("pinned-away", &[("w1", true), ("w2", false)], &["w1", "w2"]);
    let mut pinned = request(vec![CheckKind::ReproMain]);
    pinned.only = Some("w2".into());
    assert_eq!(
        elsewhere.checks.check(pinned).unwrap(),
        ChecksResult::NoMachine
    );
    assert!(elsewhere.fleet.ops_called(NODE_CHECK_START).is_empty());
    assert!(elsewhere.fleet.pushed.lock().unwrap().is_empty());
    for r in [r, elsewhere] {
        let _ = std::fs::remove_dir_all(&r.dir);
    }
}

#[test]
fn a_no_machine_row_is_replaced_when_a_node_is_found_later() {
    let r = rig("later", &[("w1", true)], &[]);
    assert_eq!(
        r.checks.check(request(vec![CheckKind::Full])).unwrap(),
        ChecksResult::NoMachine
    );
    let mark = Mark {
        node: "w1".into(),
        kind: MarkKind::Checks,
        at_once: 1,
    };
    r.store.set_mark(PERSONAL_ID, &mark, true, 2).unwrap();
    assert!(matches!(
        r.checks.check(request(vec![CheckKind::Full])).unwrap(),
        ChecksResult::Completed { .. }
    ));
    let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 10).unwrap();
    assert_eq!((rows.len(), rows[0].state.as_str()), (1, "passed"));
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_lost_job_gets_one_free_retry_under_a_new_job_name() {
    let r = rig("lost", &[("w1", true)], &["w1"]);
    r.fleet
        .script
        .lock()
        .unwrap()
        .insert("chk-1".into(), VecDeque::from(["running", "lost"]));
    let out = r.checks.check(request(vec![CheckKind::Full])).unwrap();
    assert!(matches!(out, ChecksResult::Completed { .. }), "{out:?}");
    assert_eq!(r.fleet.ops_called(NODE_CHECK_START).len(), 2);
    assert_eq!(*r.fleet.pushed.lock().unwrap(), ["w1:chk-1", "w1:chk-1-r"]);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_first_job_reserves_space_for_the_validated_retry_suffix() {
    let r = rig("retry-length", &[("w1", true)], &["w1"]);
    let mut req = request(vec![CheckKind::Full]);
    for size in [63, 64] {
        req.manifest.job = "x".repeat(size);
        assert_eq!(
            r.checks.check(req.clone()).unwrap_err().reason,
            "bad_manifest"
        );
    }
    assert!(r.fleet.ops_called(NODE_CHECK_START).is_empty());
    req.manifest.job = "x".repeat(62);
    r.fleet
        .script
        .lock()
        .unwrap()
        .insert(req.manifest.job.clone(), VecDeque::from(["lost"]));
    assert!(matches!(
        r.checks.check(req).unwrap(),
        ChecksResult::Completed { .. }
    ));
    let started = r.fleet.ops_called(NODE_CHECK_START);
    let retried: CheckV1 = serde_json::from_value(started[1].2["manifest"].clone()).unwrap();
    assert_eq!(retried.job, format!("{}-r", "x".repeat(62)));
    assert_eq!(retried.validate(), Ok(()));
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn two_lost_jobs_leave_the_row_lost_and_retry_only_once() {
    let r = rig("lost2", &[("w1", true)], &["w1"]);
    let mut script = r.fleet.script.lock().unwrap();
    script.insert("chk-1".into(), VecDeque::from(["lost"]));
    script.insert("chk-1-r".into(), VecDeque::from(["lost"]));
    drop(script);
    assert_eq!(
        r.checks.check(request(vec![CheckKind::Full])).unwrap(),
        ChecksResult::Lost
    );
    assert_eq!(r.fleet.ops_called(NODE_CHECK_START).len(), 2);
    let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 10).unwrap();
    assert_eq!(rows[0].state, "lost");
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_cancel_waits_for_worker_confirmation_without_a_retry() {
    let r = rig("cancel", &[("w1", true)], &["w1"]);
    r.fleet
        .script
        .lock()
        .unwrap()
        .insert("chk-1".into(), VecDeque::from(["running", "done"]));
    let cancel = crate::bots_recipe::CancelToken::new();
    cancel.cancel();
    assert_eq!(
        r.checks
            .check_until(request(vec![CheckKind::Full]), &cancel)
            .unwrap(),
        ChecksResult::Lost
    );
    assert_eq!(r.fleet.ops_called(NODE_CHECK_START).len(), 1);
    assert_eq!(r.fleet.ops_called(NODE_CHECK_STOP).len(), 1);
    assert_eq!(r.fleet.ops_called(NODE_CHECK_STATUS).len(), 1);
    assert_eq!(r.store.running_checks("w1").unwrap(), 0);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_cancel_sends_a_stop_and_releases_only_after_the_node_confirms() {
    let r = rig("stopsent", &[("w1", true)], &["w1"]);
    *r.fleet.stop_ignored.lock().unwrap() = true;
    r.fleet.script.lock().unwrap().insert(
        "chk-1".into(),
        VecDeque::from(["running", "running", "stopped"]),
    );
    let cancel = crate::bots_recipe::CancelToken::new();
    cancel.cancel();
    assert_eq!(
        r.checks
            .check_until(request(vec![CheckKind::Full]), &cancel)
            .unwrap(),
        ChecksResult::Lost
    );
    let ops: Vec<String> = r
        .fleet
        .calls
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.1.clone())
        .filter(|op| op != "cluster.push" && op != NODE_CHECK_TOOLS)
        .collect();
    let stop = ops
        .iter()
        .position(|op| op == NODE_CHECK_STOP)
        .expect("stop sent");
    let removed = ops
        .iter()
        .rposition(|op| op == "workspace.remove")
        .expect("removed");
    let confirmed = ops
        .iter()
        .rposition(|op| op == NODE_CHECK_STATUS)
        .expect("status");
    assert!(stop < confirmed && confirmed < removed, "{ops:?}");
    assert_eq!(r.fleet.ops_called(NODE_CHECK_STATUS).len(), 3);
    assert_eq!(r.fleet.ops_called(NODE_CHECK_STOP).len(), 1);
    assert_eq!(r.store.running_checks("w1").unwrap(), 0);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn an_unconfirmed_cancel_leaves_no_running_row() {
    let r = rig("unconfirmed", &[("w1", true)], &["w1"]);
    r.fleet
        .script
        .lock()
        .unwrap()
        .insert("chk-1".into(), VecDeque::from(["running", "lost"]));
    *r.fleet.stop_ignored.lock().unwrap() = true;
    let cancel = crate::bots_recipe::CancelToken::new();
    cancel.cancel();
    let failed = r
        .checks
        .check_until(request(vec![CheckKind::Full]), &cancel)
        .unwrap_err();
    assert_eq!(failed.reason, "worker_unconfirmed");
    assert_eq!(r.store.running_checks("w1").unwrap(), 0);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn an_unconfirmed_cancel_holds_the_workers_place_until_the_job_deadline() {
    let r = rig("unconfirmed-hold", &[("w1", true)], &["w1"]);
    r.fleet
        .script
        .lock()
        .unwrap()
        .insert("chk-1".into(), VecDeque::from(["running", "lost"]));
    *r.fleet.stop_ignored.lock().unwrap() = true;
    let cancel = crate::bots_recipe::CancelToken::new();
    cancel.cancel();
    let failed = r
        .checks
        .check_until(request(vec![CheckKind::Full]), &cancel)
        .unwrap_err();
    assert_eq!(failed.reason, "worker_unconfirmed");
    assert_eq!(r.store.busy_checks("w1", 0).unwrap(), 1);
    assert_eq!(r.store.busy_checks("w1", i64::MAX).unwrap(), 0);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_held_place_is_freed_once_the_node_says_the_job_stopped() {
    let r = rig("unconfirmed-freed", &[("w1", true)], &["w1"]);
    r.fleet
        .script
        .lock()
        .unwrap()
        .insert("chk-1".into(), VecDeque::from(["running", "lost"]));
    *r.fleet.stop_ignored.lock().unwrap() = true;
    let cancel = crate::bots_recipe::CancelToken::new();
    cancel.cancel();
    r.checks
        .check_until(request(vec![CheckKind::Full]), &cancel)
        .unwrap_err();
    assert_eq!(r.checks.free_stopped_holds(), 0);
    assert_eq!(r.store.busy_checks("w1", 1_000).unwrap(), 1);
    r.fleet
        .script
        .lock()
        .unwrap()
        .insert("chk-1".into(), VecDeque::from(["stopped"]));
    assert_eq!(r.checks.free_stopped_holds(), 1);
    assert_eq!(r.store.busy_checks("w1", 1_000).unwrap(), 0);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_node_that_stops_answering_is_lost() {
    let r = rig("silent", &[("w1", true)], &["w1"]);
    *r.fleet.status_fails.lock().unwrap() = true;
    assert_eq!(
        r.checks.check(request(vec![CheckKind::Full])).unwrap(),
        ChecksResult::Lost
    );
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_file_whose_bytes_do_not_match_its_hash_is_refused() {
    let r = rig("hash", &[("w1", true)], &["w1"]);
    *r.fleet.corrupt.lock().unwrap() = true;
    let err = r.checks.check(request(vec![CheckKind::Full])).unwrap_err();
    assert_eq!(err.reason, "files_failed");
    let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 10).unwrap();
    assert_eq!(rows[0].state, "failed");
    assert!(r.store.outputs_of_run("r1").unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_path_outside_out_in_the_manifest_is_refused() {
    let r = rig("path", &[("w1", true)], &["w1"]);
    *r.fleet.bad_path.lock().unwrap() = true;
    let err = r.checks.check(request(vec![CheckKind::Full])).unwrap_err();
    assert_eq!(err.reason, "files_failed");
    assert!(r.store.outputs_of_run("r1").unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_failed_step_marks_the_row_failed_and_a_repro_is_kept() {
    let r = rig("repro", &[("w1", true)], &["w1"]);
    *r.fleet.outcome.lock().unwrap() = Some(CheckResult::Fail);
    let out = r
        .checks
        .check(request(vec![CheckKind::ReproMain, CheckKind::ReproBranch]))
        .unwrap();
    let ChecksResult::Completed { result, .. } = out else {
        panic!()
    };
    assert!(result.repro.is_some());
    let rows = r.store.checks(PERSONAL_ID, "w1", None, None, 10).unwrap();
    assert!(rows.iter().all(|row| row.state == "failed"));
    assert_eq!(rows.len(), 2);
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_bad_manifest_is_refused_before_any_node_is_asked() {
    let r = rig("manifest", &[("w1", true)], &["w1"]);
    let mut bad = request(vec![CheckKind::Full]);
    bad.manifest.job = "../x".into();
    assert_eq!(r.checks.check(bad).unwrap_err().reason, "bad_manifest");
    assert!(r
        .fleet
        .calls
        .lock()
        .unwrap()
        .iter()
        .all(|c| c.1 == NODE_CHECK_TOOLS));
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_failed_push_is_a_lost_check_with_the_job_cleaned_up() {
    let r = rig("push", &[("w1", true)], &["w1"]);
    *r.fleet.push_fails.lock().unwrap() = true;
    assert_eq!(
        r.checks.check(request(vec![CheckKind::Full])).unwrap(),
        ChecksResult::Lost
    );
    assert!(!r.fleet.ops_called("workspace.remove").is_empty());
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn the_probe_needs_a_mark_and_runs_only_the_self_test() {
    let r = rig("probe", &[("w1", true)], &["w1"]);
    let err = r.checks.probe(PERSONAL_ID, "other").unwrap_err();
    assert_eq!(crate::setup_testkit::reason_of(&err), "not_marked");
    *r.fleet.outcome.lock().unwrap() = Some(CheckResult::Pass);
    let out = r.checks.probe(PERSONAL_ID, "w1").unwrap();
    assert_eq!(out["passed"], true, "{out}");
    let started = r.fleet.ops_called(NODE_CHECK_START);
    assert_eq!(started[0].2["manifest"]["kinds"], json!(["self_test"]));
    assert!(started[0].2.get("transfer").is_none());
    assert!(r.fleet.pushed.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_real_bundle_clones_with_the_head_and_base_branches_the_runner_expects() {
    use crate::cluster_workspace_testkit::{git_in, Isolated};
    let dir = temp("bundle");
    let home = dir.join("home");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&home).unwrap();
    git_in(
        &home,
        None,
        &["init", "-q", "-b", "main", repo.to_str().unwrap()],
    );
    let mut shas = Vec::new();
    for n in 0..2 {
        std::fs::write(repo.join("f.txt"), format!("{n}\n")).unwrap();
        git_in(&home, Some(&repo), &["add", "f.txt"]);
        shas.push(fixture_commit(
            &home,
            &repo,
            shas.last().map(String::as_str),
        ));
    }
    let bundler = GitBundler::new(Arc::new(Isolated::new(home.clone())), dir.join("work"));
    let file = dir.join("code.bundle");
    bundler
        .bundle(&repo, &shas[1], &shas[0], "job-1", &file)
        .unwrap();
    assert!(!dir.join("work").join("job-1.bundle-work").exists());
    let clone = dir.join("clone");
    git_in(
        &home,
        None,
        &[
            "clone",
            "-q",
            file.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let head = git_in(&home, Some(&clone), &["rev-parse", "origin/notchling-head"]);
    let base = git_in(&home, Some(&clone), &["rev-parse", "origin/notchling-base"]);
    assert_eq!(head.trim(), shas[1]);
    assert_eq!(base.trim(), shas[0]);
    assert_eq!(
        bundler
            .bundle(&repo, &"f".repeat(40), &shas[0], "job-2", &file)
            .unwrap_err(),
        "head_missing"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

pub(crate) fn fixture_commit(home: &Path, repo: &Path, parent: Option<&str>) -> String {
    use crate::cluster_workspace_testkit::git_in;
    let tree = git_in(home, Some(repo), &["write-tree"]);
    let mut args = vec!["commit-tree", &tree, "-m", "fixture"];
    if let Some(parent) = parent {
        args.extend(["-p", parent]);
    }
    let revision = git_in(home, Some(repo), &args);
    git_in(home, Some(repo), &["update-ref", "HEAD", &revision]);
    revision
}

#[test]
fn the_sent_manifest_hashes_lockfile_bytes_at_the_checked_commit() {
    use crate::cluster_workspace_testkit::{git_in, Isolated};
    let mut r = rig("commit-locks", &[("w1", true)], &["w1"]);
    let home = r.dir.join("home");
    let repo = r.dir.join("repo");
    std::fs::create_dir_all(&home).unwrap();
    git_in(
        &home,
        None,
        &["init", "-q", "-b", "main", repo.to_str().unwrap()],
    );
    let base = fixture_commit(&home, &repo, None);
    let cargo = b"cargo\r\n\xff\n";
    let pub_lock = b"pub\n";
    std::fs::write(repo.join("Cargo.lock"), cargo).unwrap();
    std::fs::create_dir_all(repo.join("apps/flutter")).unwrap();
    std::fs::write(repo.join("apps/flutter/pubspec.lock"), pub_lock).unwrap();
    git_in(&home, Some(&repo), &["add", "-A"]);
    let head = fixture_commit(&home, &repo, Some(&base));
    std::fs::write(repo.join("Cargo.lock"), "different").unwrap();
    git_in(&home, Some(&repo), &["add", "Cargo.lock"]);
    fixture_commit(&home, &repo, Some(&head));
    r.checks.bundler = Arc::new(GitBundler::new(
        Arc::new(Isolated::new(home)),
        r.dir.join("work"),
    ));
    let mut req = request(vec![CheckKind::Full]);
    req.clone = repo;
    req.manifest.sha = head;
    req.manifest.base = base;
    r.checks.check(req).unwrap();
    let started = r.fleet.ops_called(NODE_CHECK_START);
    assert_eq!(
        started[0].2["manifest"]["lock"],
        json!({"cargo": sha256_hex(cargo), "pub": sha256_hex(pub_lock)})
    );
    let _ = std::fs::remove_dir_all(&r.dir);
}

#[test]
fn a_mark_never_admits_a_worker_from_another_organization() {
    let r = rig("other-fleet", &[("w1", true)], &["w1"]);
    r.fleet.status.lock().unwrap()["members"][1]["organization"] = json!("elsewhere");
    assert!(!r.checks.machines(PERSONAL_ID).iter().any(|m| m.id == "w1"));
    assert!(r.checks.machines("elsewhere").iter().any(|m| m.id == "w1"));
}

#[test]
fn a_member_whose_organization_is_unknown_takes_no_ones_checks() {
    let r = rig("null-fleet", &[("w1", true)], &["w1"]);
    r.fleet.status.lock().unwrap()["members"][1]["organization"] = Value::Null;
    assert!(!r.checks.machines(PERSONAL_ID).iter().any(|m| m.id == "w1"));
    assert!(!r.checks.machines("elsewhere").iter().any(|m| m.id == "w1"));
}
