use super::*;
use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::{Delegate, ReviewRequest, Reviewer};
use crate::bots_review_real::{without_writer, MakeDeps, RealReviewer};
use crate::bots_verify::ReproError;
use crate::bots_verify_repro::agent::{AgentRun, AgentWriter};
use crate::bots_verify_repro::real::DelegateWriter;
use crate::bots_verify_repro::ReproWriter;
use crate::delegate_claude_cli::KEY as CLAUDE_ACCOUNTS;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::switches;
use notchling_engine::delegate::target::{keeps_tools_off, may_answer_outside_text};
use notchling_engine::sessions::own_runs::{is_own_run, VERIFY_ROOT};
use notchling_engine::settings::Settings;
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner};
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

const INIT: &str = r#"{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}"#;

fn pick(tool: &str, model: &str, effort: &str) -> Pick {
    (tool.into(), model.into(), effort.into())
}

fn folders(root: &Path) -> Folders {
    Folders {
        home: root.join("home"),
        codex_home: root.join("codex"),
        antigravity: root.join("agy"),
        claude_json: root.join("claude.json"),
        path: String::new(),
        network: false,
        continue_after_network: false,
        catalog_file: root.join("catalog.json"),
        quota_dir: Some(root.join("quota")),
    }
}

fn set_up(root: &Path, off: &[Tool]) {
    let mut settings = Settings::open(&root.join("settings.json")).unwrap();
    for tool in off {
        settings.set(switches::key_of(*tool), json!(false)).unwrap();
    }
    settings.set(CLAUDE_ACCOUNTS, json!(["acct-1"])).unwrap();
    settings
        .set(
            "costPicks",
            json!("judge.claude=fable max; code.claude=sonnet high"),
        )
        .unwrap();
}

fn fakes(root: &Path, spawner: Arc<FakeSpawner>) -> MakeDeps {
    let made = folders(root);
    let claude = root.join("claude");
    Arc::new(move |stop| {
        let mut deps = real::deps(&made, stop);
        deps.agy_binary = None;
        deps.codex_binary = None;
        deps.capture = Arc::new(|_, _| None);
        deps.claude = spawner.clone();
        deps.claude_binary = Some(claude.clone());
        deps
    })
}

type Ops = Arc<Mutex<Vec<String>>>;

fn claiming(account: Value) -> (ClaudeCall, Ops) {
    let ops = Ops::default();
    let seen = ops.clone();
    let call: ClaudeCall = Arc::new(move |op, _| {
        seen.lock().unwrap().push(op.to_string());
        Ok::<_, ApiError>(if op == "delegate.claude_account" {
            account.clone()
        } else {
            json!({"ok": true})
        })
    });
    (call, ops)
}

fn picked() -> Value {
    json!({"id": "acct-1", "email": "b@example.com", "job": "job-1"})
}

fn answered(reply: &str) -> FakeRun {
    let result =
        json!({"type": "result", "subtype": "success", "is_error": false, "result": reply});
    let mut run = FakeRun::ok(&[INIT, &result.to_string()]);
    run.pid = Some(4242);
    run
}

fn reviewer(root: &Path, spawner: Arc<FakeSpawner>, call: ClaudeCall) -> RealReviewer {
    RealReviewer::with_deps(folders(root), fakes(root, spawner), root.join("work"))
        .with_account(call)
}

fn request() -> ReviewRequest {
    ReviewRequest {
        repo: "o/r".into(),
        number: 7,
        head_sha: "a".repeat(40),
        base_ref: "main".into(),
        title: "t".into(),
        body: "b".into(),
        diff: "+x\n".into(),
        rules: None,
        truncated: false,
        part: None,
    }
}

