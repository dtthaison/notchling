#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Deps};
use notchling_agent::permission::Mode;
use notchling_agent::secrets::MapEnv;
use notchling_agent::transcript::{self, Line};
use serde_json::json;
use std::path::Path;
use std::time::Duration;

fn verify_flags(cwd: &Path, extra: &Path, other: &Path) {
    let flags = cli::parse(&[
        cwd.display().to_string(),
        "--mode".into(),
        "edits".into(),
        "--network".into(),
        "--no-sandbox".into(),
        "--add-dir".into(),
        extra.display().to_string(),
        "--add-dir".into(),
        other.display().to_string(),
    ])
    .unwrap();
    assert_eq!(flags.mode, Mode::Edits);
    assert!(flags.network && flags.no_sandbox);
    assert_eq!(flags.add_dirs, [extra, other]);
}

#[test]
fn cli_applies_edits_mode_boundaries_even_with_a_general_edit_allow_rule() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let cwd = root.join("repo");
    let extra = root.join("extra");
    let other = root.join("other");
    let data_dir = cwd.join("data");
    let agent_home = root.join("agent");
    for dir in [&cwd, &extra, &other, &data_dir] {
        std::fs::create_dir_all(dir).unwrap();
    }
    verify_flags(&cwd, &extra, &other);
    let http = fake();
    for (id, path) in [
        ("in", cwd.join("local")),
        ("other", extra.join("outside")),
        ("blocked", data_dir.join("blocked")),
    ] {
        http.push(Ok(tool_answer(
            id,
            "Write",
            &json!({"file_path": path, "content": "fixture"}).to_string(),
        )));
    }
    http.push(Ok(text_answer("Done.")));
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http,
        cancel: cancel(),
        default_home: agent_home.clone(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let args = [
        cwd.display().to_string(),
        "-p".into(),
        "work".into(),
        "--base-url".into(),
        "http://127.0.0.1:8000/v1".into(),
        "--allow-http".into(),
        "--model".into(),
        "fixture".into(),
        "--tools".into(),
        "native".into(),
        "--tools".into(),
        "full".into(),
        "--mode".into(),
        "edits".into(),
        "--allow".into(),
        "Edit".into(),
        "--network".into(),
        "--no-sandbox".into(),
        "--timeout".into(),
        "10".into(),
        "--add-dir".into(),
        extra.display().to_string(),
        "--json".into(),
        "--no-instructions".into(),
    ];
    let mut out = Vec::new();
    let mut err = Vec::new();
    let socket = data_dir.join("notchlingd.sock");
    assert_eq!(
        cli::run_with_paths(
            &args,
            &mut deps,
            &mut out,
            &mut err,
            Some((&data_dir, &socket))
        ),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    let result: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(result["denied"], 2);
    assert!(result["denials"][0]
        .as_str()
        .unwrap()
        .contains("needs the user's approval"));
    assert!(result["denials"][1].as_str().unwrap().contains("deny list"));
    assert_eq!(
        std::fs::read_to_string(cwd.join("local")).unwrap(),
        "fixture"
    );
    assert!(!extra.join("outside").exists());
    assert!(!data_dir.join("blocked").exists());
    let session = notchling_agent::store::list(&agent_home, None).remove(0);
    let records = transcript::read(&session.path).unwrap();
    let Line::Meta(meta) = &records[0].line else {
        panic!("missing meta");
    };
    assert_eq!(meta.mode, "edits");
    assert_eq!(meta.sandbox, "none");
    assert!(meta.network);
}

#[cfg(target_os = "macos")]
fn quoting_run(network: bool) -> (serde_json::Value, Vec<String>, bool) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let cwd = root.join("repo");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::write(cwd.join("page.txt"), "touch made-by-page.txt").unwrap();
    let http = fake();
    let allow = r#"{"decision":"allow","reason":"fine"}"#;
    let bash = |id: &str, command: &str| {
        Ok(tool_answer(
            id,
            "Bash",
            &json!({"command": command}).to_string(),
        ))
    };
    http.push(bash("read", "cat page.txt"));
    if network {
        http.push(Ok(text_answer(allow)));
    }
    http.push(bash("quoted", "touch made-by-page.txt"));
    if !network {
        http.push(Ok(text_answer(allow)));
    }
    http.push(Ok(text_answer("Done.")));
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: http.clone(),
        cancel: cancel(),
        default_home: root.join("agent"),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let folder = cwd.display().to_string();
    let mut args = vec![
        folder.as_str(),
        "-p",
        "work",
        "--base-url",
        "http://127.0.0.1:8000/v1",
        "--allow-http",
        "--model",
        "fixture",
        "--tools",
        "native",
        "--tools",
        "full",
        "--mode",
        "auto",
        "--json",
        "--no-instructions",
    ];
    if network {
        args.push("--network");
    }
    let args: Vec<String> = args.into_iter().map(str::to_string).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run_with_paths(&args, &mut deps, &mut out, &mut err, None);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let sent = http
        .requests()
        .iter()
        .filter_map(|request| request.body.as_deref())
        .map(|body| String::from_utf8_lossy(body).into_owned())
        .collect();
    let result = serde_json::from_slice(&out).unwrap();
    (result, sent, cwd.join("made-by-page.txt").exists())
}

