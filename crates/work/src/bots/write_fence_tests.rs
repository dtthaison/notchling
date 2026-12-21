use super::{check, Refusal};
use std::path::{Path, PathBuf};

struct Tree {
    base: PathBuf,
    root: PathBuf,
}

impl Tree {
    fn new(name: &str) -> Tree {
        let base = std::env::temp_dir().join(format!("nl-wf-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("root");
        for dir in ["src", "tests", ".git", ".github/workflows"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::create_dir_all(base.join("outside")).unwrap();
        for file in [
            "src/a.rs",
            "src/a_tests.rs",
            "tests/old.rs",
            "AGENTS.md",
            "notes.txt",
        ] {
            std::fs::write(root.join(file), "x").unwrap();
        }
        std::fs::write(base.join("outside/secret"), "s").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("outside"), root.join("out")).unwrap();
            std::os::unix::fs::symlink(root.join(".github"), root.join("gh")).unwrap();
            std::os::unix::fs::symlink(base.join("outside/missing"), root.join("dangling"))
                .unwrap();
            std::os::unix::fs::symlink(root.join("src/a.rs"), root.join("inner")).unwrap();
            std::fs::hard_link(root.join("notes.txt"), root.join("twin.txt")).unwrap();
        }
        let root = std::fs::canonicalize(&root).unwrap();
        Tree { base, root }
    }

    fn check(&self, raw: &str) -> Result<PathBuf, Refusal> {
        check(&self.root, raw)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn write_fence_allows_files_inside_and_new_ones() {
    let t = Tree::new("inside");
    assert_eq!(t.check("src/a.rs").unwrap(), t.root.join("src/a.rs"));
    assert_eq!(
        t.check("src/new/deep.rs").unwrap(),
        t.root.join("src/new/deep.rs")
    );
    let absolute = t.root.join("src/b.rs");
    assert_eq!(t.check(absolute.to_str().unwrap()).unwrap(), absolute);
    assert_eq!(t.check("./src/c.rs").unwrap(), t.root.join("src/c.rs"));
    assert!(t.check("tests/new_one.rs").is_ok());
    assert!(t.check("src/new_tests.rs").is_ok());
}

#[test]
fn write_fence_refuses_outside_paths() {
    let t = Tree::new("outside");
    let outside = t.base.join("outside/secret");
    for raw in [
        "../outside/secret",
        "src/../../outside/secret",
        "/etc/passwd",
        "C:/x",
        "\\x",
        outside.to_str().unwrap(),
    ] {
        assert_eq!(t.check(raw), Err(Refusal::Outside), "{raw}");
    }
    assert_eq!(t.check(""), Err(Refusal::NoPath));
    assert_eq!(t.check("a\0b"), Err(Refusal::NoPath));
    assert_eq!(t.check("."), Err(Refusal::Directory));
}

#[cfg(unix)]
#[test]
fn write_fence_refuses_links_of_every_kind() {
    let t = Tree::new("links");
    for raw in [
        "out/secret",
        "out/new.txt",
        "gh/workflows/x.yml",
        "dangling",
        "inner",
        "twin.txt",
        "notes.txt",
    ] {
        assert_eq!(t.check(raw), Err(Refusal::Link), "{raw}");
    }
}

#[test]
fn write_fence_refuses_git_and_tool_config() {
    let t = Tree::new("protected");
    for raw in [
        ".git/config",
        ".GIT/config",
        ".git/hooks/pre-commit",
        ".github/workflows/ci.yml",
        ".github/new.yml",
        ".claude/settings.json",
        ".mcp.json",
        ".gemini/settings.json",
        ".codex/config.toml",
        ".agents/x.md",
        ".notchling/x",
        ".vscode/tasks.json",
        "AGENTS.md",
        "agents.md",
        "docs/CLAUDE.md",
        "sub/GEMINI.md",
        "src/.git/x",
        ".git./config",
    ] {
        assert_eq!(t.check(raw), Err(Refusal::Protected), "{raw}");
    }
}

#[test]
fn write_fence_refuses_existing_test_files_and_folders() {
    let t = Tree::new("tests");
    assert_eq!(t.check("src/a_tests.rs"), Err(Refusal::ExistingTest));
    assert_eq!(t.check("tests/old.rs"), Err(Refusal::ExistingTest));
    assert_eq!(t.check("src"), Err(Refusal::Directory));
    assert_eq!(t.check("tests"), Err(Refusal::Directory));
}

#[cfg(unix)]
#[test]
fn write_fence_refuses_a_root_that_is_not_canonical() {
    let t = Tree::new("root");
    assert_eq!(check(Path::new("relative"), "a.rs"), Err(Refusal::Outside));
    assert_eq!(
        check(&t.root.join("src/../src"), "a.rs"),
        Err(Refusal::Outside)
    );
}

fn writer_fence(root: &Path) -> super::super::plan_fence::BotFence {
    super::super::plan_fence::BotFence {
        session: "s-1".into(),
        run: "run-1".into(),
        root: root.to_string_lossy().into_owned(),
        tools: [
            "Read",
            "Grep",
            "Glob",
            "Edit",
            "Write",
            "MultiEdit",
            "NotebookEdit",
            "Bash",
        ]
        .map(String::from)
        .to_vec(),
        commands: [
            "notchling work task",
            "notchling work note",
            "notchling work report",
        ]
        .map(String::from)
        .to_vec(),
        expires: 10_000,
        write: true,
    }
}

fn hook(
    t: &Tree,
    fence: &super::super::plan_fence::BotFence,
    tool: &str,
    input: serde_json::Value,
) -> super::super::plan_fence::Verdict {
    let event = serde_json::json!({"session_id": "s-1", "hook_event_name": "PreToolUse",
        "tool_name": tool, "tool_input": input});
    let _ = t;
    super::super::plan_fence::decide(fence, &event, 1, &|p: &Path| std::fs::canonicalize(p).ok())
}

#[test]
fn fence_hook_applies_the_write_rules_to_edit_and_write() {
    use super::super::plan_fence::Verdict;
    let t = Tree::new("hook");
    let fence = writer_fence(&t.root);
    let ok =
        |tool: &str, path: &str| hook(&t, &fence, tool, serde_json::json!({"file_path": path}));
    assert_eq!(ok("Edit", "src/a.rs"), Verdict::Allow);
    assert_eq!(ok("Write", "src/new.rs"), Verdict::Allow);
    assert_eq!(ok("MultiEdit", "src/a.rs"), Verdict::Allow);
    assert_eq!(
        hook(
            &t,
            &fence,
            "NotebookEdit",
            serde_json::json!({"notebook_path": "a.ipynb"})
        ),
        Verdict::Deny(super::super::plan_fence::NOT_LISTED.into())
    );
    for (tool, path, why) in [
        ("Write", "../outside/secret", Refusal::Outside),
        ("Edit", ".git/config", Refusal::Protected),
        ("Write", ".github/workflows/ci.yml", Refusal::Protected),
        ("Write", "AGENTS.md", Refusal::Protected),
        ("Edit", "tests/old.rs", Refusal::ExistingTest),
    ] {
        assert_eq!(
            ok(tool, path),
            Verdict::Deny(super::explain(why).into()),
            "{path}"
        );
    }
    #[cfg(unix)]
    assert_eq!(
        ok("Write", "out/new.txt"),
        Verdict::Deny(super::explain(Refusal::Link).into())
    );
    assert!(matches!(
        hook(&t, &fence, "Write", serde_json::json!({})),
        Verdict::Deny(_)
    ));
}

#[test]
fn fence_hook_refuses_bash_except_the_work_commands() {
    use super::super::plan_fence::Verdict;
    let t = Tree::new("hook-bash");
    let fence = writer_fence(&t.root);
    let bash = |c: &str| hook(&t, &fence, "Bash", serde_json::json!({"command": c}));
    assert_eq!(bash("notchling work note 'tried it'"), Verdict::Allow);
    assert_eq!(bash("notchling work task done"), Verdict::Allow);
    for c in [
        "git status",
        "rm -rf src",
        "cargo test",
        "notchling work propose x",
        "notchling work note x; rm a",
        "echo hi > src/a.rs",
    ] {
        assert!(matches!(bash(c), Verdict::Deny(_)), "{c}");
    }
}

#[test]
fn fence_hook_without_the_write_flag_refuses_edit_even_when_listed() {
    use super::super::plan_fence::{Verdict, NOT_LISTED};
    let t = Tree::new("hook-plan");
    let mut fence = writer_fence(&t.root);
    fence.write = false;
    assert_eq!(
        hook(
            &t,
            &fence,
            "Edit",
            serde_json::json!({"file_path": "src/a.rs"})
        ),
        Verdict::Deny(NOT_LISTED.into())
    );
}