#[test]
fn picks_keep_their_order_and_leave_out_what_cant_run_without_tools() {
    let found = [
        pick("codex", "gpt-a", "high"),
        pick("claude", "opus", "high"),
        pick("agy", "gemini-a", "high"),
        pick("agent", "local-a", "high"),
        pick("gemini", "old", "high"),
        pick("claude", "opus", "max"),
        pick("claude", "sonnet", "high"),
    ];
    assert_eq!(
        usable(found.clone(), keeps_tools_off),
        [
            pick("claude", "opus", "high"),
            pick("agent", "local-a", "high"),
            pick("claude", "sonnet", "high"),
        ]
    );
    assert_eq!(
        usable(found, may_answer_outside_text),
        [
            pick("claude", "opus", "high"),
            pick("agy", "gemini-a", "high"),
            pick("agent", "local-a", "high"),
            pick("claude", "sonnet", "high"),
        ]
    );
}

#[test]
fn antigravity_reviews_outside_text_but_never_writes_a_test_from_it() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex, Tool::Claude]);
    Settings::open(&root.path().join("settings.json"))
        .unwrap()
        .set("costPicks", json!("code.antigravity=gemini-4-argon high"))
        .unwrap();
    let fake = fakes(root.path(), Arc::new(FakeSpawner::new()));
    let make: MakeDeps = Arc::new(move |stop| {
        let mut deps = fake(stop);
        deps.agy_binary = Some("/fake/agy".to_string());
        deps.capture = Arc::new(|_, _| Some("gemini-4-argon-high\tA\n".to_string()));
        deps
    });
    let reviewer =
        RealReviewer::with_deps(folders(root.path()), make.clone(), root.path().join("work"));
    assert_eq!(reviewer.tool().as_deref(), Some("agy"));
    let writer =
        DelegateWriter::with_deps(folders(root.path()), make, root.path().join("work"), None);
    assert!(!writer.enforced());
    let (budget, cancel) = (Duration::from_secs(30), CancelToken::new());
    let wrote = writer.write(root.path(), "t1", "brief", budget, &cancel);
    assert_eq!(wrote, Err(ReproError::Unavailable), "no tool may write it");
}

#[test]
fn with_codex_and_antigravity_off_the_judge_model_reviews_then_the_code_model() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex, Tool::Agy]);
    let (call, _) = claiming(picked());
    let picks = reviewer(root.path(), Arc::new(FakeSpawner::new()), call).picks("review");
    let judge = pick("claude", "fable", "max");
    let code = pick("claude", "sonnet", "high");
    assert_eq!(picks, [judge.clone(), code.clone()]);
    assert_eq!(without_writer(&picks, "gpt-a"), Some(judge.clone()));
    assert_eq!(without_writer(&picks, "claude-fable-5-2"), Some(code));
    assert_eq!(without_writer(&[judge], "claude-fable-5-2"), None);
}

#[test]
fn with_no_pick_the_reviewer_names_no_tool() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex, Tool::Agy, Tool::Claude]);
    let (call, ops) = claiming(picked());
    let reviewer = reviewer(root.path(), Arc::new(FakeSpawner::new()), call);
    assert_eq!(reviewer.tool(), None);
    assert!(!reviewer.ready());
    assert_eq!(
        reviewer.review(&request(), &CancelToken::new()),
        Err(ReviewError::NoPick)
    );
    assert!(ops.lock().unwrap().is_empty());
}

