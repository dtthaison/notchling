#![cfg(unix)]
use super::*;

#[test]
fn profile_matches_golden() {
    let policy = Policy {
        cwd: "/work/repo".into(),
        writable: ["/work/extra", "/private/tmp", "/private/var/folders/temp"]
            .map(PathBuf::from)
            .to_vec(),
        protected: [
            "/work/repo/.git/config",
            "/work/repo/.git/hooks",
            "/work/repo/.notchling",
            "/work/repo/agent-home",
            "/work/repo/.zshrc",
        ]
        .map(PathBuf::from)
        .to_vec(),
        denied: [
            "/home/me/.ssh",
            "/home/me/Library/Application Support/Notchling",
        ]
        .map(PathBuf::from)
        .to_vec(),
        socket: Some("/home/me/Library/Application Support/Notchling/notchlingd.sock".into()),
        network: false,
        read_only: false,
    };
    assert_eq!(
        profile(&policy).unwrap(),
        include_str!("../tests/fixtures/seatbelt.sbpl")
    );
    let plan = Policy {
        read_only: true,
        network: true,
        ..policy
    };
    let text = profile(&plan).unwrap();
    assert!(!text.contains("(allow file-write*"));
    assert!(text.contains(r#"(allow network-outbound (remote ip "*:*"))"#));
}

#[test]
fn profile_escapes_path_literals_and_refuses_control_characters() {
    assert_eq!(
        quoted(Path::new(r#"/root/a"b\c"#)).unwrap(),
        r#""/root/a\"b\\c""#
    );
    assert!(quoted(Path::new("/root/a\nb")).is_err());
}

#[test]
fn full_requires_seatbelt_or_an_explicit_terminal_override() {
    for working in [false, true] {
        for disabled in [false, true] {
            for terminal in [false, true] {
                for mode in [Mode::Plan, Mode::Ask, Mode::Edits, Mode::Full] {
                    let permitted =
                        mode != Mode::Full || (disabled && terminal) || (!disabled && working);
                    assert_eq!(full_allowed(mode, working, disabled, terminal), permitted);
                }
            }
        }
    }
}

#[test]
fn sandbox_denials_use_stderr_markers() {
    for text in [
        "Operation not permitted",
        "Sandbox: sh deny(1) file-write-data",
    ] {
        assert!(denial(text));
    }
    for text in ["command not found", "denying the request"] {
        assert!(!denial(text));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_bash_enforces_seatbelt() {
    use crate::tools::{bash::Bash, Tool, ToolContext};
    use serde_json::json;
    use std::sync::{atomic::AtomicBool, Arc};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = root.join("repo");
    let hooks = repo.join(".git/hooks");
    let denied = repo.join("private");
    for path in [&hooks, &denied, &root.join("added"), &root.join("temp")] {
        std::fs::create_dir_all(path).unwrap();
    }
    std::fs::write(denied.join("data"), "fixture").unwrap();
    let socket = denied.join("local.sock");
    let socket_listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    socket_listener.set_nonblocking(true).unwrap();
    let mut policy = Policy {
        cwd: repo.clone(),
        writable: vec![root.join("temp"), root.join("added")],
        protected: vec![hooks.clone()],
        denied: vec![denied],
        socket: Some(socket.clone()),
        network: false,
        read_only: false,
    };
    let mut ctx = ToolContext::new(repo.clone(), Arc::new(AtomicBool::new(false)));
    ctx.shell_profile = Some(Arc::from(profile(&policy).unwrap()));
    let bash = Bash::with_env(vec![
        ("HOME".into(), root.to_str().unwrap().into()),
        ("TEST_SOCKET".into(), socket.to_str().unwrap().into()),
    ]);
    let run =
        |cmd: &str, ctx: &ToolContext| bash.run(&json!({"command": cmd, "timeout": 2000}), ctx);
    let inside = run(
        "printf yes > inside && printf extra > ../added/ok && printf tmp > ../temp/ok",
        &ctx,
    );
    if inside
        .content
        .contains("sandbox_apply: Operation not permitted")
    {
        assert!(std::env::var_os("CI").is_none(), "{}", inside.content);
        return;
    }
    assert!(!inside.is_error, "{}", inside.content);
    assert_eq!(std::fs::read_to_string(repo.join("inside")).unwrap(), "yes");
    for command in [
        "printf no > ../outside",
        "printf no > .git/hooks/test",
        "/bin/cat private/data",
    ] {
        let blocked = run(command, &ctx);
        assert!(
            blocked.is_error && blocked.content.contains("unsandboxed: true"),
            "{command}: {}",
            blocked.content
        );
    }
    assert!(!root.join("outside").exists());
    assert!(!hooks.join("test").exists());

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let socket_result = run(r#"/usr/bin/nc -U -w 1 "$TEST_SOCKET""#, &ctx);
    assert!(!socket_result.is_error, "{}", socket_result.content);
    assert!(socket_listener.accept().is_ok());
    let tcp_command = format!("/usr/bin/nc -z -w 1 127.0.0.1 {port}");
    let blocked = run(&tcp_command, &ctx);
    assert!(blocked.is_error, "{}", blocked.content);

    policy.read_only = true;
    policy.network = true;
    ctx.mode = Mode::Plan;
    ctx.shell_profile = Some(Arc::from(profile(&policy).unwrap()));
    let connected = run(&tcp_command, &ctx);
    assert!(!connected.is_error, "{}", connected.content);
    let blocked = run("printf no > inside", &ctx);
    assert!(blocked.is_error, "{}", blocked.content);
    assert!(blocked.content.contains("Leave Plan mode"));
    assert_eq!(std::fs::read_to_string(repo.join("inside")).unwrap(), "yes");
}
