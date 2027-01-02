use super::*;
use notchling_engine::delegate::agy_trust::{self, Trusted};

#[path = "agy_cli_active_tests.rs"]
mod active;
use active::on_active;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-agy-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn deps_in(root: &Path) -> Deps {
    let folders = notchling_engine::delegate::real::Folders {
        home: root.join("home"),
        codex_home: root.join("home/.codex"),
        antigravity: root.join("home/.gemini/antigravity-cli"),
        claude_json: root.join("home/.claude.json"),
        path: String::new(),
        network: false,
        continue_after_network: true,
        catalog_file: root.join("catalog.json"),
        quota_dir: None,
    };
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    notchling_engine::delegate::real::deps(&folders, stop)
}

fn staged_reply(home: &Path) -> Value {
    json!({"active": false, "id": "2", "email": "b@example.com", "home": home.to_string_lossy(), "claim": "c0ffee"})
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|a| a.to_string()).collect()
}

#[test]
fn a_staged_login_becomes_a_target_and_the_active_one_none() {
    let target = target_of(&staged_reply(Path::new("/d/home")))
        .unwrap()
        .unwrap();
    assert_eq!(target.id, "2");
    assert_eq!(target.claim, "c0ffee");
    assert_eq!(target.home, PathBuf::from("/d/home"));
    assert_eq!(
        target_of(&json!({"active": true, "email": "a@example.com"})).unwrap(),
        None
    );
    assert!(target_of(&json!({"active": false, "id": "2", "email": "e", "home": "/h"})).is_err());
}

#[test]
fn the_cli_claims_runs_in_the_private_home_and_releases_with_its_claim() {
    let root = scratch("wiring");
    let staged = root.join("staged/home");
    let mut deps = deps_in(&root);
    let mut sent: Vec<(String, Value)> = Vec::new();
    let reply = staged_reply(&staged);
    let mut call = |op: &str, body: Value| -> Result<Value, Failure> {
        sent.push((op.to_string(), body));
        Ok(if op == DELEGATE_AGY_ACCOUNT {
            reply.clone()
        } else {
            json!({"ok": true})
        })
    };
    let home = root.join("home");
    let agy_dir = home.join(".gemini/antigravity-cli");
    let places = Places {
        real_home: &home,
        agy_dir: &agy_dir,
        cargo_home: None,
    };
    let given = args(&[
        "agy",
        "--account",
        "auto",
        "--model",
        "gemini-3.8-flash",
        "x",
    ]);
    let target = begin(&mut call, &mut deps, (&given, &root), &places)
        .unwrap()
        .unwrap();
    assert_eq!(deps.agy_home, Some(staged.clone()));
    release(&mut call, &target);
    drop(call);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].0, DELEGATE_AGY_ACCOUNT);
    let timeout = notchling_engine::delegate::options::parse(&given, &root, Some(&home))
        .unwrap()
        .options
        .timeout;
    assert_eq!(
        sent[0].1,
        json!({
            "account": "auto",
            "model": "gemini-3.8-flash",
            "pid": std::process::id(),
            "lease": (timeout + LEASE_MARGIN).as_secs(),
        })
    );
    assert_eq!(sent[1].0, DELEGATE_AGY_DONE);
    assert_eq!(sent[1].1, json!({"id": "2", "claim": "c0ffee"}));
}

fn login(id: &str, home: &Path) -> AgyTarget {
    AgyTarget {
        program: None,
        id: id.to_string(),
        email: format!("{id}@example.com"),
        home: home.to_path_buf(),
        claim: format!("claim-{id}"),
    }
}

fn limited() -> Outcome {
    let mut outcome = Outcome::new(Tool::Agy);
    outcome.error = Some("Model quota exceeded.".to_string());
    outcome
}

fn job(account: &str) -> Job {
    Job {
        account: account.to_string(),
        model: Some("gemini-3.8-flash".to_string()),
        base: args(&["agy", "--timeout", "600", "--", "x"]),
        timeout: Duration::from_secs(600),
        rule: None,
    }
}

struct Followed {
    code: i32,
    sent: Vec<(String, Value)>,
    runs: Vec<Option<String>>,
    fresh: Vec<bool>,
    note: String,
}

fn follow_with(root: &Path, job: &Job, outcomes: Vec<Option<Outcome>>, next: Value) -> Followed {
    follow_failing(root, job, outcomes, next, false)
}

