use super::*;
use crate::delegate::command::{run_with, Context, RecordTo};
use crate::delegate::plan_use::Plans;
use crate::delegate::pool::Pool;
use crate::delegate::record;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::{FakeHandle, FakeSpawner as AcpFake, Responder};
use crate::tools::codex::fake::FakeRun;
use serde_json::{json, Value};
use std::sync::Arc;

struct Nobody;

impl Pool for Nobody {
    fn accounts(&self, _: Tool, _: Instant) -> Vec<PoolAccount> {
        Vec::new()
    }
}

const CODEX: &str = r#"{"models":[{"slug":"gpt-6-astra","priority":1,"visibility":"list","supported_reasoning_levels":[{"effort":"xhigh"}]}]}"#;

const AGY: &str = "gemini-4-hydrogen-high\tH\ngemini-4-argon-high\tA\n";

const ROLES: &str = r#"{"codex":{"picks":[{"model":"gpt-6-astra","effort":"xhigh","roles":["code"]}]},"antigravity":{"picks":[{"model":"gemini-4-hydrogen","effort":"high","roles":["code"]}]}}"#;

fn stocked() -> Rig {
    stocked_with(AcpFake::new())
}

fn stocked_with(agy: AcpFake) -> Rig {
    let mut rig = rig(agy);
    std::fs::create_dir_all(&rig.deps.codex_home).unwrap();
    std::fs::write(rig.deps.codex_home.join("models_cache.json"), CODEX).unwrap();
    rig.deps.capture = Arc::new(|_, _| Some(AGY.to_string()));
    let file = rig.root.join("roles.json");
    std::fs::write(&file, ROLES).unwrap();
    rig.deps.catalog_file = Some(file);
    rig
}

fn writing(rig: &Rig, tool: Tool) -> Options {
    let mut options = rig.options(tool, "build this");
    options.write = true;
    options.session = Some("old".into());
    options
}

#[test]
fn a_stalled_job_with_no_other_account_moves_to_another_tool_the_role_allows() {
    let rig = stocked();
    let deadline = Instant::now() + Duration::from_secs(60);
    let Ok((next, prepared)) = other_tool(&writing(&rig, Tool::Agy), &rig.deps, deadline, true)
    else {
        panic!("a move");
    };
    assert_eq!(next.tool, Tool::Codex);
    assert_eq!(next.model.as_deref(), Some("gpt-6-astra"));
    assert_eq!(next.session, None);
    assert_eq!(next.prompt, "build this");
    assert!(!prepared.choice.no_room);
}

#[test]
fn a_job_that_could_not_be_ended_cleanly_or_is_stopped_does_not_move() {
    let rig = stocked();
    let deadline = Instant::now() + Duration::from_secs(60);
    let stalled_on = writing(&rig, Tool::Agy);
    assert!(other_tool(&stalled_on, &rig.deps, deadline, false).is_err());
    rig.deps.stop.store(true, Ordering::SeqCst);
    assert!(other_tool(&stalled_on, &rig.deps, deadline, true).is_err());
}

#[test]
fn a_role_with_only_the_stalled_tool_has_nowhere_to_move() {
    let mut rig = stocked();
    let file = rig.root.join("only-agy.json");
    std::fs::write(
        &file,
        r#"{"antigravity":{"picks":[{"model":"gemini-4-hydrogen","effort":"high","roles":["code"]}]}}"#,
    )
    .unwrap();
    rig.deps.catalog_file = Some(file);
    let deadline = Instant::now() + Duration::from_secs(60);
    assert!(other_tool(&writing(&rig, Tool::Agy), &rig.deps, deadline, true).is_err());
}

#[test]
fn a_job_that_is_neither_a_write_nor_a_review_restarts_on_another_account_only() {
    let rig = stocked();
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut options = writing(&rig, Tool::Agy);
    options.write = false;
    options.out = Some(rig.root.join("out").display().to_string());
    assert!(other_tool(&options, &rig.deps, deadline, true).is_err());
}