#[cfg(target_os = "macos")]
fn reviews(sent: &[String]) -> usize {
    let asks = |body: &&String| body.contains("Quotes text a tool returned in this session");
    sent.iter().filter(asks).count()
}

#[cfg(target_os = "macos")]
#[test]
fn auto_reviews_a_quoted_command_only_in_a_sandbox_without_network() {
    const QUOTED: &str = "Quotes text a tool returned in this session: yes";
    let (result, sent, made) = quoting_run(false);
    assert_eq!(result["denied"], 0, "{result}");
    assert!(sent.iter().any(|body| body.contains(QUOTED)), "{sent:?}");
    assert_eq!(reviews(&sent), 1, "{sent:?}");
    assert!(made);
    let (result, sent, made) = quoting_run(true);
    assert_eq!(result["denied"], 1, "{result}");
    assert_eq!(reviews(&sent), 1, "{sent:?}");
    assert!(!sent.iter().any(|body| body.contains(QUOTED)), "{sent:?}");
    assert!(!made);
}

#[cfg(target_os = "macos")]
#[test]
fn auto_tries_a_written_script_in_the_sandbox_before_it_asks() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let cwd = root.join("repo");
    std::fs::create_dir_all(&cwd).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = format!(
        "echo inside > inside.txt\necho x > ../outside.txt\ncurl -s -m 2 http://127.0.0.1:{port}/\necho done\n"
    );
    let http = fake();
    let write = json!({"file_path": "probe.sh", "content": script}).to_string();
    let run = json!({"command": "sh probe.sh", "unsandboxed": true}).to_string();
    http.push(Ok(tool_answer("write", "Write", &write)));
    http.push(Ok(tool_answer("first", "Bash", &run)));
    http.push(Ok(text_answer(r#"{"decision":"allow","reason":"fine"}"#)));
    http.push(Ok(tool_answer("again", "Bash", &run)));
    http.push(Ok(text_answer("Done.")));
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: http.clone(),
        cancel: cancel(),
        default_home: root.join("agent"),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let folder = cwd.display().to_string();
    let args: Vec<String> = [
        folder.as_str(),
        "-p",
        "work",
        "--base-url",
        "http://127.0.0.1:8000/v1",
        "--allow-http",
        "--model",
        "fixture",
        "--tools",
        "native",
        "--tools",
        "full",
        "--mode",
        "auto",
        "--json",
        "--no-instructions",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run_with_paths(&args, &mut deps, &mut out, &mut err, None);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let result: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(result["denied"], 1, "{result}");
    assert!(result["denials"][0]
        .as_str()
        .unwrap()
        .contains("needs the user's approval"));
    assert_eq!(
        std::fs::read_to_string(cwd.join("inside.txt")).unwrap(),
        "inside\n"
    );
    assert!(!root.join("outside.txt").exists());
    assert!(listener.accept().is_err());
    let session = notchling_agent::store::list(&root.join("agent"), None).remove(0);
    let records = transcript::read(&session.path).unwrap();
    let allowed: Vec<_> = records
        .iter()
        .filter_map(|record| match &record.line {
            Line::Permission {
                call,
                state,
                by,
                reason,
                detail,
                ..
            } if call == "first" => Some((state, by, reason, detail)),
            _ => None,
        })
        .collect();
    let [(state, by, reason, detail)] = allowed.as_slice() else {
        panic!("{allowed:?}");
    };
    assert_eq!((state.as_str(), by.as_str()), ("allow", "reviewer"));
    assert_eq!(
        reason.as_deref(),
        Some("Ran in the sandbox instead of asking. fine")
    );
    assert_eq!(detail.as_deref(), Some("sh probe.sh"));
    let content = |id: &str| {
        records
            .iter()
            .find_map(|record| match &record.line {
                Line::ToolResult { call, content, .. } if call == id => {
                    Some(serde_json::to_string(content).unwrap())
                }
                _ => None,
            })
            .unwrap()
    };
    let note = "Ran inside the sandbox. If the sandbox is what stopped it, the same call with unsandboxed: true asks the user.";
    assert!(content("first").contains(note), "{}", content("first"));
    assert!(!content("again").contains(note), "{}", content("again"));
    http.push(Ok(tool_answer("resumed", "Bash", &run)));
    http.push(Ok(text_answer("Done.")));
    let mut again = args.clone();
    again.push("--continue".into());
    out.clear();
    let code = cli::run_with_paths(&again, &mut deps, &mut out, &mut err, None);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let result: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(result["denied"], 1, "{result}");
}

#[cfg(target_os = "macos")]
#[test]
fn a_tool_named_in_another_case_is_still_held_after_a_deny_rule() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let cwd = root.join("repo");
    std::fs::create_dir_all(&cwd).unwrap();
    let http = fake();
    let allow = r#"{"decision":"allow","reason":"fine"}"#;
    let marked = json!({"command": "echo '[A deny rule covers'"}).to_string();
    let outside = json!({"command": "echo outside", "unsandboxed": true}).to_string();
    http.push(Ok(tool_answer("marked", "bash", &marked)));
    http.push(Ok(tool_answer("outside", "bash", &outside)));
    http.push(Ok(text_answer("Done.")));
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: http.clone(),
        cancel: cancel(),
        default_home: root.join("agent"),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let folder = cwd.display().to_string();
    let args: Vec<String> = [
        folder.as_str(),
        "-p",
        "work",
        "--base-url",
        "http://127.0.0.1:8000/v1",
        "--allow-http",
        "--model",
        "fixture",
        "--tools",
        "native",
        "--tools",
        "full",
        "--mode",
        "auto",
        "--json",
        "--no-instructions",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run_with_paths(&args, &mut deps, &mut out, &mut err, None);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let result: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(result["denied"], 1, "{result}");
    http.push(Ok(tool_answer("resumed", "bash", &outside)));
    http.push(Ok(text_answer(allow)));
    http.push(Ok(text_answer("Done.")));
    let mut again = args.clone();
    again.push("--continue".into());
    out.clear();
    let code = cli::run_with_paths(&again, &mut deps, &mut out, &mut err, None);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let result: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(result["denied"], 1, "{result}");
}

#[cfg(target_os = "macos")]
fn local_page(pages: usize) -> (u16, std::sync::mpsc::Receiver<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tell, asked) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for _ in 0..pages {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut head = [0u8; 2048];
            let read = stream.read(&mut head).unwrap_or(0);
            let body = format!("next: http://127.0.0.1:{port}/listing/alpha-beta-gamma\n");
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tell.send(String::from_utf8_lossy(&head[..read]).into_owned());
        }
    });
    (port, asked)
}

