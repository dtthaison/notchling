#![cfg(unix)]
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
        &ctx.cwd.join(".agent"),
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
                "home/.netrc",
                "home/.npmrc",
                "home/.pypirc",
                "home/.git-credentials",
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

#[test]
fn file_tools_deny_the_resolved_custom_agent_home_with_bash_sandbox_disabled() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap();
    std::fs::create_dir(repo.join(".agent")).unwrap();
    let settings = repo.join(".agent/settings.json");
    for mode in [Mode::Edits, Mode::Full] {
        let sandbox = Sandbox::new(
            &repo,
            &repo.join(".agent/../.agent"),
            &MapEnv::default(),
            None,
            Settings {
                added: &[],
                mode,
                network: false,
                disabled: true,
                probe: true,
            },
        )
        .unwrap();
        let mut ctx = ToolContext::new(repo.clone(), Arc::new(AtomicBool::new(false)));
        ctx.set_sandbox(&sandbox, mode, repo.join(".agent/session/spill"));
        for (tool, class) in [("Write", Class::Edit), ("Read", Class::Read)] {
            let access = ctx
                .prepare(class, tool, &json!({"file_path": settings}))
                .unwrap();
            assert_eq!(access.gate(mode, class), Gate::DenyPath, "{mode:?}: {tool}");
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
        worktree.join("commondir"),
        repo.join(".notchling"),
        repo.join(".zshrc"),
    ] {
        assert!(protected.contains(&path), "{path:?}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_sandboxed_command_cannot_give_the_project_other_git_settings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (repo, plain) = (root.join("repo"), root.join("plain"));
    std::fs::create_dir(&plain).unwrap();
    let mut init = std::process::Command::new("git");
    init.args(["init", "-q"])
        .arg(&repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    assert!(init.status().unwrap().success());
    let found = std::process::Command::new("git")
        .arg("--exec-path")
        .output()
        .unwrap();
    let programs = Path::new(String::from_utf8(found.stdout).unwrap().trim()).join("../../bin");
    let path = std::env::var("PATH").unwrap();
    let env = [
        ("PATH", format!("{}:{path}", programs.display())),
        ("GIT_CONFIG_GLOBAL", "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
    ];
    let bash = Bash::with_env(env.map(|(name, value)| (name.to_string(), value)).to_vec());
    let run = |at: &Path, command: &str| {
        let mut protected = Vec::new();
        protect_project(&mut protected, at);
        let policy = Policy {
            cwd: at.to_path_buf(),
            writable: Vec::new(),
            protected,
            denied: Vec::new(),
            socket: None,
            network: false,
            read_only: false,
        };
        let mut ctx = ToolContext::new(at.to_path_buf(), Arc::new(AtomicBool::new(false)));
        ctx.shell_profile = Some(Arc::from(sandbox::profile(&policy).unwrap()));
        bash.run(&json!({"command": command, "timeout": 20000}), &ctx)
    };
    let probe = run(&repo, "exit 0");
    if probe.is_error {
        assert!(std::env::var_os("CI").is_none(), "{}", probe.content);
        return;
    }
    let who = "-c user.name=x -c user.email=x@example.com -c commit.gpgsign=false";
    let work = format!("printf x > a && git add a && git {who} commit -q -m x && git status");
    let done = run(&repo, &work);
    assert!(!done.is_error, "{}", done.content);
    for command in [
        "printf ../../other > .git/commondir",
        "printf x >> .git/config",
        "mkdir -p .git/hooks && printf x > .git/hooks/post-index-change",
        "mv .git was",
        "ln -s ../other .git/commondir",
    ] {
        let refused = run(&repo, command);
        assert!(refused.is_error, "{command}: {}", refused.content);
    }
    assert!(repo.join(".git/index").exists());
    assert!(repo.join(".git/commondir").symlink_metadata().is_err());
    for command in [
        "printf 'gitdir: other' > .git",
        "mkdir .git",
        "ln -s other .git",
    ] {
        let refused = run(&plain, command);
        assert!(refused.is_error, "{command}: {}", refused.content);
    }
    assert!(plain.join(".git").symlink_metadata().is_err());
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
    assert_eq!(access.gate(Mode::Edits, Class::Edit), Gate::AskOnce);
    assert_ne!(ctx.grant(&Write, "Write", &args), inside);
    assert!(ctx
        .detail(&access, &Write, "Write", &args)
        .contains("outside the session folder"));
}

#[test]
fn read_opens_the_session_spill_under_a_denied_agent_home_but_nothing_else_there() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap();
    let spill = repo.join(".agent/session/spill");
    std::fs::create_dir_all(&spill).unwrap();
    std::fs::write(spill.join("1-call.txt"), "full output").unwrap();
    std::fs::write(repo.join(".agent/settings.json"), "{}").unwrap();
    std::os::unix::fs::symlink(repo.join(".agent/settings.json"), spill.join("link.txt")).unwrap();
    let sandbox = Sandbox::new(
        &repo,
        &repo.join(".agent"),
        &MapEnv::default(),
        None,
        Settings {
            added: &[],
            mode: Mode::Ask,
            network: false,
            disabled: true,
            probe: true,
        },
    )
    .unwrap();
    let mut ctx = ToolContext::new(repo.clone(), Arc::new(AtomicBool::new(false)));
    ctx.set_sandbox(&sandbox, Mode::Ask, spill.clone());
    let gate = |ctx: &mut ToolContext, class: Class, tool: &str, path: &Path| {
        ctx.prepare(class, tool, &json!({"file_path": path}))
            .unwrap()
            .gate(Mode::Ask, class)
    };
    assert_eq!(
        gate(&mut ctx, Class::Read, "Read", &spill.join("1-call.txt")),
        Gate::Allow
    );
    for (class, tool, path) in [
        (Class::Edit, "Write", spill.join("1-call.txt")),
        (Class::Read, "Read", repo.join(".agent/settings.json")),
        (Class::Read, "Read", spill.join("link.txt")),
    ] {
        assert_eq!(
            gate(&mut ctx, class, tool, &path),
            Gate::DenyPath,
            "{tool} {}",
            path.display()
        );
    }
}

#[test]
fn a_search_in_the_session_spill_finds_its_text_and_says_when_it_cannot_look() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap();
    let mut ctx = context(&repo, Mode::Ask);
    let spill = repo.join(".agent/session/spill");
    std::fs::create_dir_all(&spill).unwrap();
    std::fs::write(spill.join("1-call.txt"), "DH-1;done\nDH-2;cancelled\n").unwrap();
    std::fs::write(spill.join("2-call.txt"), "done\n".repeat(900_000)).unwrap();
    std::fs::write(spill.join("3-call.txt"), b"done\0done").unwrap();
    let huge = std::fs::File::create(spill.join("4-call.txt")).unwrap();
    huge.set_len(65 * 1024 * 1024).unwrap();
    ctx.spill_root = Some(spill.clone());
    let mut search = |file: &str, mode: &str| {
        let args = json!({"pattern": "cancelled|done$", "path": spill.join(file),
            "glob": null, "output_mode": mode, "case_insensitive": null});
        ctx.prepare(Class::Read, "Grep", &args).unwrap();
        Grep.run(&args, &ctx)
    };
    assert_eq!(
        search("1-call.txt", "content").content,
        "1-call.txt:1:DH-1;done\n1-call.txt:2:DH-2;cancelled"
    );
    assert_eq!(search("1-call.txt", "count").content, "1-call.txt:2");
    assert_eq!(search("2-call.txt", "count").content, "2-call.txt:900000");
    for (file, why) in [
        ("3-call.txt", "isn't text"),
        ("4-call.txt", "larger than 64 MB"),
    ] {
        let found = search(file, "content");
        assert!(
            found.is_error && found.content.contains(why),
            "{file}: {}",
            found.content
        );
    }
}

#[test]
fn plan_gets_the_read_only_shell_profile_and_other_modes_the_open_one() {
    let sandbox = Sandbox {
        profile: Some(Arc::from("open")),
        read_only_profile: Some(Arc::from("read-only")),
        ..Sandbox::default()
    };
    for (mode, expected) in [
        (Mode::Plan, "read-only"),
        (Mode::Ask, "open"),
        (Mode::Edits, "open"),
        (Mode::Full, "open"),
    ] {
        let mut ctx = ToolContext::new(PathBuf::from("/x"), Arc::new(AtomicBool::new(false)));
        ctx.set_sandbox(&sandbox, mode, PathBuf::from("/x/spill"));
        assert_eq!(ctx.shell_profile.as_deref(), Some(expected), "{mode:?}");
    }
}

#[test]
fn a_run_that_asks_for_no_probe_gets_no_shell_profile() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().canonicalize().unwrap();
    let make = |probe: bool| {
        Sandbox::new(
            &repo,
            &repo.join(".agent"),
            &MapEnv::default(),
            None,
            Settings {
                added: &[],
                mode: Mode::Plan,
                network: false,
                disabled: false,
                probe,
            },
        )
        .unwrap()
    };
    let quiet = make(false);
    assert!(quiet.profile.is_none() && quiet.read_only_profile.is_none());
    if crate::sandbox::available() {
        assert!(make(true).profile.is_some());
    }
}