fn follow_failing(
    root: &Path,
    job: &Job,
    outcomes: Vec<Option<Outcome>>,
    next: Value,
    fail: bool,
) -> Followed {
    let home = root.join("home");
    let agy_dir = home.join(".gemini/antigravity-cli");
    let places = Places {
        real_home: &home,
        agy_dir: &agy_dir,
        cargo_home: None,
    };
    let mut sent: Vec<(String, Value)> = Vec::new();
    let mut call = |op: &str, body: Value| -> Result<Value, Failure> {
        sent.push((op.to_string(), body));
        Ok(if op == DELEGATE_AGY_ACCOUNT {
            next.clone()
        } else {
            json!({"ok": true})
        })
    };
    let queue = std::cell::RefCell::new(outcomes);
    let last = || queue.borrow_mut().remove(0);
    let mut runs: Vec<Option<String>> = Vec::new();
    let mut fresh: Vec<bool> = Vec::new();
    let mut run = |seat: &Seat, _left: Duration, stall: bool| {
        let target = seat.login();
        runs.push(target.map(|t| t.id.clone()));
        fresh.push(stall);
        if fail {
            Err(Failure::failed("not prepared"))
        } else {
            Ok(0)
        }
    };
    let left = || Duration::from_secs(300);
    let mut note: Vec<u8> = Vec::new();
    let code = follow(
        &mut call,
        job,
        (login("b", &root.join("b/home")), 1),
        &places,
        Runner {
            last: &last,
            run: &mut run,
            left: &left,
        },
        &mut note,
    );
    drop(call);
    Followed {
        code,
        sent,
        runs,
        fresh,
        note: String::from_utf8(note).unwrap(),
    }
}

#[test]
fn a_run_that_did_not_hit_its_limit_is_released_and_keeps_its_code() {
    let root = scratch("no-hit");
    let ran = follow_with(&root, &job("auto"), vec![None], json!({}));
    assert_eq!(ran.code, 1);
    assert!(ran.runs.is_empty());
    assert_eq!(ran.sent.len(), 1);
    assert_eq!(ran.sent[0].0, DELEGATE_AGY_DONE);
    assert_eq!(ran.sent[0].1, json!({"id": "b", "claim": "claim-b"}));
}

#[test]
fn auto_moves_to_the_next_login_with_room_and_says_so() {
    let root = scratch("auto-next");
    let next = json!({"active": false, "id": "c", "email": "c@example.com",
        "home": root.join("c/home").to_string_lossy(), "claim": "claim-c"});
    let ran = follow_with(&root, &job("auto"), vec![Some(limited()), None], next);
    assert_eq!(ran.code, 0);
    assert_eq!(ran.runs, vec![Some("c".to_string())]);
    assert_eq!(ran.fresh, vec![false]);
    let ops: Vec<&str> = ran.sent.iter().map(|(op, _)| op.as_str()).collect();
    assert_eq!(
        ops,
        vec![DELEGATE_AGY_DONE, DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE]
    );
    assert_eq!(ran.sent[1].1["account"], "auto");
    assert_eq!(ran.sent[1].1["skip"], json!(["b"]));
    assert_eq!(ran.sent[2].1, json!({"id": "c", "claim": "claim-c"}));
    assert!(ran.note.contains("b@example.com"), "{}", ran.note);
    assert!(ran.note.contains("c@example.com"), "{}", ran.note);
}

fn stalled() -> Outcome {
    let mut outcome = Outcome::new(Tool::Agy);
    outcome.error = Some("Stopped after 21 min with no new output.".to_string());
    outcome.code = Some(notchling_engine::delegate::watchdog::STALLED.to_string());
    outcome.quiet_secs = Some(1260);
    outcome
}

#[test]
fn auto_runs_a_stalled_job_once_more_on_the_next_login() {
    let root = scratch("auto-stall");
    let next = json!({"active": false, "id": "c", "email": "c@example.com",
        "home": root.join("c/home").to_string_lossy(), "claim": "claim-c"});
    let ran = follow_with(
        &root,
        &job("auto"),
        vec![Some(stalled()), Some(stalled())],
        next,
    );
    assert_eq!(ran.runs, vec![Some("c".to_string())]);
    assert_eq!(ran.fresh, vec![true]);
    assert_eq!(ran.code, 0);
    assert_eq!(ran.sent[1].1["skip"], json!(["b"]));
    assert!(ran
        .note
        .contains(&notchling_locale::delegate::stalled_retried(
            "b@example.com",
            "21",
            "c@example.com"
        )));
}