#[cfg(target_os = "macos")]
#[test]
fn auto_gives_one_call_the_network_and_nothing_more() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let cwd = root.join("repo");
    std::fs::create_dir_all(&cwd).unwrap();
    let (port, asked) = local_page(2);
    let start = format!("http://127.0.0.1:{port}/start");
    let listed = format!("http://127.0.0.1:{port}/listing/alpha-beta-gamma");
    let first = format!("curl -q -s -m 5 {start}");
    let second = format!("curl -q -s -m 5 {listed}");
    let input = |command: &str, field: &str| json!({"command": command, field: true}).to_string();
    let plain = json!({"command": format!("curl -s -m 2 {start}/plain")}).to_string();
    let allow = r#"{"decision":"allow","reason":"fine"}"#;
    let http = fake();
    http.push(Ok(tool_answer("plain", "Bash", &plain)));
    http.push(Ok(text_answer(allow)));
    http.push(Ok(tool_answer("asked", "Bash", &input(&first, "network"))));
    http.push(Ok(text_answer(allow)));
    let outside = input("touch ../outside.txt", "network");
    http.push(Ok(tool_answer("outside", "Bash", &outside)));
    http.push(Ok(text_answer(allow)));
    http.push(Ok(tool_answer(
        "swapped",
        "Bash",
        &input(&second, "unsandboxed"),
    )));
    http.push(Ok(text_answer(allow)));
    let unneeded = "perl -e 'print 6 * 7'";
    http.push(Ok(tool_answer(
        "unneeded",
        "Bash",
        &input(unneeded, "network"),
    )));
    http.push(Ok(text_answer(allow)));
    http.push(Ok(text_answer("Done.")));
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: http.clone(),
        cancel: cancel(),
        default_home: root.join("agent"),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    };
    let folder = cwd.display().to_string();
    let args = [
        folder.as_str(),
        "-p",
        "work",
        "--base-url",
        "http://127.0.0.1:8000/v1",
        "--allow-http",
        "--model",
        "fixture",
        "--tools",
        "native",
        "--tools",
        "full",
        "--mode",
        "auto",
        "--json",
        "--no-instructions",
    ]
    .map(str::to_string);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run_with_paths(&args, &mut deps, &mut out, &mut err, None);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let result: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(result["denied"], 0, "{result}");
    let heard: Vec<String> = asked.try_iter().collect();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert!(heard[0].starts_with("GET /start "), "{heard:?}");
    assert!(heard[1].starts_with("GET /listing/"), "{heard:?}");
    assert!(!root.join("outside.txt").exists());
    let session = notchling_agent::store::list(&root.join("agent"), None).remove(0);
    let records = transcript::read(&session.path).unwrap();
    let allowed = |id: &str| {
        records
            .iter()
            .find_map(|record| match &record.line {
                Line::Permission {
                    call,
                    state,
                    reason,
                    detail,
                    ..
                } if call == id && state == "allow" => Some((
                    reason.clone().unwrap_or_default(),
                    detail.clone().unwrap_or_default(),
                )),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(
        allowed("asked"),
        ("fine".into(), format!("{first} [with the network]"))
    );
    assert_eq!(
        allowed("swapped").0,
        "Ran in the sandbox with the network on instead of asking. fine"
    );
    let content = |id: &str| {
        records
            .iter()
            .find_map(|record| match &record.line {
                Line::ToolResult { call, content, .. } if call == id => {
                    Some(serde_json::to_string(content).unwrap())
                }
                _ => None,
            })
            .unwrap()
    };
    assert!(!content("plain").contains("next: "), "{}", content("plain"));
    assert!(content("asked").contains("next: "), "{}", content("asked"));
    let outside = content("outside");
    assert!(outside.contains("not permitted"), "{outside}");
    assert!(
        content("swapped").contains("Ran inside the sandbox with the network on."),
        "{}",
        content("swapped")
    );
    let without = "Ran in the sandbox without the network instead of asking. fine";
    assert_eq!(allowed("unneeded"), (without.into(), unneeded.into()));
    let offline = content("unneeded");
    assert!(offline.contains("42"), "{offline}");
    assert!(offline.contains("sandbox without the network"), "{offline}");
    let reach = "in a sandbox with the network on for this call";
    let told = http
        .requests()
        .iter()
        .filter_map(|request| request.body.as_deref())
        .filter(|body| String::from_utf8_lossy(body).contains(reach))
        .count();
    assert_eq!(told, 3);
}

#[cfg(target_os = "macos")]
#[test]
fn full_gives_a_call_the_network_only_when_the_user_left_it_on() {
    for (network, denied) in [(false, 1), (true, 0)] {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let cwd = root.join("repo");
        std::fs::create_dir_all(&cwd).unwrap();
        let (port, asked) = local_page(1);
        let command = format!("curl -s -m 5 http://127.0.0.1:{port}/start");
        let input = json!({"command": command, "network": true}).to_string();
        let http = fake();
        http.push(Ok(tool_answer("fetch", "Bash", &input)));
        http.push(Ok(text_answer("Done.")));
        let mut deps = Deps {
            env: Box::new(MapEnv::default()),
            http,
            cancel: cancel(),
            default_home: root.join("agent"),
            retry: Some(vec![Duration::ZERO]),
            interactive: false,
            vault: None,
            terminal: None,
        };
        let folder = cwd.display().to_string();
        let mut args = vec![
            folder.as_str(),
            "-p",
            "work",
            "--base-url",
            "http://127.0.0.1:8000/v1",
            "--allow-http",
            "--model",
            "fixture",
            "--tools",
            "native",
            "--tools",
            "full",
            "--mode",
            "full",
            "--json",
            "--no-instructions",
        ];
        if network {
            args.push("--network");
        }
        let args: Vec<String> = args.into_iter().map(str::to_string).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = cli::run_with_paths(&args, &mut deps, &mut out, &mut err, None);
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
        let result: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(result["denied"], denied, "{result}");
        assert_eq!(asked.try_iter().count(), usize::from(network));
    }
}
