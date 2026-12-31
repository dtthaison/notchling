use super::DelegateFollowup;
use crate::cluster_dispatch_delegate::DelegateRunner;
use notchling_engine::delegate::options::{Options, Tool};
use notchling_engine::delegate::record::Delegation;
use notchling_local_api::{ops, Caller, ClientKind, ErrorCode, Tier};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Fake {
    records: Vec<Delegation>,
    runs: Mutex<Vec<Vec<String>>>,
}

impl DelegateRunner for Fake {
    fn run(&self, args: &[String]) -> (i32, String, String) {
        self.runs.lock().unwrap().push(args.to_vec());
        (0, "reply\n".into(), String::new())
    }

    fn records(&self) -> Arc<Vec<Delegation>> {
        Arc::new(self.records.clone())
    }
}

fn record(tool: Tool, session: &str, folder: Option<&str>) -> Delegation {
    let options = Options {
        tool,
        prompt: "Build it".into(),
        model: Some("m1".into()),
        effort: Some("high".into()),
        folder: folder.unwrap_or("/work").into(),
        out: None,
        write: false,
        map: false,
        session: None,
        timeout: Duration::from_secs(60),
        commands: Vec::new(),
    };
    let mut r = Delegation::new("parent", "/work", &options, 10.0, 7);
    r.session = Some(session.into());
    if folder.is_none() {
        r.folder = None;
    }
    r
}

fn rig(records: Vec<Delegation>) -> (DelegateFollowup, Arc<Fake>, std::path::PathBuf) {
    let fake = Arc::new(Fake {
        records,
        runs: Mutex::new(Vec::new()),
    });
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "nl-followup-ops-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let settings = dir.join("settings.json");
    (
        DelegateFollowup::new(settings.clone(), fake.clone()),
        fake,
        settings,
    )
}

fn call(group: &DelegateFollowup, args: Value) -> Result<Value, notchling_local_api::ApiError> {
    use crate::op_group::OpGroup;
    group.call(
        &Caller {
            tier: Tier::Agent,
            client: ClientKind::Cli,
            peer: None,
            pid: None,
        },
        ops::DELEGATE_FOLLOWUP,
        &args,
    )
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_op_is_an_agent_acting_op() {
    use crate::op_group::OpGroup;
    let (group, _, _) = rig(Vec::new());
    let spec = group.spec(ops::DELEGATE_FOLLOWUP).unwrap();
    assert_eq!(spec.tier, Tier::Agent);
    assert!(spec.acts);
    assert!(group.spec(ops::DELEGATE_BEGIN).is_none());
}

#[test]
fn it_resolves_the_job_record_into_a_delegate_call() {
    let (group, fake, _) = rig(vec![record(Tool::Agy, "s-1", Some("/work/x"))]);
    let reply = call(
        &group,
        json!({"job": "s-1", "text": "fix the test", "dryRun": true}),
    )
    .unwrap();
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["op"], "delegate.followup");
    assert_eq!(reply["would"], "run");
    assert_eq!(
        strings(&reply["args"]),
        [
            "agy",
            "--session",
            "s-1",
            "--model",
            "m1",
            "--effort",
            "high",
            "--folder",
            "/work/x",
            "--",
            "fix the test"
        ]
    );
    assert!(fake.runs.lock().unwrap().is_empty());
}

#[test]
fn a_missing_record_needs_a_tool() {
    let (group, _, _) = rig(Vec::new());
    let err = call(&group, json!({"job": "nope", "text": "go"})).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("--tool"), "{}", err.message);
    let reply = call(
        &group,
        json!({"job": "nope", "tool": "codex", "text": "go", "dryRun": true}),
    )
    .unwrap();
    assert_eq!(
        strings(&reply["args"]),
        ["codex", "--session", "nope", "--", "go"]
    );
}

#[test]
fn bad_arguments_are_bad_requests() {
    let (group, fake, _) = rig(vec![record(Tool::Agy, "s-1", Some("/work"))]);
    for args in [
        json!({}),
        json!({"job": "s-1"}),
        json!({"job": "s-1", "text": "  "}),
        json!({"job": "s-1", "text": 4}),
        json!({"job": "s-1", "text": "x", "flags": "--write"}),
        json!({"job": "s-1", "text": "x", "flags": ["--file", "/etc/hosts"]}),
        json!({"job": "s-1", "text": "x", "flags": ["--tool", "codex"]}),
        json!({"job": "s-1", "text": "x", "flags": ["--bogus"]}),
        json!({"job": "none", "text": "x", "tool": "gemini"}),
        json!({"job": "--write", "text": "x"}),
    ] {
        let err = call(&group, args.clone()).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{args}");
    }
    assert!(fake.runs.lock().unwrap().is_empty());
}