#[test]
fn a_stall_whose_processes_did_not_all_end_is_not_run_again() {
    let root = scratch("unclean-stall");
    let mut unclean = stalled();
    unclean.ended_unclean = true;
    let ran = follow_with(&root, &job("auto"), vec![Some(unclean)], json!({}));
    assert_eq!(ran.code, 1);
    assert!(ran.runs.is_empty());
    let ops: Vec<&str> = ran.sent.iter().map(|(op, _)| op.as_str()).collect();
    assert_eq!(ops, vec![DELEGATE_AGY_DONE]);
    assert_eq!(
        ran.note.trim_end(),
        notchling_locale::delegate::stalled_not_retried("b@example.com", "21")
    );
}

#[test]
fn a_stall_rerun_starts_a_new_conversation() {
    let given = args(&[
        "agy",
        "--session",
        "old",
        "--timeout",
        "60",
        "--json",
        "--",
        "--session",
        "x",
    ]);
    assert_eq!(
        without_session(&given),
        args(&["agy", "--timeout", "60", "--json", "--", "--session", "x"])
    );
}

#[test]
fn a_stalled_job_on_a_named_login_or_with_no_login_left_keeps_its_code() {
    let root = scratch("named-stall");
    let ran = follow_with(
        &root,
        &job("b@example.com"),
        vec![Some(stalled())],
        json!({}),
    );
    assert_eq!(ran.code, 1);
    assert!(ran.runs.is_empty());
    assert!(ran.note.is_empty(), "{}", ran.note);
    let refused = json!({"refused": {"code": "limit_reached", "message": "none"}});
    let ran = follow_with(&root, &job("auto"), vec![Some(stalled())], refused);
    assert_eq!(ran.code, 1);
    assert!(ran.runs.is_empty());
}

#[test]
fn a_named_login_that_hits_its_limit_stops_with_exit_7() {
    let root = scratch("named-limit");
    let ran = follow_with(
        &root,
        &job("b@example.com"),
        vec![Some(limited())],
        json!({}),
    );
    assert_eq!(ran.code, contract::BUSY);
    assert!(ran.runs.is_empty());
    assert_eq!(ran.sent.len(), 1);
    assert!(ran.note.contains("b@example.com"), "{}", ran.note);
}

#[test]
fn auto_with_no_login_left_stops_with_exit_7() {
    let root = scratch("auto-none");
    let refused = json!({"refused": {"code": "limit_reached", "message": "none"}});
    let ran = follow_with(&root, &job("auto"), vec![Some(limited())], refused);
    assert_eq!(ran.code, contract::BUSY);
    assert!(ran.runs.is_empty());
}

#[test]
fn the_runs_conversation_and_logs_are_kept_but_never_its_token_or_settings() {
    let root = scratch("keep-files");
    let scoped = root.join("scoped");
    let real = root.join("real");
    std::fs::create_dir_all(scoped.join("brain/conv-1")).unwrap();
    std::fs::create_dir_all(scoped.join("logs")).unwrap();
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(scoped.join("brain/conv-1/turn.md"), "hello").unwrap();
    std::fs::write(scoped.join("logs/run.log"), "log").unwrap();
    std::fs::write(scoped.join("antigravity-oauth-token"), "secret").unwrap();
    std::fs::write(scoped.join("settings.json"), "{}").unwrap();
    std::fs::write(real.join("settings.json"), "mine").unwrap();
    std::fs::create_dir_all(real.join("logs")).unwrap();
    std::fs::write(real.join("logs/run.log"), "older").unwrap();
    assert_eq!(keep_run_files(&scoped, &real), (1, Vec::new()));
    assert_eq!(
        std::fs::read_to_string(real.join("brain/conv-1/turn.md")).unwrap(),
        "hello"
    );
    assert_eq!(
        std::fs::read_to_string(real.join("logs/run.log")).unwrap(),
        "older"
    );
    assert_eq!(
        std::fs::read_to_string(real.join("settings.json")).unwrap(),
        "mine"
    );
    assert!(!real.join("antigravity-oauth-token").exists());
    assert_eq!(
        keep_run_files(&root.join("missing"), &real),
        (0, Vec::new())
    );
}

