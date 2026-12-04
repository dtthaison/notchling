use super::*;
use crate::permission::{Permissions, Request, Verdict};
use crate::sandbox_permissions::Gate;
use crate::secrets::{MapEnv, Masker};
use crate::tools::{glob::Glob, grep::Grep, read::Read, Tool};
use serde_json::Value;

fn context(root: &Path, mode: Mode) -> ToolContext {
    let mut ctx = ToolContext::new(root.to_path_buf(), Arc::new(AtomicBool::new(false)));
    let home = ctx.cwd.join("home");
    let codex = ctx.cwd.join("codex");
    let env = MapEnv(
        [
            (
                if cfg!(windows) { "USERPROFILE" } else { "HOME" }.into(),
                home.display().to_string(),
            ),
            ("CODEX_HOME".into(), codex.display().to_string()),
        ]
        .into(),
    );
    ctx.mode = mode;
    ctx.file_policy = Arc::new(FilePolicy::new(
        &env,
        Some(&ctx.cwd.join("notchling")),
        vec![],
    ));
    ctx
}

#[test]
fn file_tools_deny_credential_and_data_paths_in_every_mode() {
    let dir = tempfile::tempdir().unwrap();
    for mode in [Mode::Plan, Mode::Ask, Mode::Edits, Mode::Full] {
        let mut ctx = context(dir.path(), mode);
        let mut permissions = Permissions::headless(mode);
        for (tool, class, key) in [
            ("Read", Class::Read, "file_path"),
            ("Glob", Class::Read, "path"),
            ("Grep", Class::Read, "path"),
            ("Write", Class::Edit, "file_path"),
            ("Edit", Class::Edit, "file_path"),
        ] {
            for path in [
                "home/.ssh/key",
                "home/.aws/config",
                "home/.gnupg/data",
                "home/Library/Keychains/login",
                "home/.codex/auth.json",
                "home/.claude/.credentials.json",
                "home/.gemini/oauth_creds.json",
                "home/.gemini/jetski-standalone-oauth-token",
                "codex/auth.json",
                "notchling/secret",
            ] {
                let access = ctx.prepare(class, tool, &json!({key: path})).unwrap();
                assert_eq!(access.gate(mode, class), Gate::DenyPath, "{tool}: {path}");
                let req = Request {
                    class,
                    tool,
                    detail: path,
                    grant: tool.into(),
                };
                let mut notes = Vec::new();
                assert_eq!(
                    permissions.decide_access(
                        &req,
                        &access,
                        &Value::Null,
                        &Masker::none(),
                        &mut |state: &str, by: &str, _: Option<&str>| {
                            notes.push((state.to_owned(), by.to_owned()));
                        }
                    ),
                    Verdict::Refused(DENIED_PATH.into())
                );
                assert_eq!(notes, [("deny".into(), "mode".into())]);
            }
        }
    }
}

fn read_access(ctx: &mut ToolContext, name: &str, path: &str) -> Gate {
    let class = Class::Read;
    let (key, _) = target(class, name).unwrap();
    ctx.prepare(class, name, &json!({key: path}))
        .unwrap()
        .gate(ctx.mode, class)
}

#[test]
fn sensitive_reads_and_outside_reads_require_approval() {
    let dir = tempfile::tempdir().unwrap();
    let mut ctx = context(dir.path(), Mode::Edits);
    for name in ["Read", "Glob", "Grep"] {
        for path in [".env.local", "certs/key.PEM", "p/id_rsa", "../other"] {
            assert_eq!(
                read_access(&mut ctx, name, path),
                Gate::AskOnce,
                "{name}: {path}"
            );
        }
        for path in [
            "src/lib.rs",
            "cert.pem.backup",
            "notchling-other/data",
            "home/.codex/settings.json",
        ] {
            assert_eq!(
                read_access(&mut ctx, name, path),
                Gate::Allow,
                "{name}: {path}"
            );
        }
    }
}

