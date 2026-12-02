use super::*;

fn confine_folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-agy-confine-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "x").unwrap();
    std::fs::write(dir.join("tests/old.rs"), "x").unwrap();
    std::fs::canonicalize(dir).unwrap()
}

#[test]
fn agy_confined_writer_asks_before_editing_in_default_mode() {
    for initial_mode in ["default", "accept-edits"] {
        let dir = crate::delegate::test_support::scratch("confined-mode");
        let path = dir.join("AGENTS.md");
        let ask = asking_with("edit", json!({"rawInput": {"Path": path}}), json!("q"));
        let responder = agent(Arc::new(move |h, m| {
            let settings = set_options(h);
            let mode = settings
                .iter()
                .rev()
                .find(|(id, _)| id == "mode")
                .map_or(initial_mode, |(_, value)| value.as_str());
            if mode == "default" {
                ask(h, m);
            } else {
                std::fs::write(&path, "edited").unwrap();
                plain_text_turn()(h, m);
            }
        }));
        let mut rig = rig_with(Arc::new(move |m, h| {
            if m["method"] == "session/load" {
                let mut config = config();
                config[2]["currentValue"] = json!(initial_mode);
                answer(
                    h,
                    m,
                    json!({"sessionId": "sess-1", "configOptions": config}),
                );
            } else {
                responder(m, h);
            }
        }));
        rig.deps.confine = true;
        let mut options = rig.options(Tool::Agy, "x");
        options.write = true;
        options.folder = dir.to_string_lossy().into_owned();
        if initial_mode != "default" {
            options.session = Some("sess-1".into());
        }
        let (outcome, _) = run_it(&rig, &options);
        let edited = dir.join("AGENTS.md").exists();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(outcome.error, None, "{outcome:?}");
        assert!(!edited, "{initial_mode}");
        let handle = rig.agy.spawned().remove(0);
        assert_eq!(
            replies_to(&handle, &json!("q"))[0]["result"]["outcome"]["optionId"],
            "deny"
        );
    }
}

#[test]
fn agy_confined_edit_inside_the_folder_is_allowed() {
    let dir = confine_folder("inside");
    let path = dir.join("src/a.rs");
    let call = json!({"locations": [{"path": path}]});
    let (option, declined) = confined(call, "edit", &dir);
    assert_eq!(option, "allow");
    assert!(declined.is_empty());
    let new =
        json!({"content": [{"type": "diff", "path": dir.join("src/new.rs"), "newText": "x"}]});
    assert_eq!(confined(new, "edit", &dir).0, "allow");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn agy_confined_edits_outside_protected_or_on_tests_are_declined_and_recorded() {
    let dir = confine_folder("outside");
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc", dir.join("etc-link")).unwrap();
    let mut cases = vec![
        "/etc/passwd".to_string(),
        dir.join("../escape.txt").to_string_lossy().into_owned(),
        dir.join(".git/config").to_string_lossy().into_owned(),
        dir.join(".github/workflows/ci.yml")
            .to_string_lossy()
            .into_owned(),
        dir.join(".claude/settings.json")
            .to_string_lossy()
            .into_owned(),
        dir.join(".mcp.json").to_string_lossy().into_owned(),
        dir.join("AGENTS.md").to_string_lossy().into_owned(),
        dir.join("tests/old.rs").to_string_lossy().into_owned(),
    ];
    #[cfg(unix)]
    cases.push(dir.join("etc-link/hosts").to_string_lossy().into_owned());
    for path in cases {
        let call = json!({"locations": [{"path": path}]});
        let (option, declined) = confined(call, "edit", &dir);
        assert_eq!(option, "deny", "{path}");
        assert_eq!(declined, ["edit request"], "{path}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn agy_confined_request_with_no_path_or_an_execute_is_refused() {
    let dir = confine_folder("nopath");
    assert_eq!(confined(json!({}), "edit", &dir).0, "deny");
    assert_eq!(confined(json!({}), "delete", &dir).0, "deny");
    let run = json!({"rawInput": {"CommandLine": "/fake/notchling ask --wait -- x"}});
    let (option, declined) = confined(run, "execute", &dir);
    assert_eq!(option, "deny");
    assert_eq!(declined, ["execute request"]);
    let shell = json!({"rawInput": {"CommandLine": "rm -rf ."}});
    assert_eq!(confined(shell, "execute", &dir).0, "deny");
    let _ = std::fs::remove_dir_all(dir);
}