#[test]
fn a_review_runs_on_the_claimed_account() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex, Tool::Agy]);
    let spawner = Arc::new(FakeSpawner::new());
    spawner.push(answered(r#"{"verdict":"merge","findings":[]}"#));
    let (call, ops) = claiming(picked());
    let reviewer = reviewer(root.path(), spawner.clone(), call);
    assert_eq!(reviewer.tool().as_deref(), Some("claude"));
    let done = reviewer.review(&request(), &CancelToken::new());
    assert!(done.is_ok(), "{done:?} {:?}", reviewer.take_note());
    let spec = spawner.specs().remove(0);
    assert!(spec.args.windows(2).any(|w| w == ["--tools", ""]));
    assert_eq!(
        *ops.lock().unwrap(),
        [
            "delegate.claude_account",
            "delegate.claude_started",
            "delegate.claude_done"
        ]
    );
}

#[test]
fn a_bot_claim_says_it_is_a_bot_and_which_model_it_runs() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex, Tool::Agy]);
    let spawner = Arc::new(FakeSpawner::new());
    spawner.push(answered(r#"{"verdict":"merge","findings":[]}"#));
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = asked.clone();
    let call: ClaudeCall = Arc::new(move |op, args| {
        Ok::<_, ApiError>(if op == "delegate.claude_account" {
            seen.lock().unwrap().push(args.clone());
            picked()
        } else {
            json!({"ok": true})
        })
    });
    let reviewer = reviewer(root.path(), spawner, call);
    let done = reviewer.review(&request(), &CancelToken::new());
    assert!(done.is_ok(), "{done:?} {:?}", reviewer.take_note());
    let args = asked.lock().unwrap().remove(0);
    assert_eq!(args["bot"], true, "{args}");
    assert_eq!(args["model"], "fable", "{args}");
    assert_eq!(args["role"], "review", "{args}");
}

#[test]
fn a_refused_claim_starts_no_process_and_keeps_the_reason() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex, Tool::Agy]);
    let at = crate::acting_ops::now_ms() / 1000 + 7_200;
    let limit =
        json!({"refused": {"code": "limit_reached", "message": "No room.", "resetsAt": at}});
    let off = json!({"refused": {"code": "switch_off", "message": "Claude Code is off."}});
    for (reply, waits, why) in [
        (limit, true, "No room."),
        (off, false, "Claude Code is off."),
    ] {
        let spawner = Arc::new(FakeSpawner::new());
        let (call, _) = claiming(reply);
        let reviewer = reviewer(root.path(), spawner.clone(), call);
        let before = crate::acting_ops::now_ms();
        let got = reviewer.review(&request(), &CancelToken::new());
        let soon = |resets_at| {
            let after = crate::acting_ops::now_ms();
            resets_at >= before + DEFAULT_WAIT_MS && resets_at <= after + DEFAULT_WAIT_MS
        };
        match got {
            Err(ReviewError::Limit { resets_at }) => assert!(waits && soon(resets_at)),
            other => assert!(!waits && other == Err(ReviewError::Failed), "{other:?}"),
        }
        let note = reviewer.take_note().expect("a note");
        assert!(note.contains(why), "{note}");
        assert!(spawner.specs().is_empty());
    }
}

#[test]
fn a_refusal_cut_in_the_middle_of_an_email_keeps_none_of_it() {
    let words = "w".repeat(180);
    let why = format!("{words} carol.jones@private.example.com");
    let (_, why) = refusal(Unseated::Refused(why), 1_000);
    assert!(why.starts_with(&words), "{why}");
    assert!(!why.contains("jones"), "{why}");
}

#[test]
fn a_limit_without_a_reset_time_waits_the_usual_time() {
    let unseated = Unseated::Limit {
        resets_at: None,
        why: "No room.".into(),
    };
    assert_eq!(
        refusal(unseated, 1_000),
        (
            ReviewError::Limit {
                resets_at: 1_000 + DEFAULT_WAIT_MS
            },
            "No room.".to_string()
        )
    );
}

fn reply_from(writer: &str) -> String {
    let source = format!("#[test]\nfn issue_9() {{}}\nfn {writer}() {{}}\n");
    json!({"source": source}).to_string()
}

struct NoAgent;

impl AgentRun for NoAgent {
    fn run(&self, _: &[String], _: &Path, _: Arc<AtomicBool>) -> (i32, String) {
        let text = reply_from("from_the_agent");
        (
            0,
            json!({"text": text, "stop": "done", "denied": 0, "toolsOff": true}).to_string(),
        )
    }
}

