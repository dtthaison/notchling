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