#[test]
fn a_private_home_turns_off_switching_the_active_login_on_a_limit() {
    let root = scratch("no-switch");
    let mut deps = deps_in(&root);
    deps.quota_switch = Some(std::sync::Arc::new(
        crate::delegate_quota_cli::SocketQuota {
            home: root.join("home"),
            socket: root.join("no.sock"),
            codex_scope: String::new(),
        },
    ));
    let home = root.join("home");
    let agy_dir = home.join(".gemini/antigravity-cli");
    let places = Places {
        real_home: &home,
        agy_dir: &agy_dir,
        cargo_home: None,
    };
    point_at(&mut deps, &login("b", &root.join("b/home")), &places).unwrap();
    assert!(deps.quota_switch.is_none());
}

#[test]
fn a_refused_login_exits_4_and_nothing_runs_or_is_released() {
    let root = scratch("refused");
    let mut deps = deps_in(&root);
    let mut sent = 0;
    let mut call = |_: &str, _: Value| -> Result<Value, Failure> {
        sent += 1;
        Ok(json!({"refused": {"code": "in_use", "message": "held"}}))
    };
    let home = root.join("home");
    let places = Places {
        real_home: &home,
        agy_dir: &home,
        cargo_home: None,
    };
    let failure = begin(
        &mut call,
        &mut deps,
        (&args(&["agy", "--account", "b@example.com", "x"]), &root),
        &places,
    )
    .unwrap_err();
    drop(call);
    assert_eq!(failure.exit, contract::REFUSED);
    assert_eq!(failure.exit, 4);
    assert_eq!(failure.reason, "in_use");
    assert_eq!(sent, 1);
    assert_eq!(deps.agy_home, None);
}

#[test]
fn without_an_account_or_on_the_active_login_the_job_runs_as_before() {
    let root = scratch("plain");
    let mut deps = deps_in(&root);
    let mut sent = 0;
    let mut call = |_: &str, _: Value| -> Result<Value, Failure> {
        sent += 1;
        Ok(json!({"active": true, "email": "a@example.com"}))
    };
    let home = root.join("home");
    let places = Places {
        real_home: &home,
        agy_dir: &home,
        cargo_home: None,
    };
    let plain = begin(&mut call, &mut deps, (&args(&["agy", "x"]), &root), &places).unwrap();
    let codex = begin(
        &mut call,
        &mut deps,
        (&args(&["codex", "x"]), &root),
        &places,
    )
    .unwrap();
    let active = begin(
        &mut call,
        &mut deps,
        (&args(&["agy", "--account", "auto", "x"]), &root),
        &places,
    )
    .unwrap();
    drop(call);
    assert_eq!((plain, codex, active), (None, None, None));
    assert_eq!(sent, 1);
    assert_eq!(deps.agy_home, None);
}

#[test]
fn the_workspace_is_trusted_in_the_private_settings_and_never_in_the_real_ones() {
    let root = scratch("trust");
    let home = root.join("home");
    let agy_dir = home.join(".gemini/antigravity-cli");
    std::fs::create_dir_all(&agy_dir).unwrap();
    let real_settings = "{\"theme\": \"dark\"}\n";
    std::fs::write(agy_dir.join("settings.json"), real_settings).unwrap();
    let folder = root.join("work");
    std::fs::create_dir_all(&folder).unwrap();
    let canonical = std::fs::canonicalize(&folder).unwrap();
    let mut projects = serde_json::Map::new();
    projects.insert(
        canonical.to_string_lossy().into_owned(),
        json!({"hasTrustDialogAccepted": true}),
    );
    let claude_json = json!({ "projects": projects });
    std::fs::write(home.join(".claude.json"), claude_json.to_string()).unwrap();
    let mut deps = deps_in(&root);
    let target = AgyTarget {
        program: None,
        id: "2".into(),
        email: "b@example.com".into(),
        home: root.join("staged/home"),
        claim: "c".into(),
    };
    let places = Places {
        real_home: &home,
        agy_dir: &agy_dir,
        cargo_home: None,
    };
    point_at(&mut deps, &target, &places).unwrap();
    let files = deps.agy_trust.clone().unwrap();
    let private = target.home.join(".gemini/antigravity-cli/settings.json");
    assert_eq!(files.settings, private);
    assert_eq!(files.claude_json, home.join(".claude.json"));
    assert!(matches!(
        agy_trust::trust(&files, &folder),
        Trusted::Added(_)
    ));
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&private).unwrap()).unwrap();
    assert_eq!(written["theme"], "dark");
    assert!(written["trustedWorkspaces"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str() == Some(canonical.to_string_lossy().as_ref())));
    assert_eq!(
        std::fs::read_to_string(agy_dir.join("settings.json")).unwrap(),
        real_settings
    );
    assert_eq!(
        deps.agy_media_root,
        target.home.join(".gemini/antigravity-cli/brain")
    );
}