fn endpoint(data: &Path) {
    let mut lab = notchling_agent::endpoints::Saved::new("lab", "custom", "http://127.0.0.1:1/v1");
    lab.models = vec!["model-a".into()];
    let registry = notchling_agent::endpoints::Registry {
        version: notchling_agent::endpoints::VERSION,
        endpoints: vec![lab],
    };
    std::fs::write(
        data.join(notchling_agent::endpoints::FILE),
        serde_json::to_string(&registry).unwrap(),
    )
    .unwrap();
    Settings::open(&data.join("settings.json"))
        .unwrap()
        .set(notchling_agent::defaults::ENDPOINT_KEY, json!("lab"))
        .unwrap();
}

#[test]
fn the_agent_writes_first_and_without_an_endpoint_the_delegate_does() {
    for with_endpoint in [true, false] {
        let root = tempfile::tempdir().unwrap();
        set_up(root.path(), &[Tool::Codex, Tool::Agy]);
        if with_endpoint {
            endpoint(root.path());
        }
        std::fs::write(
            root.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        let spawner = Arc::new(FakeSpawner::new());
        spawner.push(answered(&reply_from("from_claude")));
        let (call, _) = claiming(picked());
        let delegate = DelegateWriter::with_deps(
            folders(root.path()),
            fakes(root.path(), spawner.clone()),
            root.path().join(VERIFY_ROOT),
            Some(call),
        );
        let agent = AgentWriter::new(root.path().to_path_buf(), Arc::new(NoAgent));
        let writer = FirstWriter::new(vec![Arc::new(agent), Arc::new(delegate)]);
        assert!(writer.enforced());
        let written = writer.write(
            root.path(),
            "issue_9",
            "brief",
            Duration::from_secs(30),
            &CancelToken::new(),
        );
        assert!(written.is_ok(), "{with_endpoint}: {written:?}");
        let test = std::fs::read_to_string(root.path().join("tests/issue_9.rs")).unwrap();
        let wanted = if with_endpoint {
            "from_the_agent"
        } else {
            "from_claude"
        };
        assert!(test.contains(wanted), "{test}");
        let specs = spawner.specs();
        assert_eq!(specs.len(), usize::from(!with_endpoint));
        for spec in specs {
            assert!(is_own_run(&spec.cwd), "{}", spec.cwd);
        }
    }
}

#[test]
fn an_unparsable_reply_on_the_first_pick_keeps_a_plain_reason_without_reply_text() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex, Tool::Agy]);
    let spawner = Arc::new(FakeSpawner::new());
    spawner.push(answered("secret prompt echo from model"));
    let (call, _) = claiming(picked());
    let reviewer = reviewer(root.path(), spawner, call);
    assert_eq!(
        reviewer.review(&request(), &CancelToken::new()),
        Err(ReviewError::Unparsable)
    );
    let note = reviewer.take_note().expect("unparsable note");
    assert!(!note.contains("secret prompt echo"), "{note}");
    assert!(note.contains("could not be read"), "{note}");
}

#[test]
fn one_rebuild_of_the_list_asks_antigravity_for_its_models_once() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex]);
    let make = fakes(root.path(), Arc::new(FakeSpawner::new()));
    let mut deps = make(Arc::new(AtomicBool::new(false)));
    deps.agy_binary = Some(root.path().join("agy-bin").to_string_lossy().into_owned());
    let asked = Arc::new(Mutex::new(0));
    let seen = asked.clone();
    deps.capture = Arc::new(move |_, args| {
        if args == ["models"] {
            *seen.lock().unwrap() += 1;
        }
        None
    });
    every_tool(&REVIEWER_ROLES, &deps, may_answer_outside_text);
    assert_eq!(*asked.lock().unwrap(), 1);
}

