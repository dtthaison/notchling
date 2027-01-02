use super::*;
use crate::bots_first_asks::JobKey;
use notchling_engine::sessions::own_runs::{is_own_run, REVIEW_ROOT, VERIFY_ROOT};
use std::sync::atomic::AtomicU32;
use std::time::Instant;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-rev-real-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn folders(root: &Path) -> Folders {
    Folders {
        home: root.join("home"),
        codex_home: root.join("codex"),
        antigravity: root.join("agy"),
        claude_json: root.join("claude.json"),
        path: String::new(),
        network: false,
        continue_after_network: true,
        catalog_file: root.join("catalog.json"),
        quota_dir: Some(root.join("quota")),
    }
}

fn bare(folders: &Folders, stop: Arc<AtomicBool>) -> Deps {
    let mut deps = real::deps(folders, stop);
    deps.agy_binary = None;
    deps.codex_binary = None;
    deps.capture = Arc::new(|_, _| None);
    deps
}

fn reviewer(root: &Path) -> RealReviewer {
    let made = folders(root);
    let make: MakeDeps = Arc::new(move |stop| bare(&made, stop));
    RealReviewer::with_deps(folders(root), make, root.join("work"))
}

fn agy_pick() -> Pick {
    ("agy".into(), "gemini-x".into(), "high".into())
}

