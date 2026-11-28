use super::*;
use std::sync::atomic::AtomicU32;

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
fn only_an_antigravity_pick_is_ever_used() {
    let codex: Pick = ("codex".into(), "gpt-x".into(), "high".into());
    assert_eq!(only_agy(std::slice::from_ref(&codex)), None);
    assert_eq!(only_agy(&[codex, agy_pick()]), Some(agy_pick()));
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

#[test]
fn the_gate_tool_is_agy_and_resolving_it_starts_nothing() {
    let root = temp_dir();
    let r = reviewer(&root);
    assert_eq!(r.tool().as_deref(), Some("agy"));
    assert!(r.pick.lock().unwrap().is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_review_pick_is_kept_for_the_ttl_and_resolved_again_after() {
    let root = temp_dir();
    let r = reviewer(&root);
    let stop = Arc::new(AtomicBool::new(false));
    *r.pick.lock().unwrap() = Some((Instant::now(), Some(agy_pick())));
    assert_eq!(r.pick(&stop), Some(agy_pick()));
    let old = Instant::now()
        .checked_sub(PICK_TTL + Duration::from_secs(1))
        .expect("an old instant");
    *r.pick.lock().unwrap() = Some((old, Some(agy_pick())));
    assert_eq!(r.pick(&stop), None);
    assert!(r
        .pick
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|(at, _)| at.elapsed() < PICK_TTL));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn every_run_gets_its_own_prompt_file_outside_the_agy_folder() {
    let root = temp_dir();
    let r = reviewer(&root);
    let (empty, prompts) = r.folders_ready().expect("folders");
    assert!(std::fs::read_dir(&empty).unwrap().next().is_none());
    assert!(!prompts.starts_with(&empty));
    let first = r.prompt_path(&prompts);
    let second = r.prompt_path(&prompts);
    assert_ne!(first, second);
    assert_eq!(first.parent(), Some(prompts.as_path()));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_finished_run_leaves_no_prompt_behind() {
    let root = temp_dir();
    let r = reviewer(&root);
    let stop = Arc::new(AtomicBool::new(false));
    assert_eq!(r.pick(&stop), None);
    *r.pick.lock().unwrap() = Some((Instant::now(), Some(agy_pick())));
    let cancel = CancelToken::new();
    assert_eq!(r.review(&request(), &cancel), Err(ReviewError::Failed));
    let (empty, prompts) = r.folders_ready().expect("folders");
    assert!(std::fs::read_dir(&prompts).unwrap().next().is_none());
    assert!(std::fs::read_dir(&empty).unwrap().next().is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn without_an_antigravity_pick_the_review_does_not_start() {
    let root = temp_dir();
    let r = reviewer(&root);
    assert_eq!(
        r.review(&request(), &CancelToken::new()),
        Err(ReviewError::NoPick)
    );
    let _ = std::fs::remove_dir_all(&root);
}
