use super::{allows, minimal_gitconfig, real_home_env, request_paths, root_of};
use serde_json::json;
use std::path::{Path, PathBuf};

#[test]
fn a_private_home_keeps_cargo_on_the_real_home_but_never_its_git_or_gh_credentials() {
    let env = real_home_env(Some(Path::new("/Users/me")), Path::new("/d/home"), &|key| {
        key == "RUSTUP_HOME"
    });
    let pairs: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    assert_eq!(
        pairs,
        vec![
            ("CARGO_HOME", "/Users/me/.cargo"),
            ("GIT_CONFIG_GLOBAL", "/d/home/.gitconfig"),
            ("GH_CONFIG_DIR", "/d/home/.config/gh"),
        ]
    );
    let none = real_home_env(None, Path::new("/d/home"), &|_| true);
    assert_eq!(none.len(), 2);
    assert!(none.iter().all(|(_, v)| v.starts_with("/d/home")));
}

#[test]
fn the_private_gitconfig_holds_only_the_users_name_and_email() {
    let real = "[user]\n\tname = Ann Lee\n\temail = \"ann@example.com\"\n\tsigningkey = K\n\
[credential]\n\thelper = osxkeychain\n[credential \"https://github.com\"]\n\thelper = !gh auth git-credential\n\
[include]\n\tpath = ~/.secret\n[url \"x\"]\n\tname = not-me\n";
    let out = minimal_gitconfig(&[real.to_string()]);
    assert_eq!(
        out,
        "[user]\n\tname = \"Ann Lee\"\n\temail = \"ann@example.com\"\n"
    );
    assert!(!out.contains("helper"));
    assert_eq!(minimal_gitconfig(&[]), "[user]\n");
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-agyc-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "x").unwrap();
    std::fs::canonicalize(dir).unwrap()
}

#[test]
fn agy_confine_reads_paths_from_locations_diffs_and_raw_input() {
    let call = json!({
        "kind": "edit",
        "locations": [{"path": "/w/a.rs"}],
        "content": [{"type": "diff", "path": "/w/b.rs", "newText": "x"}, {"type": "text", "path": "/w/c.rs"}],
        "rawInput": {"TargetFile": "/w/d.rs", "CodeContent": "fn main() {}", "path": "/w/a.rs"},
    });
    assert_eq!(request_paths(&call), ["/w/a.rs", "/w/b.rs", "/w/d.rs"]);
    assert!(request_paths(&json!({"kind": "edit", "title": "File a"})).is_empty());
}

#[test]
fn agy_confine_uses_the_recorded_edit_path_and_ignores_target_code() {
    let root = temp("recorded-edit");
    let recording = include_str!("../../tests/fixtures/notchling/acp-agy.jsonl");
    let request = recording
        .lines()
        .filter_map(|line| line.strip_prefix("< "))
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|message| message["method"] == "session/request_permission")
        .unwrap();
    let mut call = request["params"]["toolCall"].clone();
    let path = root.join("src/a.rs");
    for input in ["rawInput", "args"] {
        call[input]["Path"] = json!(path);
        call[input]["Target"] = json!("first line\nsecond line");
    }
    call["locations"][0]["path"] = json!(path);
    for item in call["content"].as_array_mut().unwrap() {
        if item["type"] == "diff" {
            item["path"] = json!(path);
        }
    }
    assert_eq!(request_paths(&call), [path.to_str().unwrap()]);
    assert!(allows(&root, "edit", &call));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn agy_confine_checks_nested_paths_in_both_inputs_and_requires_a_path() {
    let root = temp("nested");
    let source = root.join("src/a.rs");
    let destination = root.join("src/b.rs");
    let mut call = json!({
        "rawInput": {"entries": [{"source": source}]},
        "args": [{"changes": {"AbsolutePath": [destination]}}],
    });
    assert_eq!(
        request_paths(&call),
        [source.to_str().unwrap(), destination.to_str().unwrap()]
    );
    assert!(allows(&root, "move", &call));
    call["args"][0]["changes"]["filePath"] = json!(root.join("AGENTS.md"));
    assert!(!allows(&root, "move", &call));
    let no_path = json!({"rawInput": {"Target": "src/a.rs", "fileContent": "src/a.rs"}});
    assert!(!allows(&root, "edit", &no_path));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn agy_confine_allows_only_paths_the_write_rules_allow() {
    let root = temp("allows");
    let at = |rel: &str| root.join(rel).to_string_lossy().into_owned();
    let edit = |path: String| json!({"kind": "edit", "locations": [{"path": path}]});
    assert!(allows(&root, "edit", &edit(at("src/a.rs"))));
    assert!(allows(&root, "edit", &edit(at("src/new.rs"))));
    assert!(!allows(&root, "edit", &edit("/etc/passwd".into())));
    assert!(!allows(&root, "edit", &edit(at(".git/config"))));
    assert!(!allows(&root, "edit", &edit(at(".github/workflows/x.yml"))));
    assert!(!allows(&root, "edit", &edit(at("AGENTS.md"))));
    assert!(!allows(
        &root,
        "edit",
        &json!({"kind": "edit", "title": "x"})
    ));
    let both =
        json!({"kind": "edit", "locations": [{"path": at("src/a.rs")}, {"path": "/etc/passwd"}]});
    assert!(!allows(&root, "edit", &both));
    let one = json!({"kind": "move", "locations": [{"path": at("src/a.rs")}]});
    assert!(!allows(&root, "move", &one));
    let two =
        json!({"kind": "move", "locations": [{"path": at("src/a.rs")}, {"path": at("src/b.rs")}]});
    assert!(allows(&root, "move", &two));
    assert!(!allows(&PathBuf::new(), "edit", &edit(at("src/a.rs"))));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn agy_confine_root_of_a_missing_folder_is_empty() {
    assert!(root_of("/definitely/not/here/nl").as_os_str().is_empty());
}