#[test]
fn only_brain_conversations_and_logs_are_kept() {
    let root = scratch("allowlist");
    let scoped = root.join("scoped");
    let real = root.join("real");
    for dir in ["conversations", "cache", "brain"] {
        std::fs::create_dir_all(scoped.join(dir)).unwrap();
    }
    std::fs::write(scoped.join("conversations/c.pb"), "c").unwrap();
    std::fs::write(scoped.join("cache/blob"), "x").unwrap();
    std::fs::write(scoped.join("notes.txt"), "x").unwrap();
    std::fs::write(scoped.join("installation_id"), "x").unwrap();
    assert_eq!(keep_run_files(&scoped, &real), (1, Vec::new()));
    assert!(real.join("conversations/c.pb").exists());
    assert!(real.join("brain").is_dir());
    assert!(!real.join("cache").exists());
    assert!(!real.join("notes.txt").exists());
    assert!(!real.join("installation_id").exists());
}

#[cfg(unix)]
#[test]
fn a_symlinked_folder_below_the_real_antigravity_folder_is_refused() {
    let root = scratch("link-dir");
    let scoped = root.join("scoped");
    let real = root.join("real");
    let outside = root.join("outside");
    std::fs::create_dir_all(scoped.join("logs")).unwrap();
    std::fs::create_dir_all(scoped.join("brain/conv-1")).unwrap();
    std::fs::write(scoped.join("logs/run.log"), "log").unwrap();
    std::fs::write(scoped.join("brain/conv-1/turn.md"), "t").unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(real.join("brain")).unwrap();
    std::os::unix::fs::symlink(&outside, real.join("logs")).unwrap();
    assert!(!keep_run_files(&scoped, &real).1.is_empty());
    assert!(!outside.join("run.log").exists());
    let other = root.join("other");
    std::fs::create_dir_all(other.join("brain")).unwrap();
    std::os::unix::fs::symlink(&outside, other.join("brain/conv-1")).unwrap();
    assert!(!keep_run_files(&scoped, &other).1.is_empty());
    assert!(!outside.join("turn.md").exists());
}

#[cfg(unix)]
#[test]
fn a_symlinked_file_in_the_real_folder_is_never_written_through() {
    let root = scratch("link-file");
    let scoped = root.join("scoped");
    let real = root.join("real");
    std::fs::create_dir_all(scoped.join("logs")).unwrap();
    std::fs::create_dir_all(real.join("logs")).unwrap();
    std::fs::write(scoped.join("logs/new.log"), "log").unwrap();
    let outside = root.join("outside.txt");
    std::os::unix::fs::symlink(&outside, real.join("logs/new.log")).unwrap();
    assert_eq!(keep_run_files(&scoped, &real).0, 0);
    assert!(!outside.exists());
}

#[test]
fn a_rerun_that_cannot_start_still_keeps_the_new_logins_files_before_release() {
    let root = scratch("rerun-fails");
    let c_home = root.join("c/home");
    let c_agy = c_home.join(".gemini/antigravity-cli");
    std::fs::create_dir_all(c_agy.join("logs")).unwrap();
    std::fs::write(c_agy.join("logs/c.log"), "c").unwrap();
    let next = json!({"active": false, "id": "c", "email": "c@example.com",
        "home": c_home.to_string_lossy(), "claim": "claim-c"});
    let ran = follow_failing(&root, &job("auto"), vec![Some(limited())], next, true);
    assert_eq!(ran.code, contract::FAILED);
    let ops: Vec<&str> = ran.sent.iter().map(|(op, _)| op.as_str()).collect();
    assert_eq!(
        ops,
        vec![DELEGATE_AGY_DONE, DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE]
    );
    assert!(root
        .join("home/.gemini/antigravity-cli/logs/c.log")
        .exists());
}

#[test]
fn the_private_home_gets_a_gitconfig_without_credential_helpers() {
    let root = scratch("gitconfig");
    let mut deps = deps_in(&root);
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = Ann\n\temail = ann@example.com\n[credential]\n\thelper = osxkeychain\n",
    )
    .unwrap();
    let agy_dir = home.join(".gemini/antigravity-cli");
    let places = Places {
        real_home: &home,
        agy_dir: &agy_dir,
        cargo_home: None,
    };
    let scoped = root.join("b/home");
    point_at(&mut deps, &login("b", &scoped), &places).unwrap();
    let text = std::fs::read_to_string(scoped.join(".gitconfig")).unwrap();
    assert!(text.contains("ann@example.com"), "{text}");
    assert!(!text.contains("helper"), "{text}");
}

