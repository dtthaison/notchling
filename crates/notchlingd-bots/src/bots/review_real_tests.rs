use super::*;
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
    *r.picks.0.lock().unwrap() = Some((Instant::now(), vec![agy_pick()]));
    assert_eq!(r.pick(&stop), Some(agy_pick()));
    let old = Instant::now()
        .checked_sub(PICK_TTL + Duration::from_secs(1))
        .expect("an old instant");
    *r.picks.0.lock().unwrap() = Some((old, vec![agy_pick()]));
    assert_eq!(r.pick(&stop), None);
    assert!(r
        .picks
        .0
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|(at, _)| at.elapsed() < PICK_TTL));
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
    *r.picks.0.lock().unwrap() = Some((Instant::now(), vec![agy_pick()]));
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

#[test]
fn review_note_limit_records_hits_from_error_or_reply_and_falls_back_to_quota_file() {
    type Recorded = (String, Option<String>, String);
    let root = temp_dir();
    let recorded: Arc<Mutex<Vec<Recorded>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = recorded.clone();
    let r = RealReviewer::with_deps(
        folders(&root),
        Arc::new(|_| panic!("unused")),
        root.join("work"),
    )
    .with_hits(Arc::new(move |tool, model, hit, _now| {
        sink.lock().unwrap().push((
            tool.raw().to_string(),
            model.map(str::to_string),
            hit.label.clone(),
        ));
        true
    }));
    let raw_err =
        serde_json::json!({"reply": "", "error": "Individual quota reached. Resets in 2h"})
            .to_string();
    r.note_limit(&agy_pick(), &raw_err, false);
    let wall = said("Individual quota reached. Resets in 134h");
    r.note_limit(&agy_pick(), &wall, false);
    r.note_limit(&agy_pick(), &wall, true);
    let seen = recorded.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(seen[0].0, "agy");
    assert_eq!(seen[0].1.as_deref(), Some("gemini-x"));
    assert_eq!(seen[1].0, "agy");

    let fallback_root = temp_dir();
    let fallback = RealReviewer::with_deps(
        folders(&fallback_root),
        Arc::new(|_| panic!("unused")),
        fallback_root.join("work"),
    );
    fallback.note_limit(&agy_pick(), &raw_err, false);
    let saved = quota::load(&fallback_root.join("quota"), Tool::Agy).expect("saved quota");
    assert!(saved
        .pools
        .iter()
        .any(|p| p.windows.iter().any(|w| !w.projected && w.percent >= 100.0)));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&fallback_root);
}

#[test]
fn failure_of_output_uses_stderr_without_paths_when_stdout_is_empty() {
    let why = failure_of_output("", "No folder at /Users/carol/tmp/empty.");
    assert!(why.contains("No folder at"), "{why}");
    assert!(!why.contains("/Users/carol"), "{why}");
}
