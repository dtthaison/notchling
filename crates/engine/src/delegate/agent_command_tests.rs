use super::*;
use crate::delegate::agent_target::ENDPOINTS_FILE;
use crate::delegate::command::RecordTo;
use crate::delegate::test_support::{rig, Rig};
use crate::settings::keys::DELEGATE_AGENT;
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::{FakeRun, FakeSpawner};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::Arc;

const RESULT: &str =
    r#"{"session":"ag-1","text":"Done.","usage":{"input":1,"output":1},"denied":0,"denials":[]}"#;

fn saved(rig: &Rig) {
    std::fs::write(
        rig.root.join(ENDPOINTS_FILE),
        json!({"version": 1, "endpoints": [{"name": "local"}]}).to_string(),
    )
    .expect("endpoint list");
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn job(write: bool) -> Vec<String> {
    let mut args = vec!["--endpoint", "local", "--model", "m", "--json"];
    if write {
        args.push("--write");
    }
    args.extend(["--", "fix"]);
    strings(&args)
}

fn context<'a>(rig: &'a Rig, record: Option<RecordTo<'a>>) -> Context<'a> {
    Context {
        cwd: &rig.folder,
        home: None,
        depth: None,
        record,
    }
}

fn counted_checks(rig: &mut Rig, answer: Option<Ended>) -> Arc<AtomicUsize> {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    rig.deps.end_checks = Some(Arc::new(
        move |_folder: &Path, _left: std::time::Duration, _stop: &AtomicBool| {
            counted.fetch_add(1, Ordering::SeqCst);
            answer.clone()
        },
    ));
    calls
}

#[test]
fn the_agent_switch_off_refuses_before_anything_runs() {
    let rig = rig(AcpFake::new());
    saved(&rig);
    let settings = rig.deps.settings_file().expect("settings file");
    crate::settings::Settings::open(&settings)
        .expect("settings")
        .set(DELEGATE_AGENT, json!(false))
        .expect("switch off");
    let spawner = FakeSpawner::new();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &job(false),
        &context(&rig, None),
        &rig.deps,
        &spawner,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 1);
    assert!(spawner.specs().is_empty());
    let v: Value = serde_json::from_slice(&out).expect("json");
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"], switches::agent_refusal());
}

#[test]
fn a_write_job_runs_the_end_checks_and_fails_on_red() {
    let mut rig = rig(AcpFake::new());
    saved(&rig);
    let calls = counted_checks(&mut rig, Some(Ended::Failed("Checks failed: unit".into())));
    let spawner = FakeSpawner::new();
    spawner.push(FakeRun::ok(&[RESULT]));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &job(true),
        &context(&rig, None),
        &rig.deps,
        &spawner,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let v: Value = serde_json::from_slice(&out).expect("json");
    assert_eq!(v["code"], CHECKS_FAILED);
    assert_eq!(v["error"], "Checks failed: unit");
}

#[test]
fn a_read_only_job_or_no_checks_skips_the_end_checks() {
    let mut rig = rig(AcpFake::new());
    saved(&rig);
    let calls = counted_checks(&mut rig, Some(Ended::Failed("never".into())));
    let spawner = FakeSpawner::new();
    spawner.push(FakeRun::ok(&[RESULT]));
    spawner.push(FakeRun::ok(&[RESULT]));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run(
            &job(false),
            &context(&rig, None),
            &rig.deps,
            &spawner,
            &mut out,
            &mut err
        ),
        0
    );
    let mut no_checks = job(true);
    no_checks.insert(0, "--no-checks".into());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        run(
            &no_checks,
            &context(&rig, None),
            &rig.deps,
            &spawner,
            &mut out,
            &mut err
        ),
        0
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_recorded_job_is_listed_as_an_agent_delegation() {
    let rig = rig(AcpFake::new());
    saved(&rig);
    let records = rig.root.join("records");
    std::fs::create_dir_all(&records).expect("records folder");
    let spawner = FakeSpawner::new();
    spawner.push(FakeRun::ok(&[RESULT]));
    let cwd = rig.folder.to_string_lossy().into_owned();
    let to = RecordTo {
        dir: &records,
        parent_session: "parent-1",
        parent_cwd: &cwd,
        pid: std::process::id(),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &job(false),
        &context(&rig, Some(to)),
        &rig.deps,
        &spawner,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0);
    let saved: Vec<Delegation> = std::fs::read_dir(&records)
        .expect("records")
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path()).ok())
        .filter_map(|text| serde_json::from_str(&text).ok())
        .collect();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].tool, AgentCli::NAME);
    assert_eq!(saved[0].parent_session, "parent-1");
    assert_eq!(saved[0].session.as_deref(), Some("ag-1"));
    assert!(saved[0].ended.is_some());
}

#[test]
fn a_write_job_is_recorded_on_the_branch_it_ends_on() {
    let rig = rig(AcpFake::new());
    saved(&rig);
    let records = rig.root.join("records");
    std::fs::create_dir_all(&records).expect("records folder");
    let folder = rig.folder.clone();
    git(&folder, &["init", "-q", "-b", "agent/before"]);
    git(&folder, &["commit", "-q", "--allow-empty", "-m", "one"]);
    let spawner = FakeSpawner::new();
    spawner.push(FakeRun::ok(&[RESULT]));
    let switched = folder.clone();
    spawner.on_spawn(Box::new(move || {
        git(&switched, &["checkout", "-q", "-b", "agent/after"]);
    }));
    let cwd = folder.to_string_lossy().into_owned();
    let to = RecordTo {
        dir: &records,
        parent_session: "parent-1",
        parent_cwd: &cwd,
        pid: std::process::id(),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        &job(true),
        &context(&rig, Some(to)),
        &rig.deps,
        &spawner,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let saved = crate::delegate::record::read_all(&records);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].branch.as_deref(), Some("agent/after"));
    assert_eq!(saved[0].earlier.branches, ["agent/before"]);
}

fn git(folder: &std::path::Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .stdout(std::process::Stdio::null())
        .status()
        .expect("git");
    assert!(done.success(), "git {args:?}");
}
