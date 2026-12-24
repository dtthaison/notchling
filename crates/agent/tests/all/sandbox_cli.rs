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