#[test]
fn searches_and_listings_hide_disallowed_descendants() {
    let dir = tempfile::tempdir().unwrap();
    let mut ctx = context(dir.path(), Mode::Ask);
    for path in [
        "notchling/secret.txt",
        "home/.ssh/key.txt",
        ".env.local",
        "sentinel.txt",
    ] {
        let path = ctx.cwd.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "fixture").unwrap();
    }

    for mode in [Mode::Ask, Mode::Full] {
        ctx.mode = mode;
        let tools: [(Box<dyn Tool>, Value); 3] = [
            (Box::new(Read), json!({"file_path": "."})),
            (Box::new(Glob), json!({"pattern": "*"})),
            (Box::new(Grep), json!({"pattern": "fixture"})),
        ];
        for (tool, args) in tools {
            let name = tool.spec().name;
            assert_eq!(read_access(&mut ctx, &name, "."), Gate::Allow);
            let result = tool.run(&args, &ctx);
            assert!(!result.is_error, "{}: {}", name, result.content);
            assert!(result.content.contains("sentinel.txt"));
            assert!(!result.content.contains("notchling"));
            assert!(!result.content.contains("key.txt"));
            assert_eq!(result.content.contains(".env.local"), mode == Mode::Full);
        }
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_cannot_hide_a_denied_or_sensitive_target() {
    let dir = tempfile::tempdir().unwrap();
    let mut ctx = context(dir.path(), Mode::Ask);
    let denied = ctx.cwd.join("notchling");
    std::fs::create_dir(&denied).unwrap();
    std::fs::write(denied.join("data"), "fixture").unwrap();
    std::fs::write(ctx.cwd.join(".env"), "fixture").unwrap();
    std::os::unix::fs::symlink(denied, ctx.cwd.join("alias")).unwrap();
    std::os::unix::fs::symlink(".env", ctx.cwd.join("env-alias")).unwrap();
    assert_eq!(read_access(&mut ctx, "Read", "alias/data"), Gate::DenyPath);
    assert_eq!(read_access(&mut ctx, "Read", "env-alias"), Gate::AskOnce);
    assert_eq!(read_access(&mut ctx, "Read", "."), Gate::Allow);
    let result = Read.run(&json!({"file_path": "."}), &ctx);
    assert!(!result.content.contains("alias"), "{}", result.content);
}

#[test]
fn writable_project_protection_follows_worktree_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let repo = cwd.join("repo");
    let common = cwd.join("main/.git");
    let worktree = common.join("worktrees/peer");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir_all(&worktree).unwrap();
    std::fs::write(repo.join(".git"), "gitdir: ../main/.git/worktrees/peer\n").unwrap();
    std::fs::write(worktree.join("commondir"), "../..\n").unwrap();
    let mut protected = Vec::new();
    protect_project(&mut protected, &repo);
    for path in [
        repo.join(".git"),
        common.join("hooks"),
        common.join("config"),
        worktree.join("config.worktree"),
        repo.join(".notchling"),
        repo.join(".zshrc"),
    ] {
        assert!(protected.contains(&path), "{path:?}");
    }
}

#[cfg(unix)]
#[test]
fn session_edit_approval_is_bound_to_the_resolved_folder() {
    use crate::tools::write::Write;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("project");
    let other = dir.path().join("other");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::create_dir(&other).unwrap();
    let mut ctx = context(&repo, Mode::Ask);
    let link = repo.join("linked");
    std::os::unix::fs::symlink("src", &link).unwrap();
    let args = json!({"file_path": "linked/file.txt", "content": "example"});
    assert_eq!(
        ctx.prepare(Class::Edit, "Write", &args)
            .unwrap()
            .gate(Mode::Ask, Class::Edit),
        Gate::Ask
    );
    let inside = ctx.grant(&Write, "Write", &args);
    assert_eq!(inside, "Write:src");
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&other, &link).unwrap();
    assert!(ctx
        .resolve("linked/file.txt")
        .unwrap_err()
        .contains("changed"));
    let access = ctx.prepare(Class::Edit, "Write", &args).unwrap();
    assert_eq!(access.gate(Mode::Edits, Class::Edit), Gate::Ask);
    assert_ne!(ctx.grant(&Write, "Write", &args), inside);
    assert!(ctx
        .detail(&access, &Write, "Write", &args)
        .contains("outside the session folder"));
}
