use crate::acting_ops_tests::{app, PROMPT};
use crate::op_group::OpGroup;
use crate::outbox_courier::JobFiles;
use crate::outbox_testkit::{rig_with, Options, Rig, IDLE, T0};
use notchling_engine::outbox::{State, Why};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

const REFUSED: &[&str] = &[
    "Waking session 5de74ffd…",
    "Couldn't wake 5de74ffd — Workspace not trusted. Run `claude` in /w/app once and accept the trust prompt, then retry.",
];

const REASON: &str =
    "Workspace not trusted. Run `claude` in /w/app once and accept the trust prompt, then retry.";

const NOT_REFUSED: &str = "only a folder a new session was just refused";

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(r: &Rig, tag: &str) -> (Folder, String, String) {
    let base = std::env::temp_dir().join(format!("nl-untrusted-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let work = base.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut agent = r.files.row(IDLE).unwrap();
    agent.cwd = work.to_string_lossy().into_owned();
    agent.config_dir = Some(base.to_string_lossy().into_owned());
    let (cwd, dir) = (agent.cwd.clone(), base.to_string_lossy().into_owned());
    r.files.put(IDLE, agent);
    (Folder(base), cwd, dir)
}

fn trust_in(dir: &str, cwd: &str) {
    let real = std::fs::canonicalize(cwd).unwrap();
    let key = real.to_string_lossy().into_owned();
    let mut projects = serde_json::Map::new();
    projects.insert(key, json!({ "hasTrustDialogAccepted": true }));
    let file = json!({ "projects": projects });
    std::fs::write(PathBuf::from(dir).join(".claude.json"), file.to_string()).unwrap();
}

fn listed(r: &Rig, id: &str) -> Value {
    let list = r
        .ops
        .call(&app(), "outbox.list", &json!({"session": "job-idle"}))
        .unwrap();
    list.as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(id))
        .expect("the row is listed")
        .clone()
}

fn trust_refusal(r: &Rig, cwd: &str) -> String {
    r.acting
        .control(&app(), "folder.trust", &json!({"folder": cwd}))
        .unwrap_err()
        .message
}

#[test]
fn a_wake_refused_for_trust_waits_shows_the_folder_and_makes_it_trustable() {
    let r = rig_with(Options {
        screen: REFUSED,
        ..Options::default()
    });
    let (_keep, cwd, _dir) = folder(&r, "wait");
    assert!(trust_refusal(&r, &cwd).contains(NOT_REFUSED));
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let now = r.row(&row.id).expect("the message is kept");
    assert_eq!((now.state, now.why), (State::Waiting, None::<Why>));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "untrusted");
    assert_eq!(wire["error"], REASON);
    assert_eq!(wire["folder"], cwd.as_str());
    assert!(
        !trust_refusal(&r, &cwd).contains(NOT_REFUSED),
        "the trust op accepts the folder the wake was refused in"
    );
    let tried = r.attaches();
    for later in [1_000, 5_000, 6_000, 60_000, 600_000] {
        p.pass(r.at(T0 + later));
        assert_eq!(listed(&r, &row.id)["why"], "untrusted", "{later}ms in");
    }
    assert_eq!(
        r.attaches(),
        tried,
        "no new wake while the folder is untrusted"
    );
    assert_eq!(r.typed(), "");
}

#[test]
fn the_wake_runs_again_by_itself_once_the_folder_is_trusted() {
    let r = rig_with(Options {
        screen: REFUSED,
        ..Options::default()
    });
    let (_keep, cwd, dir) = folder(&r, "again");
    let row = r.send("job-idle", "is it green?");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(listed(&r, &row.id)["why"], "untrusted");
    trust_in(&dir, &cwd);
    r.show(PROMPT);
    p.pass(r.at(T0 + 6_000));
    assert!(r.typed().contains("is it green?"));
    assert_eq!(r.row(&row.id), None, "the reply went in");
}

#[test]
fn an_ended_job_refused_for_trust_waits_instead_of_counting_tries_to_a_stop() {
    let r = rig_with(Options::default());
    let (_keep, cwd, dir) = folder(&r, "ended");
    r.launched.refuses.store(true, Ordering::SeqCst);
    *r.launched.says.lock().unwrap() = REASON.to_string();
    r.files.set_state(IDLE, "done");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let wire = listed(&r, &row.id);
    assert_eq!(wire["why"], "untrusted");
    assert_eq!(wire["folder"], cwd.as_str());
    let runs = r.launched.runs.lock().unwrap().len();
    for n in 1..=10 {
        p.pass(r.at(T0 + n * 60_000));
    }
    assert_eq!(
        r.launched.runs.lock().unwrap().len(),
        runs,
        "no second respawn"
    );
    assert_eq!(r.row(&row.id).unwrap().state, State::Waiting);
    trust_in(&dir, &cwd);
    r.launched.refuses.store(false, Ordering::SeqCst);
    p.pass(r.at(T0 + 700_000));
    assert!(r.launched.runs.lock().unwrap().len() > runs);
}

#[test]
fn another_wake_reason_is_still_retried_on_the_backoff() {
    let r = rig_with(Options {
        screen: &[
            "Waking session 5de74ffd…",
            "Couldn't wake 5de74ffd — Can't open — this session is running in another terminal",
        ],
        ..Options::default()
    });
    let (_keep, _cwd, _dir) = folder(&r, "other");
    let row = r.send("job-idle", "hi");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    assert_eq!(listed(&r, &row.id)["why"], "wake");
    assert_eq!(listed(&r, &row.id).get("folder"), None);
}