#[test]
fn a_log_is_trimmed_and_added_to_the_text() {
    let (group, _, _) = rig(vec![record(Tool::Agy, "s-1", Some("/work"))]);
    let mut log = String::new();
    for i in 0..2000 {
        log.push_str(&format!("line {i} fine\n"));
    }
    log.push_str("error: it broke\n");
    let reply = call(
        &group,
        json!({"job": "s-1", "text": "fix", "log": log, "dryRun": true}),
    )
    .unwrap();
    let args = strings(&reply["args"]);
    let prompt = args.last().unwrap();
    assert!(
        prompt.starts_with("fix\n\nLog:\n(trimmed log)\n"),
        "{prompt}"
    );
    assert!(prompt.contains("error: it broke"));
    assert!(prompt.len() < 13 * 1024);
}

#[test]
fn it_runs_the_resolved_call_like_a_delegate_and_reports_the_outcome() {
    let (group, fake, _) = rig(vec![record(Tool::Agy, "s-1", Some("/work"))]);
    let reply = call(
        &group,
        json!({"job": "s-1", "text": "more", "flags": ["--write", "--json"]}),
    )
    .unwrap();
    assert_eq!(reply["exit"], 0);
    assert_eq!(reply["out"], "reply\n");
    assert_eq!(reply["err"], "");
    let runs = fake.runs.lock().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0][0], "agy");
    assert!(runs[0].contains(&"--write".to_string()));
    assert_eq!(runs[0].last().unwrap(), "more");
    assert_eq!(strings(&reply["args"]), runs[0]);
}

#[test]
fn it_will_not_run_without_a_folder() {
    let (group, fake, _) = rig(vec![record(Tool::Agy, "s-1", None)]);
    let err = call(&group, json!({"job": "s-1", "text": "more"})).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("--folder"));
    call(
        &group,
        json!({"job": "s-1", "text": "more", "flags": ["--folder", "/work"]}),
    )
    .unwrap();
    assert_eq!(fake.runs.lock().unwrap().len(), 1);
}

#[test]
fn a_tool_that_is_switched_off_is_refused() {
    let (group, fake, settings) = rig(vec![record(Tool::Agy, "s-1", Some("/work"))]);
    let key = notchling_engine::delegate::switches::key_of(Tool::Agy);
    notchling_engine::settings::Settings::open(&settings)
        .unwrap()
        .set(key, json!(false))
        .unwrap();
    let err = call(&group, json!({"job": "s-1", "text": "more"})).unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
    assert!(fake.runs.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(settings.parent().unwrap());
}

#[test]
fn a_claude_job_resolves_with_a_dry_run_but_is_not_run_by_the_op() {
    let mut claude = record(Tool::Claude, "c-1", Some("/work"));
    claude.account = Some("a@b.c".into());
    let (group, fake, _) = rig(vec![claude]);
    let group = group.with_names(Arc::new(|_| Some("acct-1".to_string())));
    let reply = call(
        &group,
        json!({"job": "c-1", "text": "more", "dryRun": true}),
    )
    .unwrap();
    assert_eq!(strings(&reply["args"])[0], "claude");
    let err = call(&group, json!({"job": "c-1", "text": "more"})).unwrap_err();
    assert_eq!(err.code, ErrorCode::BadRequest);
    assert!(err.message.contains("dryRun"), "{}", err.message);
    assert!(fake.runs.lock().unwrap().is_empty());
}

#[test]
fn an_agent_follows_a_claude_job_by_the_opaque_id_of_its_account() {
    let mut job = record(Tool::Claude, "s-1", Some("/work"));
    job.account = Some("ana@example.com".into());
    let mut off = record(Tool::Claude, "s-2", Some("/work"));
    off.account = Some("bea@example.com".into());
    let (group, _, _) = rig(vec![job, off]);
    let group = group.with_names(Arc::new(|name| {
        (name == "ana@example.com").then(|| "acct-1".to_string())
    }));
    let ask = |job: &str| json!({"job": job, "text": "go on", "dryRun": true});
    let reply = call(&group, ask("s-1")).unwrap();
    let text = reply["args"].to_string();
    assert!(text.contains(r#""--account","acct-1""#), "{text}");
    assert!(!text.contains("example.com"), "{text}");
    let refused = call(&group, ask("s-2")).unwrap_err();
    assert!(refused.message.contains("--account auto"));
    assert!(!refused.message.contains("example.com"));
}
