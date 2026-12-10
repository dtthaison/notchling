use super::*;

#[test]
fn a_staged_login_becomes_a_target_and_the_active_one_none() {
    let reply = json!({"active": false, "id": "2", "email": "b@example.com", "home": "/data/agy-delegate/x/home"});
    assert_eq!(
        target_of(&reply).unwrap(),
        Some(AgyTarget {
            id: "2".into(),
            email: "b@example.com".into(),
            home: PathBuf::from("/data/agy-delegate/x/home"),
        })
    );
    assert_eq!(
        target_of(&json!({"active": true, "email": "a@example.com"})).unwrap(),
        None
    );
}

#[test]
fn a_refusal_exits_refused_with_its_code() {
    let failure =
        target_of(&json!({"refused": {"code": "in_use", "message": "held"}})).unwrap_err();
    assert_eq!(failure.exit, contract::REFUSED);
    assert_eq!(failure.reason, "in_use");
}

#[test]
fn the_run_points_agy_and_its_trust_file_at_the_private_home() {
    let none = PathBuf::from("/nonexistent-notchling-test");
    let folders = notchling_engine::delegate::real::Folders {
        home: none.clone(),
        codex_home: none.join("codex"),
        antigravity: none.join("agy"),
        claude_json: none.join("claude.json"),
        path: String::new(),
        network: false,
        catalog_file: none.join("catalog.json"),
        quota_dir: None,
    };
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut deps = notchling_engine::delegate::real::deps(&folders, stop);
    deps.agy_trust = Some(Files {
        claude_json: PathBuf::from("/Users/me/.claude.json"),
        settings: PathBuf::from("/Users/me/.gemini/antigravity-cli/settings.json"),
    });
    let target = AgyTarget {
        id: "2".into(),
        email: "b@example.com".into(),
        home: PathBuf::from("/data/agy-delegate/x/home"),
    };
    point_at(
        &mut deps,
        &target,
        Path::new("/Users/me"),
        Path::new("/Users/me/.gemini/antigravity-cli"),
    );
    assert_eq!(deps.agy_home, Some(target.home.clone()));
    assert_eq!(
        deps.agy_media_root,
        PathBuf::from("/data/agy-delegate/x/home/.gemini/antigravity-cli/brain")
    );
    let files = deps.agy_trust.unwrap();
    assert_eq!(
        files.settings,
        PathBuf::from("/data/agy-delegate/x/home/.gemini/antigravity-cli/settings.json")
    );
    assert_eq!(files.claude_json, PathBuf::from("/Users/me/.claude.json"));
}