fn moved_to_codex(account: Option<&str>) -> record::Delegation {
    let responder: Responder = Arc::new(|message: &Value, handle: &FakeHandle| {
        let id = message["id"].clone();
        let reply =
            |result: Value| handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        match message.get("method").and_then(Value::as_str) {
            Some("initialize") => reply(json!({})),
            Some("session/new") => reply(json!({"sessionId": "s9", "configOptions": []})),
            _ => {}
        }
    });
    let mut rig = stocked_with(AcpFake::with_responder(responder));
    rig.deps.plans = account.map(|id| Plans {
        pool: Arc::new(Nobody),
        account: Some(id.into()),
    });
    rig.codex.push(FakeRun::ok(&[
        r#"{"type":"thread.started","thread_id":"019e-s1"}"#,
        r#"{"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"Built."}}"#,
        r#"{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1}}"#,
    ]));
    let dir = rig.root.join("data/delegations");
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: Some(RecordTo {
            dir: &dir,
            parent_session: "parent-1",
            parent_cwd: "/work/app",
            pid: std::process::id(),
        }),
    };
    let watch = Watch {
        tick: Duration::from_millis(10),
        ..Watch::real(None)
    };
    let args: Vec<String> = [
        "agy",
        "--write",
        "--no-checks",
        "--stall",
        "0.005",
        "--timeout",
        "60",
        "--",
        "build this",
    ]
    .map(String::from)
    .to_vec();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_with(&args, &ctx, rig.deps.clone(), &watch, &mut out, &mut err);
    let out = String::from_utf8_lossy(&out).into_owned();
    assert_eq!(code, 0, "{out} {}", String::from_utf8_lossy(&err));
    assert_eq!(rig.codex.specs().len(), 1, "the job moved: {out}");
    let mut records = record::read_all(&dir);
    assert_eq!(records.len(), 1, "{records:?}");
    records.remove(0)
}

#[test]
fn the_model_of_a_stalled_run_that_moved_to_another_tool_stays_a_writer() {
    let job = moved_to_codex(None);
    assert!(job.earlier.unknown, "{job:?}");
}

#[test]
fn a_job_that_moved_to_another_tool_leaves_its_old_account_behind() {
    let job = moved_to_codex(Some("ag-1"));
    assert_eq!((&job.account, &job.account_label), (&None, &None));
    assert_eq!(job.earlier_plans[0].account, "ag-1");
}

fn only_claude_is_left(rig: &Rig) {
    let mut store = crate::settings::Settings::open(&rig.deps.settings_file().unwrap()).unwrap();
    store.set("delegateCodex", json!(false)).unwrap();
    store.set("delegateClaudeAccounts", json!(["a"])).unwrap();
    let picks = "code.antigravity=gemini-4-hydrogen high; code.claude=opus high";
    store.set("costPicks", json!(picks)).unwrap();
}

fn claude_seat() -> crate::delegate::deps::ClaudeTarget {
    crate::delegate::deps::ClaudeTarget {
        account: "acct-1".into(),
        email: "b***@x***.com".into(),
        masked: true,
        config_dir: Some("lanes/b".into()),
        job: "job-1".into(),
        reason: None,
    }
}

#[test]
fn a_stalled_job_moves_only_to_a_tool_that_can_run_it() {
    let mut rig = stocked();
    only_claude_is_left(&rig);
    let deadline = Instant::now() + Duration::from_secs(60);
    let stalled_on = writing(&rig, Tool::Agy);
    assert!(other_tool(&stalled_on, &rig.deps, deadline, true).is_err());
    rig.deps.claude_target = Some(claude_seat());
    let Ok((next, _)) = other_tool(&stalled_on, &rig.deps, deadline, true) else {
        panic!("a seat");
    };
    assert_eq!(next.tool, Tool::Claude);
}

const REVIEWERS: &str = r#"{"codex":{"picks":[{"model":"gpt-6-astra","effort":"xhigh","roles":["review"]}]},"antigravity":{"picks":[{"model":"gemini-4-hydrogen","effort":"high","roles":["review"]}]}}"#;

