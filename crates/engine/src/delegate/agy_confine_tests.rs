use super::{allows, request_paths, root_of};
use serde_json::json;
use std::path::PathBuf;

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
