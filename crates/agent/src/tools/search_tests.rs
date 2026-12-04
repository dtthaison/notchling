#![cfg(unix)]
use super::glob::Glob;
use super::grep::Grep;
use super::{Tool, ToolContext};
use serde_json::json;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn tree() -> (tempfile::TempDir, ToolContext) {
    let dir = tempfile::tempdir().unwrap();
    let c = ToolContext::new(
        dir.path().canonicalize().unwrap(),
        Arc::new(AtomicBool::new(false)),
    );
    let w = |p: &str, t: &str| {
        let f = c.cwd.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    };
    w(".gitignore", "target/\n*.log\n");
    w("src/main.rs", "fn main() {\n    println!(\"Hello\");\n}\n");
    w("src/lib.rs", "pub fn hello() {}\n");
    w("docs/a.md", "# Title\nhello docs\n");
    w("target/out.rs", "fn hello() {}\n");
    w("run.log", "hello\n");
    w(".git/config", "hello\n");
    w("bin.dat", "hello\0\0");
    (dir, c)
}

#[test]
fn glob_matches_by_name_and_respects_gitignore() {
    let (_d, c) = tree();
    let rs = Glob.run(&json!({"pattern": "**/*.rs", "path": null}), &c);
    assert_eq!(rs.content, "src/lib.rs\nsrc/main.rs");
    let bare = Glob.run(&json!({"pattern": "*.rs", "path": "src"}), &c);
    assert_eq!(bare.content, "lib.rs\nmain.rs");
    let dir = Glob.run(&json!({"pattern": "docs/*.md", "path": null}), &c);
    assert_eq!(dir.content, "docs/a.md");
    let none = Glob.run(&json!({"pattern": "*.zzz", "path": null}), &c);
    assert_eq!(none.content, "[no files match]");
    assert!(
        Glob.run(&json!({"pattern": "[", "path": null}), &c)
            .is_error
    );
}

#[test]
fn glob_stops_at_one_hundred() {
    let (_d, c) = tree();
    for i in 0..130 {
        std::fs::write(c.cwd.join(format!("n{i:03}.txt")), "x").unwrap();
    }
    let out = Glob.run(&json!({"pattern": "n*.txt", "path": null}), &c);
    assert_eq!(out.content.lines().count(), 101);
    assert!(out
        .content
        .ends_with("[30 more not shown: narrow the pattern]"));
}

#[test]
fn grep_modes_filters_and_ignores() {
    let (_d, c) = tree();
    let files = Grep.run(
        &json!({"pattern": "hello", "path": null, "glob": null, "output_mode": null, "case_insensitive": true}),
        &c,
    );
    assert_eq!(files.content, "docs/a.md\nsrc/lib.rs\nsrc/main.rs");
    let sensitive = Grep.run(
        &json!({"pattern": "hello", "path": null, "glob": null, "output_mode": "files_with_matches", "case_insensitive": false}),
        &c,
    );
    assert_eq!(sensitive.content, "docs/a.md\nsrc/lib.rs");
    let content = Grep.run(
        &json!({"pattern": "Hello", "path": "src", "glob": "*.rs", "output_mode": "content", "case_insensitive": null}),
        &c,
    );
    assert_eq!(content.content, "main.rs:2:    println!(\"Hello\");");
    let count = Grep.run(
        &json!({"pattern": "fn", "path": null, "glob": "*.rs", "output_mode": "count", "case_insensitive": null}),
        &c,
    );
    assert_eq!(count.content, "src/lib.rs:1\nsrc/main.rs:1");
    let single = Grep.run(
        &json!({"pattern": "title", "path": "docs/a.md", "glob": null, "output_mode": "content", "case_insensitive": true}),
        &c,
    );
    assert_eq!(single.content, "a.md:1:# Title");
    let none = Grep.run(
        &json!({"pattern": "zzz", "path": null, "glob": null, "output_mode": null, "case_insensitive": null}),
        &c,
    );
    assert_eq!(none.content, "[no matches]");
}

#[test]
fn grep_caps_results_and_rejects_bad_input() {
    let (_d, c) = tree();
    let many: String = (0..150).map(|i| format!("hit {i}\n")).collect();
    std::fs::write(c.cwd.join("many.txt"), many).unwrap();
    let out = Grep.run(
        &json!({"pattern": "hit", "path": null, "glob": "many.txt", "output_mode": "content", "case_insensitive": null}),
        &c,
    );
    assert_eq!(out.content.lines().count(), 101);
    assert!(out.content.contains("[50 more not shown"));
    let bad = Grep.run(
        &json!({"pattern": "(", "path": null, "glob": null, "output_mode": null, "case_insensitive": null}),
        &c,
    );
    assert!(bad.is_error);
    let mode = Grep.run(
        &json!({"pattern": "a", "path": null, "glob": null, "output_mode": "lines", "case_insensitive": null}),
        &c,
    );
    assert!(mode.is_error);
}

#[test]
fn search_stays_inside_the_folder() {
    let (_d, c) = tree();
    let narrow = ToolContext {
        roots: vec![c.cwd.clone()],
        ..ToolContext::new(c.cwd.clone(), c.cancel.clone())
    };
    assert!(
        Glob.run(&json!({"pattern": "*", "path": "/etc"}), &narrow)
            .is_error
    );
    assert!(Grep
        .run(
            &json!({"pattern": "a", "path": "../", "glob": null, "output_mode": null, "case_insensitive": null}),
            &narrow
        )
        .is_error);
}