#[test]
fn a_stalled_review_never_moves_to_the_tool_that_may_have_written_the_code() {
    let mut rig = stocked();
    std::fs::write(rig.deps.catalog_file.as_ref().unwrap(), REVIEWERS).unwrap();
    rig.deps.new_choice = true;
    let deadline = Instant::now() + Duration::from_secs(60);
    let review = rig.options(Tool::Agy, "review this");
    let mut moved_to = |chat: Tool| {
        rig.deps.caller_tool = Some(chat);
        let moved = other_tool(&review, &rig.deps, deadline, true);
        moved.ok().map(|(next, _)| next.tool)
    };
    assert_eq!(moved_to(Tool::Claude), Some(Tool::Codex));
    assert_eq!(moved_to(Tool::Codex), None, "it may be the writer");
}

fn silent() -> Responder {
    Arc::new(|message: &Value, handle: &FakeHandle| {
        let id = message["id"].clone();
        let reply =
            |result: Value| handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        match message.get("method").and_then(Value::as_str) {
            Some("initialize") => reply(json!({})),
            Some("session/new") => reply(json!({"sessionId": "s9", "configOptions": []})),
            _ => {}
        }
    })
}

fn said(rig: &Rig, args: &str) -> crate::delegate::outcome::Outcome {
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: None,
    };
    let watch = Watch {
        tick: Duration::from_millis(10),
        ..Watch::real(None)
    };
    let args: Vec<String> = args.split(' ').map(String::from).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run_with(&args, &ctx, rig.deps.clone(), &watch, &mut out, &mut err);
    let out = String::from_utf8_lossy(&out).into_owned();
    crate::delegate::outcome::from_json(&out).expect("an outcome")
}

const STALLING: &str = "agy --write --no-checks --json --stall 0.005 --timeout 60 -- build";

fn runs_out_while_silent(source: quota::Source) -> Responder {
    let quiet = silent();
    Arc::new(move |message: &Value, handle: &FakeHandle| {
        if message.get("method").and_then(Value::as_str) == Some("session/new") {
            let hit = quota::detect("You've hit your usage limit.").expect("a limit");
            quota::mark_out(&source, Tool::Agy, Some("gemini-4-hydrogen"), &hit);
        }
        quiet(message, handle);
    })
}

#[test]
fn a_job_that_stalled_with_its_limit_used_up_is_marked() {
    let source = quota::Source {
        dir: crate::delegate::test_support::scratch("stall-limit"),
        clock: now_secs,
    };
    let mut rig = stocked_with(AcpFake::with_responder(runs_out_while_silent(
        source.clone(),
    )));
    only_claude_is_left(&rig);
    rig.deps.quota = Some(source);
    let said = said(&rig, STALLING);
    assert!(said.quiet_secs.is_some(), "{said:?}");
    assert!(said.limit_used_up, "{said:?}");
}

#[test]
fn a_job_its_limit_stopped_is_marked() {
    let rig = stocked();
    let limit = r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit."}}"#;
    rig.codex.push(FakeRun::ok(&[limit]).exiting(1));
    let said = said(&rig, "codex --no-checks --json --timeout 60 -- build");
    assert!(said.limit_used_up, "{said:?}");
}

#[test]
fn a_job_that_stalled_ran_even_when_no_other_tool_takes_it() {
    let rig = stocked_with(AcpFake::with_responder(silent()));
    only_claude_is_left(&rig);
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: None,
    };
    let watch = Watch {
        tick: Duration::from_millis(10),
        ..Watch::real(None)
    };
    let args: Vec<String> = "agy --write --no-checks --json --stall 0.005 --timeout 60 -- build"
        .split(' ')
        .map(String::from)
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_with(&args, &ctx, rig.deps.clone(), &watch, &mut out, &mut err);
    let out = String::from_utf8_lossy(&out).into_owned();
    assert_ne!(code, 0, "{out}");
    let said = crate::delegate::outcome::from_json(&out).expect("an outcome");
    assert!(said.quiet_secs.is_some(), "{out}");
    assert!(!said.limit_used_up, "{out}");
    assert!(!said.never_started(), "{out}");
    assert!(!out.contains("notchling delegate claude"), "{out}");
}