#[test]
fn the_final_review_picks_are_kept_until_a_setting_changes() {
    let root = tempfile::tempdir().unwrap();
    set_up(root.path(), &[Tool::Codex]);
    let fake = fakes(root.path(), Arc::new(FakeSpawner::new()));
    let asked = Arc::new(Mutex::new(0));
    let seen = asked.clone();
    let agy = root.path().join("agy-bin").to_string_lossy().into_owned();
    let make: MakeDeps = Arc::new(move |stop| {
        let mut deps = fake(stop);
        deps.agy_binary = Some(agy.clone());
        let seen = seen.clone();
        deps.capture = Arc::new(move |_, _| {
            *seen.lock().unwrap() += 1;
            Some("gemini-4-argon-high\tA\n".to_string())
        });
        deps
    });
    let reviewer = RealReviewer::with_deps(folders(root.path()), make, root.path().join("work"));
    let first = reviewer.kept_picks("review-final");
    let once = *asked.lock().unwrap();
    assert!(once > 0);
    assert_eq!(reviewer.kept_picks("review-final"), first);
    assert_eq!(*asked.lock().unwrap(), once);

    set_up(root.path(), &[Tool::Codex, Tool::Claude]);
    reviewer.kept_picks("review-final");
    assert!(*asked.lock().unwrap() > once);
}

struct Fixed {
    answer: Result<(), ReproError>,
    calls: Mutex<u32>,
}

fn fixed(answer: Result<(), ReproError>) -> Arc<Fixed> {
    Arc::new(Fixed {
        answer,
        calls: Mutex::new(0),
    })
}

impl ReproWriter for Fixed {
    fn enforced(&self) -> bool {
        true
    }

    fn write(
        &self,
        _dir: &Path,
        _test: &str,
        _brief: &str,
        _budget: Duration,
        _cancel: &CancelToken,
    ) -> Result<(), ReproError> {
        *self.calls.lock().unwrap() += 1;
        self.answer
    }
}

fn written(first: &Arc<Fixed>, second: &Arc<Fixed>) -> Result<(), ReproError> {
    let writers: Vec<Arc<dyn ReproWriter>> = vec![first.clone(), second.clone()];
    let budget = Duration::from_secs(30);
    FirstWriter::new(writers).write(
        Path::new("tree"),
        "t1",
        "brief",
        budget,
        &CancelToken::new(),
    )
}

#[test]
fn a_writer_that_fails_gives_the_next_one_its_turn() {
    let cases = [
        (ReproError::Failed, Ok(()), Ok(())),
        (ReproError::Unavailable, Ok(()), Ok(())),
        (
            ReproError::Failed,
            Err(ReproError::Unavailable),
            Err(ReproError::Failed),
        ),
        (
            ReproError::Unavailable,
            Err(ReproError::Unavailable),
            Err(ReproError::Unavailable),
        ),
        (
            ReproError::NoRoom,
            Err(ReproError::Unavailable),
            Err(ReproError::NoRoom),
        ),
        (
            ReproError::Limited,
            Err(ReproError::NoRoom),
            Err(ReproError::Limited),
        ),
        (ReproError::Limited, Ok(()), Ok(())),
        (
            ReproError::Limited,
            Err(ReproError::Unavailable),
            Err(ReproError::Limited),
        ),
        (
            ReproError::Limited,
            Err(ReproError::Failed),
            Err(ReproError::Failed),
        ),
        (
            ReproError::Failed,
            Err(ReproError::Limited),
            Err(ReproError::Failed),
        ),
        (
            ReproError::Unavailable,
            Err(ReproError::Limited),
            Err(ReproError::Limited),
        ),
    ];
    for (first, second, expected) in cases {
        let (first, second) = (fixed(Err(first)), fixed(second));
        assert_eq!(written(&first, &second), expected);
        assert_eq!(*second.calls.lock().unwrap(), 1);
    }
}

#[test]
fn a_cancelled_write_is_not_handed_to_the_next_writer() {
    let (first, second) = (fixed(Err(ReproError::Cancelled)), fixed(Ok(())));
    assert_eq!(written(&first, &second), Err(ReproError::Cancelled));
    assert_eq!(*second.calls.lock().unwrap(), 0);
}