#[cfg(unix)]
#[test]
fn a_refused_folder_does_not_skip_the_others_and_every_error_is_reported() {
    let root = scratch("collect");
    let scoped = root.join("scoped");
    let real = root.join("real");
    let outside = root.join("outside");
    for dir in ["brain", "conversations", "logs"] {
        std::fs::create_dir_all(scoped.join(dir)).unwrap();
        std::fs::write(scoped.join(dir).join("f"), dir).unwrap();
    }
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&outside, real.join("brain")).unwrap();
    let (copied, errors) = keep_run_files(&scoped, &real);
    assert_eq!(copied, 2);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(real.join("conversations/f").exists());
    assert!(real.join("logs/f").exists());
    assert!(!outside.join("f").exists());
}

#[cfg(unix)]
#[test]
fn a_source_that_is_a_symlink_is_not_followed_and_a_failed_copy_leaves_no_temp() {
    let root = scratch("nofollow");
    let secret = root.join("secret");
    std::fs::write(&secret, "token").unwrap();
    let link = root.join("link");
    std::os::unix::fs::symlink(&secret, &link).unwrap();
    let to = root.join("out/copied");
    std::fs::create_dir_all(root.join("out")).unwrap();
    assert!(copy_new(&link, &root, &to).is_err());
    assert!(!to.exists());
    let folder = root.join("a-folder");
    std::fs::create_dir_all(&folder).unwrap();
    assert!(copy_new(&folder, &root, &to).is_err());
    assert!(!to.exists());
    let left: Vec<_> = std::fs::read_dir(root.join("out")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

#[cfg(unix)]
#[test]
fn the_private_cargo_home_links_the_caches_of_the_users_cargo_home_when_set() {
    let root = scratch("cargo-home");
    let mut deps = deps_in(&root);
    let home = root.join("home");
    let agy_dir = home.join(".gemini/antigravity-cli");
    let custom = root.join("custom-cargo");
    std::fs::create_dir_all(custom.join("registry")).unwrap();
    std::fs::create_dir_all(custom.join("git")).unwrap();
    std::fs::create_dir_all(home.join(".cargo/registry")).unwrap();
    let places = Places {
        real_home: &home,
        agy_dir: &agy_dir,
        cargo_home: Some(&custom),
    };
    let scoped = root.join("b/home");
    point_at(&mut deps, &login("b", &scoped), &places).unwrap();
    assert_eq!(
        std::fs::read_link(scoped.join(".cargo/registry")).unwrap(),
        custom.join("registry")
    );
    assert_eq!(
        std::fs::read_link(scoped.join(".cargo/git")).unwrap(),
        custom.join("git")
    );
    assert_eq!(real_cargo(None, &home), home.join(".cargo"));
    assert_eq!(real_cargo(Some(Path::new("")), &home), home.join(".cargo"));
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_in_any_folder_below_the_antigravity_folder_is_refused() {
    let root = scratch("deep-link");
    let real = root.join("real");
    let outside = root.join("outside");
    std::fs::create_dir_all(real.join("brain")).unwrap();
    std::fs::create_dir_all(outside.join("sub")).unwrap();
    std::os::unix::fs::symlink(&outside, real.join("brain/conv")).unwrap();
    let source = root.join("source");
    std::fs::write(&source, "data").unwrap();
    let to = real.join("brain/conv/sub/file");
    assert!(copy_new(&source, &real, &to).is_err());
    assert!(!outside.join("sub/file").exists());
    let left: Vec<_> = std::fs::read_dir(outside.join("sub")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

#[cfg(unix)]
#[test]
fn a_temporary_name_is_random_and_a_stale_one_of_ours_is_removed() {
    let root = scratch("stale-temp");
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let source = root.join("source");
    std::fs::write(&source, "data").unwrap();
    let fixed = out.join(format!(".file.nl-{}", std::process::id()));
    let stale = out.join(".file.nl-0123abcd");
    let fresh = out.join(".file.nl-fresh");
    let long_ago =
        std::time::SystemTime::now() - std::time::Duration::from_secs(STALE_TEMP_SECS + 60);
    for path in [&fixed, &stale] {
        std::fs::File::create(path)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
    }
    std::fs::write(&fresh, "").unwrap();
    let to = out.join("file");
    assert!(copy_new(&source, &root, &to).unwrap());
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "data");
    assert!(!fixed.exists());
    assert!(!stale.exists());
    assert!(fresh.exists());
    let mut names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![".file.nl-fresh".to_string(), "file".to_string()]
    );
}

#[test]
fn move_updates_only_the_requested_agy_conversation_in_the_private_home() {
    let root = scratch("resume-only");
    let real = root.join("real");
    let private = root.join("private");
    for dir in ["brain/session", "conversations", "brain/unrelated"] {
        std::fs::create_dir_all(real.join(dir)).unwrap();
    }
    std::fs::create_dir_all(&private).unwrap();
    for file in [
        "brain/session/page",
        "conversations/session.pb",
        "conversations/other.pb",
        "brain/unrelated/page",
    ] {
        std::fs::write(real.join(file), file).unwrap();
    }
    seed_conversation(&real, &private, "session");
    assert!(private.join("brain/session/page").exists());
    assert!(private.join("conversations/session.pb").exists());
    assert!(!private.join("conversations/other.pb").exists());
    assert!(!private.join("brain/unrelated").exists());
}

#[test]
fn a_busy_store_is_asked_again_until_the_claim_is_made() {
    let mut asked = 0;
    let mut call = |_: &str, _: Value| -> Result<Value, Failure> {
        asked += 1;
        Ok(if asked < 3 {
            json!({"refused": {"code": "busy", "message": "busy", "ask": ""}})
        } else {
            staged_reply(Path::new("/d/home"))
        })
    };
    let seat = seat(&mut call, ("2", &job("2")), &[], Duration::from_secs(5)).unwrap();
    assert!(matches!(seat, Seat::Login(target) if target.id == "2"));
    assert_eq!(asked, 3);
}

#[test]
fn a_store_that_stays_busy_refuses_within_the_jobs_time() {
    let started = std::time::Instant::now();
    let mut call = |_: &str, _: Value| -> Result<Value, Failure> {
        Ok(json!({"refused": {"code": "busy", "message": "busy", "ask": ""}}))
    };
    assert!(seat(&mut call, ("2", &job("2")), &[], Duration::from_millis(200)).is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_resumed_conversation_goes_back_whole_and_a_newer_real_copy_is_kept() {
    let root = scratch("resume-back");
    let scoped = root.join("scoped");
    let real = root.join("real");
    let age = |path: &Path, secs: u64| {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(secs))
            .unwrap();
    };
    for home in [&scoped, &real] {
        std::fs::create_dir_all(home.join("conversations")).unwrap();
        std::fs::create_dir_all(home.join("brain/c1")).unwrap();
    }
    std::fs::write(real.join("conversations/c1.pb"), "one").unwrap();
    age(&real.join("conversations/c1.pb"), 60);
    std::fs::write(scoped.join("conversations/c1.pb"), "one two").unwrap();
    std::fs::write(scoped.join("brain/c1/notes.md"), "run").unwrap();
    age(&scoped.join("brain/c1/notes.md"), 60);
    std::fs::write(real.join("brain/c1/notes.md"), "mine").unwrap();
    let (copied, errors) = keep_run_files(&scoped, &real);
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(copied, 1);
    assert_eq!(
        std::fs::read_to_string(real.join("conversations/c1.pb")).unwrap(),
        "one two"
    );
    assert_eq!(
        std::fs::read_to_string(real.join("brain/c1/notes.md")).unwrap(),
        "mine"
    );
    assert_eq!(keep_run_files(&scoped, &real).0, 0);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn active_named_account_and_active_auto_fallback_keep_pool_and_quota_switch_off() {
    let root = scratch("active-named");
    let home = root.join("home");
    let agy_dir = home.join(".gemini/antigravity-cli");
    let places = Places {
        real_home: &home,
        agy_dir: &agy_dir,
        cargo_home: None,
    };
    let quota = std::sync::Arc::new(crate::delegate_quota_cli::SocketQuota {
        home: home.clone(),
        socket: root.join("no.sock"),
        codex_scope: String::new(),
    });
    let mut deps = deps_in(&root);
    deps.pool = Some(quota.clone());
    let plans = notchling_engine::delegate::plan_use::Plans::of(quota.clone());
    deps.plans = Some(plans.clone());
    deps.quota_switch = Some(quota.clone());
    let mut active_call = |_: &str, _: Value| -> Result<Value, Failure> {
        Ok(json!({"active": true, "email": "a@example.com"}))
    };
    let named = job("a@example.com");
    let picked = prepare_seat(&mut active_call, &mut deps, &named, &places).unwrap();
    assert_eq!(picked, on_active());
    assert!(deps.pool.is_none());
    assert!(deps.quota_switch.is_none());

    let mut sent: Vec<(String, Value)> = Vec::new();
    let mut no_next = |op: &str, body: Value| -> Result<Value, Failure> {
        sent.push((op.to_string(), body));
        Ok(json!({}))
    };
    let named_queue = std::cell::RefCell::new(vec![Some(limited())]);
    let named_last = || named_queue.borrow_mut().remove(0);
    let mut named_runs = 0;
    let mut named_run = |_: &Seat, _: Duration, _: bool| {
        named_runs += 1;
        Ok(0)
    };
    let left = || Duration::from_secs(300);
    let mut note = Vec::new();
    let named_code = follow_seat(
        &mut no_next,
        &named,
        (on_active(), 1),
        &places,
        Runner {
            last: &named_last,
            run: &mut named_run,
            left: &left,
        },
        &mut note,
    );
    drop(no_next);
    assert_eq!(named_code, contract::BUSY);
    assert_eq!(named_runs, 0);
    assert!(sent.is_empty());

    let mut auto_sent: Vec<(String, Value)> = Vec::new();
    let next = json!({
        "active": false,
        "id": "c",
        "email": "c@example.com",
        "home": root.join("c/home").to_string_lossy(),
        "claim": "claim-c",
    });
    let mut auto_call = |op: &str, body: Value| -> Result<Value, Failure> {
        auto_sent.push((op.to_string(), body));
        Ok(if op == DELEGATE_AGY_ACCOUNT {
            next.clone()
        } else {
            json!({"ok": true})
        })
    };
    let auto_queue = std::cell::RefCell::new(vec![Some(limited()), None]);
    let auto_last = || auto_queue.borrow_mut().remove(0);
    let mut auto_runs = Vec::new();
    let mut auto_run = |seat: &Seat, _: Duration, _: bool| {
        auto_runs.push(seat.login().map(|t| t.id.clone()));
        Ok(0)
    };
    let auto_code = follow_seat(
        &mut auto_call,
        &job("auto"),
        (on_active(), 1),
        &places,
        Runner {
            last: &auto_last,
            run: &mut auto_run,
            left: &left,
        },
        &mut note,
    );
    drop(auto_call);
    assert_eq!(auto_code, 0);
    assert_eq!(auto_runs, vec![Some("c".to_string())]);
    assert_eq!(auto_sent[0].1["skip"], json!(["a@example.com"]));

    let seen: notchling_engine::delegate::deps::OutcomeSeen = std::sync::Arc::new(|_| {});
    let base = deps_in(&root);
    let seen_copy = seen.clone();
    let active_rerun = rerun_deps(base, quota.clone(), seen_copy, &on_active(), &places).unwrap();
    assert!(active_rerun.pool.is_none());
    assert!(active_rerun.quota_switch.is_none());
    let on = |deps: &Deps| deps.plans.as_ref().map(|plans| plans.account.clone());
    assert_eq!(on(&deps), Some(None));
    let mut base = deps_in(&root);
    base.plans = Some(plans);
    let private_rerun = rerun_deps(
        base,
        quota,
        seen,
        &Seat::Login(login("c", &root.join("c/home"))),
        &places,
    )
    .unwrap();
    assert_eq!(on(&private_rerun), Some(Some("c".to_string())));
    assert!(private_rerun.pool.is_none());
    assert!(private_rerun.quota_switch.is_none());
    assert!(private_rerun.agy_reading.is_some());
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn copy_new_refuses_a_symlinked_source_even_when_the_destination_already_exists() {
    let root = scratch("link-source-existing");
    let scoped = root.join("scoped");
    let real = root.join("real");
    std::fs::create_dir_all(scoped.join("logs")).unwrap();
    std::fs::create_dir_all(real.join("logs")).unwrap();
    let outside = root.join("outside.txt");
    std::fs::write(&outside, "same").unwrap();
    let dest = real.join("logs/run.log");
    std::fs::write(&dest, "same").unwrap();
    let link = scoped.join("logs/run.log");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    assert!(copy_new(&link, &real, &dest).is_err());
    let _ = std::fs::remove_dir_all(&root);
}
