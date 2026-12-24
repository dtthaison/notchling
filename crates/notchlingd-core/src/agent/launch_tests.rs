use super::*;
use notchling_agent::defaults::Defaults;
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
    check_pick(&args, false, &Defaults::default(), lookup)
}

#[test]
fn the_pick_uses_the_saved_name_and_defaults_to_ask() {
    let p = pick(json!({})).unwrap();
    assert_eq!(p.endpoint, "gpu");
    assert_eq!(p.mode, "ask");
}

#[test]
fn network_is_a_bool_the_pick_carries_and_the_command_line_never_does() {
    assert_eq!(pick(json!({})).unwrap().network, None);
    let on = pick(json!({"network": true})).unwrap();
    assert_eq!(on.network, Some(true));
    assert_eq!(on.change()["network"], true);
    assert!(pick(json!({})).unwrap().change().get("network").is_none());
    assert!(pick(json!({"network": "on"})).is_err());
    assert!(!argv("/app/notchling", "/w", &on)
        .iter()
        .any(|a| a == "--network"));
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
        &Defaults::default(),
        |_| Some(open.clone()),
    );
    assert!(any.is_ok(), "an endpoint that listed no models takes any");
}

#[test]
fn a_model_kept_from_a_test_starts_and_another_one_is_told_how_to_test_it() {
    let mut row = Saved::new("gpu", "custom", "https://gpu.example/v1");
    row.models = (0..30).map(|i| format!("m{i}")).collect();
    row.named = vec!["free".into()];
    let start = |model: &str| {
        check_pick(
            &json!({"endpoint": "gpu", "model": model}),
            false,
            &Defaults::default(),
            |_| Some(Listed::of(&row)),
        )
    };
    assert_eq!(start("free").unwrap().model, "free");
    assert_eq!(start("m29").unwrap().model, "m29");
    let refused = start("other").unwrap_err();
    let data = refused.data.clone().unwrap();
    assert_eq!(data["reason"], "bad_value");
    assert_eq!(data["field"], "model");
    for part in [
        "gpu doesn't list the model other: free, m0,",
        " m18 and 11 more.",
        "notchling agent endpoint test gpu --model other",
    ] {
        assert!(refused.message.contains(part), "{}", refused.message);
    }
}

#[test]
fn full_is_for_the_app_only() {
    let args = json!({"endpoint": "gpu", "model": "qwen3", "mode": "full"});
    let refused = check_pick(&args, false, &Defaults::default(), lookup).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert_eq!(
        check_pick(&args, true, &Defaults::default(), lookup)
            .unwrap()
            .mode,
        "full"
    );
}

#[cfg(unix)]
#[test]
fn auto_is_the_users_choice_or_the_default_the_user_agreed_to() {
    let args = json!({"endpoint": "gpu", "model": "qwen3", "mode": "auto"});
    let refused = check_pick(&args, false, &Defaults::default(), lookup).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert_eq!(
        check_pick(&args, true, &Defaults::default(), lookup)
            .unwrap()
            .mode,
        "auto"
    );
    let saved = Defaults::of(None, Some("auto"));
    let from_default = check_pick(
        &json!({"endpoint": "gpu", "model": "qwen3"}),
        false,
        &saved,
        lookup,
    )
    .unwrap();
    assert_eq!(from_default.mode, "auto");
    let line = argv("/app/notchling", "/w", &from_default);
    assert_eq!(line[line.len() - 1], "auto");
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
        .new_agent_session(
            &json!({"folder": work.to_str().unwrap(), "tool": "agent", "terminal": true,
            "endpoint": "gpu", "model": "qwen3", "mode": "full"}),
        )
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
        ops.new_agent_session(
            &json!({"folder": work.to_str().unwrap(), "tool": "agent", "terminal": true,
            "endpoint": "gpu", "model": "qwen3"}),
        )
        .unwrap();
    }
    let names: std::collections::HashSet<String> = launcher
        .commands()
        .iter()
        .map(|c| c.argv[1].clone())
        .collect();
    assert_eq!(names.len(), 4, "every start gets its own script");
    let nowhere = ops.new_agent_session(
        &json!({"folder": "/nowhere/at/all", "tool": "agent", "terminal": true,
        "endpoint": "gpu", "model": "qwen3"}),
    );
    assert!(nowhere.is_err());
    let unknown = ops.new_agent_session(
        &json!({"folder": work.to_str().unwrap(), "tool": "agent", "terminal": true,
        "endpoint": "nope", "model": "qwen3"}),
    );
    assert_eq!(unknown.unwrap_err().code, ErrorCode::BadRequest);
    assert_eq!(launcher.commands().len(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

fn from_defaults(args: Value, defaults: &Defaults) -> Result<Pick, ApiError> {
    check_pick(&args, false, defaults, lookup)
}

#[test]
fn defaults_fill_a_missing_endpoint_and_mode() {
    let defaults = Defaults::of(Some("GPU"), Some("plan"));
    let p = from_defaults(json!({"model": "qwen3"}), &defaults).unwrap();
    assert_eq!(p.endpoint, "gpu");
    assert_eq!(p.mode, "plan");
}

#[test]
fn what_the_caller_names_wins_over_the_defaults() {
    let defaults = Defaults::of(Some("other"), Some("plan"));
    let p = from_defaults(
        json!({"endpoint": "gpu", "model": "qwen3", "mode": "edits"}),
        &defaults,
    )
    .unwrap();
    assert_eq!((p.endpoint.as_str(), p.mode.as_str()), ("gpu", "edits"));
}

#[test]
fn a_stale_default_endpoint_says_so_plainly() {
    let defaults = Defaults::of(Some("gone"), None);
    let e = from_defaults(json!({"model": "qwen3"}), &defaults).unwrap_err();
    assert!(e.message.contains("default endpoint gone"), "{}", e.message);
    let named =
        from_defaults(json!({"endpoint": "gone", "model": "qwen3"}), &defaults).unwrap_err();
    assert_eq!(named.message, "There is no endpoint named gone.");
}

#[test]
fn no_endpoint_and_no_default_is_a_usage_error() {
    let e = from_defaults(json!({"model": "qwen3"}), &Defaults::default()).unwrap_err();
    assert_eq!(e.message, USAGE);
}

#[test]
fn a_default_never_picks_full() {
    let defaults = Defaults::of(Some("gpu"), Some("full"));
    assert_eq!(defaults.mode, None);
    let p = from_defaults(json!({"model": "qwen3"}), &defaults).unwrap();
    assert_eq!(p.mode, "ask");
}