fn kept(at: Instant) -> Option<(Instant, Said, JobKey)> {
    let picks = vec![agy_pick().into()];
    Some((
        at,
        Said {
            picks,
            waits: false,
        },
        None,
    ))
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
fn a_quoted_wait_is_clamped_to_the_longest_real_window() {
    let text = "Gemini can't run now. Antigravity: quota reached, resets in 300d.";
    assert_eq!(resets_at_of(text, 1_000), Some(1_000 + MAX_WAIT_MS));
    let huge = "X can't run now. quota reached, resets in 99999999999999999d";
    assert_eq!(resets_at_of(huge, 0), Some(MAX_WAIT_MS));
}

#[test]
fn the_session_is_confined_to_no_tools_and_no_reply_scanning() {
    let root = temp_dir();
    let stop = Arc::new(AtomicBool::new(false));
    let plain = real::deps(&folders(&root), stop.clone());
    assert!(plain.reply_limits && !plain.tools_off);
    let deps = confine(plain);
    assert!(!deps.reply_limits);
    assert!(deps.tools_off);
    assert!(deps.agy_trust.is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_delegate_arguments_name_an_empty_folder_a_prompt_file_and_no_write() {
    let args = delegate_args(
        &agy_pick(),
        Path::new("/tmp/w/empty"),
        Path::new("/tmp/w/prompts/p.txt"),
    );
    assert_eq!(args[0], "agy");
    let at = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .map(|i| args[i + 1].clone())
    };
    assert_eq!(at("--folder").as_deref(), Some("/tmp/w/empty"));
    assert_eq!(at("--prompt-file").as_deref(), Some("/tmp/w/prompts/p.txt"));
    assert_eq!(at("--model").as_deref(), Some("gemini-x"));
    assert!(!args.iter().any(|a| a == "--write"));
    assert!(args.iter().any(|a| a == "--json"));
}

fn claude_off(root: &Path) {
    notchling_engine::settings::Settings::open(&root.join("settings.json"))
        .expect("settings")
        .set(
            notchling_engine::delegate::switches::key_of(
                notchling_engine::delegate::options::Tool::Claude,
            ),
            serde_json::json!(false),
        )
        .expect("saved");
}

#[test]
fn no_usable_pick_names_no_tool_and_the_empty_list_is_kept() {
    let root = temp_dir();
    claude_off(&root);
    let r = reviewer(&root);
    assert_eq!(r.tool(), None);
    assert_eq!(
        r.review(&request(), &CancelToken::new()),
        Err(ReviewError::NoPick)
    );
    let note = r.take_note().expect("no pick note");
    assert!(!note.is_empty());
    assert!(r.picks.0.lock().unwrap().is_some());
    assert!(!r.ready());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_review_pick_is_kept_for_the_ttl_and_resolved_again_after() {
    let root = temp_dir();
    claude_off(&root);
    let r = reviewer(&root);
    let stop = Arc::new(AtomicBool::new(false));
    *r.picks.0.lock().unwrap() = kept(Instant::now());
    assert_eq!(r.picks_in_order(&stop), [agy_pick()]);
    let old = Instant::now()
        .checked_sub(PICK_TTL + Duration::from_secs(1))
        .expect("an old instant");
    *r.picks.0.lock().unwrap() = kept(old);
    assert!(r.picks_in_order(&stop).is_empty());
    assert!(r
        .picks
        .0
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|(at, _, _)| at.elapsed() < PICK_TTL));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn every_run_gets_its_own_fresh_private_folder_that_is_removed_after() {
    let root = temp_dir();
    let r = reviewer(&root);
    let first = r.run_dir().expect("first");
    let second = r.run_dir().expect("second");
    assert_ne!(first.empty(), second.empty());
    assert!(std::fs::read_dir(first.empty()).unwrap().next().is_none());
    assert!(!first.prompt().starts_with(first.empty()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [first.empty(), first.empty().parent().unwrap().to_path_buf()] {
            let mode = std::fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o700);
        }
    }
    let gone = first.empty();
    drop(first);
    assert!(!gone.exists());
    assert!(second.empty().exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_run_folder_is_known_as_a_bots_own_run() {
    let root = temp_dir();
    let made = folders(&root);
    let make: MakeDeps = Arc::new(move |stop| bare(&made, stop));
    for base in [VERIFY_ROOT, REVIEW_ROOT] {
        let r = RealReviewer::with_deps(folders(&root), make.clone(), root.join(base));
        let run = r.run_dir().expect("a folder");
        let folder = run.empty().to_string_lossy().into_owned();
        assert!(is_own_run(&folder), "{folder}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_run_folder_that_already_exists_is_never_used() {
    let root = temp_dir();
    let base = root.join("work");
    let planted = base.join("fixed-name");
    std::fs::create_dir_all(&planted).unwrap();
    assert!(RunDir::create(&base, "fixed-name").is_none());
    assert!(planted.exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn leftover_run_folders_are_removed_at_start_and_a_link_is_not_followed() {
    let root = temp_dir();
    let base = root.join("work");
    let left = base.join("left-by-a-crash");
    std::fs::create_dir_all(left.join("empty")).unwrap();
    std::fs::write(left.join("prompt.txt"), "diff").unwrap();
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, base.join("link")).unwrap();
    sweep(&base);
    assert!(base.exists());
    assert!(std::fs::read_dir(&base).unwrap().next().is_none());
    assert!(outside.join("keep.txt").exists());
    sweep(&root.join("missing"));
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_base_folder_that_is_a_link_is_refused_and_one_too_open_is_closed() {
    use std::os::unix::fs::PermissionsExt;
    let root = temp_dir();
    let real = root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = root.join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(RunDir::create(&link, "x").is_none());
    let open = root.join("open");
    std::fs::create_dir_all(&open).unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
    let made = RunDir::create(&open, "x").expect("owned");
    let mode = std::fs::metadata(&open).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    drop(made);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_finished_run_leaves_nothing_behind() {
    let root = temp_dir();
    let r = reviewer(&root);
    *r.picks.0.lock().unwrap() = kept(Instant::now());
    let cancel = CancelToken::new();
    assert_eq!(r.review(&request(), &cancel), Err(ReviewError::Failed));
    assert!(std::fs::read_dir(root.join("work"))
        .unwrap()
        .next()
        .is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn without_a_usable_pick_the_review_does_not_start() {
    let root = temp_dir();
    claude_off(&root);
    let r = reviewer(&root);
    assert_eq!(
        r.review(&request(), &CancelToken::new()),
        Err(ReviewError::NoPick)
    );
    let _ = std::fs::remove_dir_all(&root);
}

fn said(reply: &str) -> String {
    serde_json::json!({"reply": reply, "error": null}).to_string()
}

#[test]
fn an_antigravity_quota_wall_in_the_reply_parks_the_run_for_an_hour_and_saves_nothing() {
    let wall = "Individual quota reached. Resets in 134h";
    assert_eq!(
        interpret(&said(wall), "m".into(), 5_000),
        Err(ReviewError::ReplyLimit {
            resets_at: 5_000 + DEFAULT_WAIT_MS
        })
    );
    assert_eq!(
        interpret(&said("not json at all"), "m".into(), 5_000),
        Err(ReviewError::Unparsable)
    );
    let good = said(r#"{"verdict":"merge","findings":[]}"#);
    assert!(interpret(&good, "m".into(), 5_000).is_ok());
}

#[test]
fn review_tools_are_off_for_every_tool_and_a_codex_run_stays_read_only() {
    let root = temp_dir();
    let stop = Arc::new(AtomicBool::new(false));
    for tool in ["agy", "agent", "codex", "claude"] {
        let deps = confine_for(tool, real::deps(&folders(&root), stop.clone()));
        assert!(deps.tools_off, "{tool}");
        assert!(!deps.reply_limits && deps.agy_trust.is_none(), "{tool}");
    }
    let args = delegate_args(
        &("codex".into(), "gpt-x".into(), "high".into()),
        Path::new("/tmp/w/empty"),
        Path::new("/tmp/w/prompts/p.txt"),
    );
    assert_eq!(args[0], "codex");
    assert!(!args.iter().any(|a| a == "--write"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn review_the_writers_model_is_skipped_whatever_its_case_or_tool() {
    let codex: Pick = ("codex".into(), "gpt-x".into(), "high".into());
    let picks = [codex.clone(), agy_pick()];
    assert_eq!(without_writer(&picks, "GPT-X"), Some(agy_pick()));
    assert_eq!(without_writer(&picks, "gemini-x"), Some(codex));
    assert_eq!(without_writer(&[agy_pick()], "gemini-x"), None);
}

#[test]
fn review_a_reply_text_is_the_reply_or_a_limit_or_a_failure() {
    assert_eq!(reply_text(&said("hello"), 0), Ok("hello".into()));
    assert_eq!(reply_text("garbage", 0), Err(ReviewError::Failed));
    let limited =
        serde_json::json!({"reply": "", "error": "Gemini can't run now. resets in 2h"}).to_string();
    assert_eq!(
        reply_text(&limited, 1_000),
        Err(ReviewError::Limit {
            resets_at: 1_000 + 2 * 3_600_000
        })
    );
    let raw_limit =
        serde_json::json!({"reply": "", "error": "Individual quota reached. Resets in 2h"})
            .to_string();
    assert_eq!(
        reply_text(&raw_limit, 1_000),
        Err(ReviewError::Limit {
            resets_at: 1_000 + 2 * 3_600_000
        })
    );
}

use notchling_engine::settings::Settings;
use notchling_engine::tools::acp::fake::{
    FakeHandle as FakeAcpHandle, FakeSpawner as FakeAcpSpawner,
};
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner as FakeClaudeSpawner};
use serde_json::{json, Value};

const CLAUDE_INIT: &str = r#"{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}"#;

fn agy_config(model: &str) -> Value {
    let options = |list: &[&str]| -> Vec<Value> {
        list.iter()
            .map(|v| json!({"value": v, "name": v}))
            .collect()
    };
    json!([
        {"id": "model", "name": "Model", "type": "select", "currentValue": model,
         "options": options(&[model])},
        {"id": "thought_level", "name": "Thinking", "type": "select", "currentValue": "high",
         "options": options(&["low", "medium", "high"])},
        {"id": "mode", "name": "Mode", "type": "select", "currentValue": "default",
         "options": [{"value": "default"}]},
    ])
}

fn agy_spawner(
    on_prompt: impl Fn(&FakeAcpHandle, &Value) + Send + Sync + 'static,
) -> Arc<FakeAcpSpawner> {
    agy_spawner_offering("gemini-4-argon", on_prompt)
}

fn agy_spawner_offering(
    model: &'static str,
    on_prompt: impl Fn(&FakeAcpHandle, &Value) + Send + Sync + 'static,
) -> Arc<FakeAcpSpawner> {
    Arc::new(FakeAcpSpawner::with_responder(Arc::new(
        move |m: &Value, h: &FakeAcpHandle| {
            let Some(method) = m.get("method").and_then(Value::as_str) else {
                return;
            };
            let reply = |result: Value| {
                h.push(&json!({"jsonrpc": "2.0", "id": m["id"], "result": result}));
            };
            match method {
                "initialize" => reply(json!({"protocolVersion": 1})),
                "session/new" => {
                    reply(json!({"sessionId": "s1", "configOptions": agy_config(model)}))
                }
                "session/set_config_option" => reply(json!({})),
                "session/prompt" => on_prompt(h, m),
                _ => {}
            }
        },
    )))
}

fn agy_reply(text: impl Into<String>) -> Arc<FakeAcpSpawner> {
    let text = text.into();
    agy_spawner(move |h, m| {
        h.push(&json!({"jsonrpc": "2.0", "method": "session/update",
        "params": {"sessionId": "s1", "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": text}
        }}}));
        h.push(&json!({"jsonrpc": "2.0", "id": m["id"], "result": {"stopReason": "end_turn"}}));
    })
}

fn agy_error(message: impl Into<String>) -> Arc<FakeAcpSpawner> {
    let message = message.into();
    agy_spawner(move |h, m| {
        h.push(&json!({"jsonrpc": "2.0", "id": m["id"],
            "error": {"code": -32000, "message": message}}));
    })
}

fn claude_reply(reply: &str) -> FakeRun {
    let result =
        json!({"type": "result", "subtype": "success", "is_error": false, "result": reply});
    let mut run = FakeRun::ok(&[CLAUDE_INIT, &result.to_string()]);
    run.pid = Some(4242);
    run
}

fn claude_call() -> ClaudeCall {
    Arc::new(|op, _| {
        Ok::<_, notchling_local_api::ApiError>(if op == "delegate.claude_account" {
            json!({"id": "acct-1", "email": "b@example.com", "job": "job-1"})
        } else {
            json!({"ok": true})
        })
    })
}

fn two_pick_reviewer(
    root: &Path,
    agy: Arc<FakeAcpSpawner>,
    claude: Arc<FakeClaudeSpawner>,
) -> RealReviewer {
    let mut settings = Settings::open(&root.join("settings.json")).unwrap();
    settings
        .set("delegateClaudeAccounts", json!(["acct-1"]))
        .unwrap();
    settings
        .set(
            "costPicks",
            json!("review.antigravity=gemini-4-argon high; review.claude=sonnet high"),
        )
        .unwrap();
    let made = folders(root);
    let agy_bin = root.join("fake-agy").to_string_lossy().into_owned();
    let claude_bin = root.join("fake-claude");
    let make: MakeDeps = Arc::new(move |stop| {
        let mut deps = real::deps(&made, stop);
        deps.codex_binary = None;
        deps.agy_binary = Some(agy_bin.clone());
        deps.agy = agy.clone();
        deps.claude_binary = Some(claude_bin.clone());
        deps.claude = claude.clone();
        deps.capture = Arc::new(|_, _| Some("gemini-4-argon-high\tA\n".to_string()));
        deps
    });
    RealReviewer::with_deps(folders(root), make, root.join("work")).with_account(claude_call())
}

type SeenHit = (Tool, Option<String>, Option<f64>);

fn recording_sink(seen: Arc<Mutex<Vec<SeenHit>>>) -> HitRecorder {
    Arc::new(move |tool| {
        let seen = seen.clone();
        Box::new(move |model, hit, _now| {
            seen.lock()
                .unwrap()
                .push((tool, model.map(str::to_string), hit.resets_in));
            true
        })
    })
}

struct GateByTool(
    std::collections::HashMap<
        String,
        Result<Option<crate::bots_ports::ToolLimits>, crate::bots_ports::NoAccount>,
    >,
);

impl GateByTool {
    fn new(
        entries: impl IntoIterator<
            Item = (
                &'static str,
                Result<Option<crate::bots_ports::ToolLimits>, crate::bots_ports::NoAccount>,
            ),
        >,
    ) -> Arc<Self> {
        Arc::new(Self(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        ))
    }
}

impl LimitsGate for GateByTool {
    fn reading(&self, tool: &str) -> Option<crate::bots_ports::Reading> {
        self.0
            .get(tool)
            .and_then(|r| r.ok())
            .flatten()
            .map(|t| t.reading)
    }

    fn reading_for(
        &self,
        tool: &str,
        _model: &str,
        _delegated: bool,
    ) -> Result<Option<crate::bots_ports::ToolLimits>, crate::bots_ports::NoAccount> {
        self.0.get(tool).copied().unwrap_or(Ok(None))
    }
}

fn room_limits() -> crate::bots_ports::ToolLimits {
    crate::bots_ports::ToolLimits {
        reading: crate::bots_ports::Reading::room(),
        stale: false,
        may_run_stale: false,
        known_hit: false,
    }
}

fn stale_open_limits() -> crate::bots_ports::ToolLimits {
    crate::bots_ports::ToolLimits {
        reading: crate::bots_ports::Reading {
            usable: false,
            five_hour: None,
            weekly: None,
            weekly_resets_at: None,
            five_hour_resets_at: None,
        },
        stale: true,
        may_run_stale: true,
        known_hit: false,
    }
}

fn over_limits() -> crate::bots_ports::ToolLimits {
    crate::bots_ports::ToolLimits {
        reading: crate::bots_ports::Reading {
            five_hour: Some(60.0),
            ..crate::bots_ports::Reading::room()
        },
        stale: false,
        may_run_stale: false,
        known_hit: false,
    }
}

fn stale_closed_limits() -> crate::bots_ports::ToolLimits {
    crate::bots_ports::ToolLimits {
        reading: crate::bots_ports::Reading {
            usable: false,
            five_hour: None,
            weekly: None,
            weekly_resets_at: None,
            five_hour_resets_at: None,
        },
        stale: true,
        may_run_stale: false,
        known_hit: true,
    }
}

#[test]
fn review_skips_refused_fallback_and_returns_limit_when_all_refused() {
    let root = temp_dir();
    let claude = Arc::new(FakeClaudeSpawner::new());
    claude.push(claude_reply(r#"{"verdict":"merge","findings":[]}"#));
    let gate = GateByTool::new([
        ("agy", Ok(Some(stale_open_limits()))),
        ("claude", Ok(Some(over_limits()))),
    ]);
    let r = two_pick_reviewer(
        &root,
        agy_reply("Individual quota reached. Resets in 134h"),
        claude.clone(),
    )
    .with_limits(gate);
    let result = r.review(&request(), &CancelToken::new());
    assert!(
        matches!(result, Err(ReviewError::ReplyLimit { .. })),
        "{result:?}"
    );
    assert!(claude.specs().is_empty(), "refused fallback must not run");
    let _ = std::fs::remove_dir_all(&root);

    let root = temp_dir();
    let claude = Arc::new(FakeClaudeSpawner::new());
    let agy = agy_reply(r#"{"verdict":"merge","findings":[]}"#);
    let gate = GateByTool::new([
        ("agy", Ok(Some(stale_closed_limits()))),
        ("claude", Ok(Some(over_limits()))),
    ]);
    let r = two_pick_reviewer(&root, agy.clone(), claude.clone()).with_limits(gate);
    let result = r.review(&request(), &CancelToken::new());
    assert!(
        matches!(result, Err(ReviewError::Limit { .. })),
        "{result:?}"
    );
    assert!(claude.specs().is_empty());
    assert!(agy.calls().is_empty());
    let _ = std::fs::remove_dir_all(&root);

    let root = temp_dir();
    let claude = Arc::new(FakeClaudeSpawner::new());
    claude.push(claude_reply(r#"{"verdict":"merge","findings":[]}"#));
    let agy = agy_reply(r#"{"verdict":"merge","findings":[]}"#);
    let gate = GateByTool::new([
        ("agy", Ok(Some(stale_closed_limits()))),
        ("claude", Ok(Some(room_limits()))),
    ]);
    let r = two_pick_reviewer(&root, agy.clone(), claude.clone()).with_limits(gate);
    assert!(r.review(&request(), &CancelToken::new()).is_ok());
    assert!(agy.calls().is_empty());
    assert_eq!(claude.specs().len(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_tool_a_run_is_admitted_with_is_the_first_one_that_has_room() {
    let root = temp_dir();
    let tool_with = |agy: crate::bots_ports::ToolLimits, claude: crate::bots_ports::ToolLimits| {
        let gate = GateByTool::new([("agy", Ok(Some(agy))), ("claude", Ok(Some(claude)))]);
        let r = two_pick_reviewer(&root, agy_reply(""), Arc::new(FakeClaudeSpawner::new()))
            .with_limits(gate);
        let tool = Reviewer::pick(&r).expect("a pick").0;
        assert_eq!(Reviewer::tool(&r).as_deref(), Some(tool.as_str()));
        tool
    };
    assert_eq!(tool_with(room_limits(), room_limits()), "agy");
    assert_eq!(tool_with(stale_closed_limits(), room_limits()), "claude");
    assert_eq!(tool_with(over_limits(), over_limits()), "agy");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_far_reset_does_not_keep_the_reviewer_from_looking_again() {
    let (now, far) = (1_000, 1_000 + MAX_WAIT_MS);
    let soon = now + DEFAULT_WAIT_MS;
    let limit = |resets_at| ReviewError::Limit { resets_at };
    assert_eq!(sooner_tool_first(limit(far), now), limit(soon));
    assert_eq!(sooner_tool_first(limit(now + 1), now), limit(now + 1));
    assert_eq!(
        sooner_tool_first(ReviewError::Failed, now),
        ReviewError::Failed
    );
}

#[test]
fn a_failed_run_beside_a_refused_tool_waits_for_that_tool() {
    let root = temp_dir();
    let claude = Arc::new(FakeClaudeSpawner::new());
    let gate = GateByTool::new([
        ("agy", Ok(Some(room_limits()))),
        ("claude", Ok(Some(over_limits()))),
    ]);
    let r =
        two_pick_reviewer(&root, agy_error("the server closed"), claude.clone()).with_limits(gate);
    let before = now_ms();
    let result = r.review(&request(), &CancelToken::new());
    assert!(
        matches!(result, Err(ReviewError::ReplyLimit { resets_at })
            if resets_at >= before + DEFAULT_WAIT_MS && resets_at <= now_ms() + DEFAULT_WAIT_MS),
        "{result:?}"
    );
    assert!(claude.specs().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_failed_run_is_counted_even_when_the_other_tool_hit_its_limit() {
    let root = temp_dir();
    let claude = Arc::new(FakeClaudeSpawner::new());
    claude.push(FakeRun::ok(&[]).exiting(1));
    let agy = agy_error("Individual quota reached. Resets in 5d");
    let r = two_pick_reviewer(&root, agy, claude.clone());
    let result = r.review(&request(), &CancelToken::new());
    assert!(
        matches!(result, Err(ReviewError::ReplyLimit { .. })),
        "{result:?}"
    );
    assert_eq!(claude.specs().len(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_tool_that_never_started_is_not_counted_as_a_failed_review() {
    let root = temp_dir();
    let claude = Arc::new(FakeClaudeSpawner::new());
    let gate = GateByTool::new([
        ("agy", Ok(Some(over_limits()))),
        ("claude", Ok(Some(room_limits()))),
    ]);
    let refused: ClaudeCall = Arc::new(|_, _| {
        Err(notchling_local_api::ApiError::new(
            notchling_local_api::ErrorCode::Failed,
            "No free account.",
        ))
    });
    let r = two_pick_reviewer(&root, agy_reply(""), claude.clone())
        .with_account(refused)
        .with_limits(gate);
    let result = r.review(&request(), &CancelToken::new());
    assert!(
        matches!(result, Err(ReviewError::Limit { .. })),
        "{result:?}"
    );
    assert!(claude.specs().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn ask_records_only_a_bare_limit_reply_capped_at_default_wait() {
    let max_reply_secs = (DEFAULT_WAIT_MS / 1000) as f64;
    for wall in [
        "Individual quota reached. Resets in 134h",
        "Individual quota reached. Resets in 400d",
        "Individual quota reached.",
    ] {
        let ask_root = temp_dir();
        let ask_seen = Arc::new(Mutex::new(Vec::new()));
        let ask_r = two_pick_reviewer(
            &ask_root,
            agy_reply(wall),
            Arc::new(FakeClaudeSpawner::new()),
        )
        .with_hits(recording_sink(ask_seen.clone()));
        let pick = ask_r.picks(ROLE).into_iter().next().expect("agy pick");
        let before = now_ms();
        let got = ask_r.ask(&pick, "classify", &CancelToken::new());
        let after = now_ms();
        match got {
            Err(ReviewError::ReplyLimit { resets_at }) => {
                assert!(
                    resets_at >= before && resets_at <= after + DEFAULT_WAIT_MS,
                    "{wall}: {resets_at}"
                );
            }
            other => panic!("{wall}: expected ReplyLimit, got {other:?}"),
        }
        let ask_hits = ask_seen.lock().unwrap().clone();
        assert_eq!(ask_hits.len(), 1, "{wall}: {ask_hits:?}");
        assert!(
            ask_hits[0]
                .2
                .is_some_and(|s| s > 0.0 && s <= max_reply_secs),
            "{wall}: {ask_hits:?}"
        );
        let _ = std::fs::remove_dir_all(&ask_root);
    }

    let root = temp_dir();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let quoted = "Individual quota reached. Resets in 134h\n{\"class\":\"bug\",\"missing\":[]}";
    let r = two_pick_reviewer(&root, agy_reply(quoted), Arc::new(FakeClaudeSpawner::new()))
        .with_hits(recording_sink(seen.clone()));
    let pick = r.picks(ROLE).into_iter().next().expect("agy pick");
    assert_eq!(
        r.ask(&pick, "classify", &CancelToken::new()),
        Ok(quoted.into())
    );
    assert!(seen.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&root);

    let root = temp_dir();
    let agy = agy_reply(r#"{"class":"bug","missing":[]}"#);
    let gate = GateByTool::new([("agy", Ok(Some(over_limits())))]);
    let r =
        two_pick_reviewer(&root, agy.clone(), Arc::new(FakeClaudeSpawner::new())).with_limits(gate);
    let pick = r.picks(ROLE).into_iter().next().expect("agy pick");
    assert!(
        r.ask(&pick, "classify", &CancelToken::new()).is_ok(),
        "the caller has checked the limits"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn review_quoting_a_limit_before_after_or_inside_a_finding_records_no_hit() {
    let quote = "Individual quota reached. Resets in 134h";
    let json_ok = r#"{"verdict":"merge","findings":[]}"#;
    let in_finding = json!({
        "verdict": "changes",
        "findings": [{
            "severity": "low",
            "file": "a.rs",
            "line": 1,
            "claim": quote,
            "evidence": quote
        }]
    })
    .to_string();
    for (reply, want_ok) in [
        (format!("{quote}\n{json_ok}"), false),
        (format!("{json_ok}\n{quote}"), false),
        (format!("{quote} {json_ok}"), false),
        (in_finding, true),
    ] {
        let root = temp_dir();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let claude = Arc::new(FakeClaudeSpawner::new());
        let r = two_pick_reviewer(&root, agy_reply(reply), claude.clone())
            .with_hits(recording_sink(seen.clone()));
        assert_eq!(r.picks(ROLE).len(), 2);
        let result = r.review(&request(), &CancelToken::new());
        assert_eq!(result.is_ok(), want_ok, "{result:?}");
        if !want_ok {
            assert_eq!(result, Err(ReviewError::Unparsable));
        }
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );
        assert!(claude.specs().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn review_and_ask_record_only_a_bare_limit_reply_capped_at_default_wait() {
    let max_reply_secs = (DEFAULT_WAIT_MS / 1000) as f64;
    for wall in [
        "Individual quota reached. Resets in 134h",
        "Individual quota reached. Resets in 400d",
        "Individual quota reached.",
    ] {
        let root = temp_dir();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let claude = Arc::new(FakeClaudeSpawner::new());
        claude.push(claude_reply(r#"{"verdict":"merge","findings":[]}"#));
        let r = two_pick_reviewer(&root, agy_reply(wall), claude)
            .with_hits(recording_sink(seen.clone()));
        assert!(r.review(&request(), &CancelToken::new()).is_ok());
        let hits = seen.lock().unwrap().clone();
        assert_eq!(hits.len(), 1, "{wall}: {hits:?}");
        assert_eq!(hits[0].0, Tool::Agy);
        assert_eq!(hits[0].1.as_deref(), Some("gemini-4-argon"));
        assert!(
            hits[0].2.is_some_and(|s| s > 0.0 && s <= max_reply_secs),
            "{wall}: {hits:?}"
        );
        let _ = std::fs::remove_dir_all(&root);

        let ask_root = temp_dir();
        let ask_seen = Arc::new(Mutex::new(Vec::new()));
        let ask_r = two_pick_reviewer(
            &ask_root,
            agy_reply(wall),
            Arc::new(FakeClaudeSpawner::new()),
        )
        .with_hits(recording_sink(ask_seen.clone()));
        let pick = ask_r.picks(ROLE).into_iter().next().expect("agy pick");
        let before = now_ms();
        let got = ask_r.ask(&pick, "classify", &CancelToken::new());
        let after = now_ms();
        match got {
            Err(ReviewError::ReplyLimit { resets_at }) => {
                assert!(
                    resets_at >= before && resets_at <= after + DEFAULT_WAIT_MS,
                    "{wall}: {resets_at}"
                );
            }
            other => panic!("{wall}: expected ReplyLimit, got {other:?}"),
        }
        let ask_hits = ask_seen.lock().unwrap().clone();
        assert_eq!(ask_hits.len(), 1, "{wall}: {ask_hits:?}");
        assert!(
            ask_hits[0]
                .2
                .is_some_and(|s| s > 0.0 && s <= max_reply_secs),
            "{wall}: {ask_hits:?}"
        );
        let _ = std::fs::remove_dir_all(&ask_root);
    }

    let root = temp_dir();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let quoted = "Individual quota reached. Resets in 134h\n{\"class\":\"bug\",\"missing\":[]}";
    let r = two_pick_reviewer(&root, agy_reply(quoted), Arc::new(FakeClaudeSpawner::new()))
        .with_hits(recording_sink(seen.clone()));
    let pick = r.picks(ROLE).into_iter().next().expect("agy pick");
    assert_eq!(
        r.ask(&pick, "classify", &CancelToken::new()),
        Ok(quoted.into())
    );
    assert!(seen.lock().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn review_tool_error_wait_is_bounded_and_falls_back_to_quota_file_without_recorder() {
    let root = temp_dir();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let claude = Arc::new(FakeClaudeSpawner::new());
    let r = two_pick_reviewer(
        &root,
        agy_error("Individual quota reached. Resets in 400d"),
        claude,
    )
    .with_hits(recording_sink(seen.clone()));
    let result = r.review(&request(), &CancelToken::new());
    assert!(
        matches!(result, Err(ReviewError::ReplyLimit { .. })),
        "{result:?}"
    );
    let hits = seen.lock().unwrap().clone();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(
        hits[0]
            .2
            .is_some_and(|s| s > 0.0 && s <= 31_622_400.0 && s <= (MAX_WAIT_MS / 1000) as f64),
        "{hits:?}"
    );
    let _ = std::fs::remove_dir_all(&root);

    let fallback_root = temp_dir();
    let fallback = two_pick_reviewer(
        &fallback_root,
        agy_error("Individual quota reached. Resets in 2h"),
        Arc::new(FakeClaudeSpawner::new()),
    );
    let _ = fallback.review(&request(), &CancelToken::new());
    let saved = quota::load(&fallback_root.join("quota"), Tool::Agy).expect("saved quota");
    assert!(saved
        .pools
        .iter()
        .any(|p| p.windows.iter().any(|w| !w.projected && w.percent >= 100.0)));
    let _ = std::fs::remove_dir_all(&fallback_root);
}

#[test]
fn failure_of_output_uses_stderr_without_paths_when_stdout_is_empty() {
    let why = failure_of_output("", "No folder at /Users/carol/tmp/empty.");
    assert!(why.contains("No folder at"), "{why}");
    assert!(!why.contains("/Users/carol"), "{why}");
}

#[path = "review_room_tests.rs"]
mod room;
