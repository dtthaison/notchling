#![cfg(unix)]
use crate::common;

use common::{cancel, text_answer, tool_answer};
use notchling_agent::{
    cli::{self, Deps},
    secrets::MapEnv,
    store,
    transcript::{self, Line},
};
use notchling_engine::providers::http_stream::ScriptedStream;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::Arc;

fn run(
    home: &Path,
    folder: &Path,
    script: Arc<ScriptedStream>,
    args: &[&str],
) -> (i32, String, String) {
    let mut deps = Deps {
        env: Box::new(MapEnv::default()),
        http: script,
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: None,
        terminal: None,
        interactive: false,
        vault: None,
    };
    let mut all = vec![folder.display().to_string()];
    all.extend(args.iter().map(|arg| arg.to_string()));
    if args.first() == Some(&"rules") {
        all.swap(0, 1);
    }
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = cli::run(&all, &mut deps, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn headless_cli_runs_allowed_calls_and_records_rule_decisions() {
    let home = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    fs::write(
        home.path().join("settings.json"),
        r#"{"permissions":{"ask":["Glob"],"allow":["Glob"],"deny":["Write(src/blocked.txt)"]}}"#,
    )
    .unwrap();
    let fake = Arc::new(ScriptedStream::default());
    for (id, tool, input) in [
        (
            "allowed",
            "Write",
            json!({"file_path":"src/allowed.txt","content":"allowed"}),
        ),
        (
            "denied",
            "Write",
            json!({"file_path":"src/blocked.txt","content":"blocked"}),
        ),
        ("ask", "Glob", json!({"path":null,"pattern":"*.txt"})),
    ] {
        fake.push(Ok(tool_answer(id, tool, &input.to_string())));
    }
    fake.push(Ok(text_answer("Done")));
    let (code, out, err) = run(
        home.path(),
        folder.path(),
        fake,
        &[
            "-p",
            "test rules",
            "--model",
            "test",
            "--base-url",
            "http://127.0.0.1:1/v1",
            "--allow-http",
            "--allow",
            "Write(src/**)",
            "--allow",
            "Glob",
            "--deny",
            "Read",
            "--deny",
            "Grep",
            "--fail-on-deny",
            "--trust",
            "--tools",
            "full",
            "--json",
            "--timeout",
            "3",
        ],
    );
    assert_eq!(code, cli::DENIED, "{err}");
    assert_eq!(
        fs::read_to_string(folder.path().join("src/allowed.txt")).unwrap(),
        "allowed"
    );
    assert!(!folder.path().join("src/blocked.txt").exists());
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["denied"], 2);
    assert_eq!(
        out["denials"][0],
        "Write: A rule denies this: Write(src/blocked.txt)"
    );
    assert!(out["denials"][1]
        .as_str()
        .unwrap()
        .contains("no one to ask (-p)"));
    let info = store::list(home.path(), None).pop().unwrap();
    let decisions: Vec<_> = transcript::read(&info.path)
        .unwrap()
        .into_iter()
        .filter_map(|record| match record.line {
            Line::Permission {
                call, state, by, ..
            } => Some((call, state, by)),
            _ => None,
        })
        .collect();
    assert_eq!(
        decisions,
        [
            ("allowed".into(), "allow".into(), "rule".into()),
            ("denied".into(), "deny".into(), "rule".into()),
            ("ask".into(), "deny".into(), "mode".into()),
        ]
    );

    let (code, out, err) = run(
        home.path(),
        folder.path(),
        Arc::new(ScriptedStream::default()),
        &["rules", "--json", "--trust", "--deny", "Bash(eval *)"],
    );
    assert_eq!(code, cli::OK, "{err}");
    let list: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(list[0]["deny"], json!(["Write(src/blocked.txt)"]));
    assert_eq!(list[1]["allow"], json!([]));
    assert!(list[1]["file"].as_str().unwrap().contains("/folders/"));
    assert_eq!(list[2]["file"], Value::Null);
    assert_eq!(list[2]["deny"], json!(["Bash(eval *)"]));
    assert!(!home.path().join("folders").exists());
}
