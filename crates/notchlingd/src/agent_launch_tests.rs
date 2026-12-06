use super::*;
use notchling_engine::control::FakeLauncher;
use std::sync::Arc;

fn gpu() -> Listed {
    Listed {
        name: "gpu".into(),
        host: "gpu.example".into(),
        models: vec!["qwen3".into()],
    }
}

fn lookup(name: &str) -> Option<Listed> {
    (name == "gpu").then(gpu)
}

fn pick(extra: Value) -> Result<Pick, ApiError> {
    let mut args = json!({"endpoint": "GPU", "model": "qwen3"});
    if let (Some(into), Some(from)) = (args.as_object_mut(), extra.as_object()) {
        into.extend(from.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    check_pick(&args, false, lookup)
}

#[test]
fn the_pick_uses_the_saved_name_and_defaults_to_ask() {
    let p = pick(json!({})).unwrap();
    assert_eq!(p.endpoint, "gpu");
    assert_eq!(p.mode, "ask");
}

#[test]
fn the_pick_refuses_what_the_endpoint_does_not_offer() {
    assert!(pick(json!({"endpoint": "other"})).is_err());
    assert!(pick(json!({"model": "other"})).is_err());
    assert!(pick(json!({"model": "two words"})).is_err());
    assert!(pick(json!({"mode": "yolo"})).is_err());
    let open = Listed {
        models: Vec::new(),
        ..gpu()
    };
    let any = check_pick(
        &json!({"endpoint": "gpu", "model": "whatever"}),
        false,
        |_| Some(open.clone()),
    );
    assert!(any.is_ok(), "an endpoint that listed no models takes any");
}

#[test]
fn full_is_for_the_app_only() {
    let args = json!({"endpoint": "gpu", "model": "qwen3", "mode": "full"});
    let refused = check_pick(&args, false, lookup).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert_eq!(check_pick(&args, true, lookup).unwrap().mode, "full");
}

#[test]
fn the_command_line_names_the_endpoint_and_never_a_key_or_a_flag_that_loosens() {
    let p = pick(json!({"mode": "plan"})).unwrap();
    let line = argv("/app/notchling", "/work/a b", &p);
    assert_eq!(
        line,
        [
            "/app/notchling",
            "agent",
            "/work/a b",
            "--endpoint",
            "gpu",
            "--model",
            "qwen3",
            "--mode",
            "plan"
        ]
    );
    for banned in [
        "--no-sandbox",
        "--allow-http",
        "--base-url",
        "--allow",
        "--network",
    ] {
        assert!(!line.iter().any(|a| a == banned), "{banned}");
    }
}

#[test]
fn the_script_quotes_everything_and_removes_itself() {
    let p = pick(json!({})).unwrap();
    let text = script(
        &argv("/app/it's/notchling", "/work/it's here", &p),
        "/work/it's here",
    );
    assert!(text.starts_with("#!/bin/zsh\nrm -f -- \"$0\"\n"));
    assert!(text.contains("cd '/work/it'\\''s here' || exit 1\n"));
    assert!(text.contains(
        "exec '/app/it'\\''s/notchling' 'agent' '/work/it'\\''s here' '--endpoint' 'gpu'"
    ));
    assert_eq!(shell_quote("a b"), "'a b'");
}

#[test]
fn listed_reads_the_saved_row_and_nothing_else() {
    let dir = std::env::temp_dir().join(format!("agent-launch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(FILE);
    let mut registry = Registry::default();
    let mut row = Saved::new("gpu", "custom", "http://100.64.0.9:8000/v1");
    row.models = vec!["qwen3".into()];
    registry.upsert(row);
    registry.save(&file).unwrap();
    let found = listed(&file, "GPU").unwrap();
    assert_eq!(found.host, "100.64.0.9");
    assert_eq!(found.models, ["qwen3"]);
    assert!(listed(&file, "other").is_none());
    assert!(listed(&dir.join("missing.json"), "gpu").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn starting_writes_a_private_script_and_opens_it_without_a_key() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("agent-start-{}", std::process::id()));
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut registry = Registry::default();
    let mut row = Saved::new("gpu", "custom", "http://100.64.0.9:8000/v1");
    row.models = vec!["qwen3".into()];
    registry.upsert(row);
    registry.save(&dir.join(FILE)).unwrap();
    let launcher = Arc::new(FakeLauncher::default());
    let roots = notchling_engine::sessions::Roots {
        main_dir: dir.join("claude"),
        lanes_file: dir.join("lanes.json"),
    };
    let ops =
        crate::acting_ops_tests::setup_in(true, &[], json!([]), roots, Some(launcher.clone()))
            .ops
            .with_agent_data(dir.clone());
    let reply = ops
        .new_agent_session(&json!({"folder": work.to_str().unwrap(), "tool": "agent",
            "endpoint": "gpu", "model": "qwen3", "mode": "full"}))
        .unwrap();
    assert_eq!(reply["started"], true);
    assert_eq!(reply["mode"], "full");
    let commands = launcher.commands();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].argv[0], "/usr/bin/open");
    let path = std::path::PathBuf::from(&commands[0].argv[1]);
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("'--endpoint' 'gpu' '--model' 'qwen3' '--mode' 'full'"));
    assert!(!text.contains("no-sandbox"));
    for _ in 0..3 {
        ops.new_agent_session(&json!({"folder": work.to_str().unwrap(), "tool": "agent",
            "endpoint": "gpu", "model": "qwen3"}))
            .unwrap();
    }
    let names: std::collections::HashSet<String> = launcher
        .commands()
        .iter()
        .map(|c| c.argv[1].clone())
        .collect();
    assert_eq!(names.len(), 4, "every start gets its own script");
    let nowhere = ops.new_agent_session(&json!({"folder": "/nowhere/at/all", "tool": "agent",
        "endpoint": "gpu", "model": "qwen3"}));
    assert!(nowhere.is_err());
    let unknown = ops.new_agent_session(&json!({"folder": work.to_str().unwrap(), "tool": "agent",
        "endpoint": "nope", "model": "qwen3"}));
    assert_eq!(unknown.unwrap_err().code, ErrorCode::BadRequest);
    assert_eq!(launcher.commands().len(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}
