use super::*;
use notchling_engine::delegate::agy_trust::{self, Trusted};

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
    assert_eq!(
        sent[0].1,
        json!({"account": "auto", "model": "gemini-3.8-flash"})
    );
    assert_eq!(sent[1].0, DELEGATE_AGY_DONE);
    assert_eq!(sent[1].1, json!({"id": "2", "claim": "c0ffee"}));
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
        id: "2".into(),
        email: "b@example.com".into(),
        home: root.join("staged/home"),
        claim: "c".into(),
    };
    let places = Places {
        real_home: &home,
        agy_dir: &agy_dir,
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
