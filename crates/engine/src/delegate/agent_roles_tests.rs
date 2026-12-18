use super::*;
use crate::delegate::agent_target::ENDPOINTS_FILE;
use crate::delegate::role_models;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;

fn saved(rig: &Rig, names: &[&str]) {
    let endpoints: Vec<Value> = names
        .iter()
        .map(|n| json!({"name": n, "preset": "openai", "url": "http://127.0.0.1:1"}))
        .collect();
    std::fs::write(
        rig.root.join(ENDPOINTS_FILE),
        json!({"version": 1, "endpoints": endpoints}).to_string(),
    )
    .expect("endpoint list");
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn override_file(rig: &Rig) -> std::path::PathBuf {
    rig.deps.catalog_file.clone().expect("catalog file")
}

#[test]
fn a_role_can_pick_an_agent_endpoint_and_model() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    std::fs::write(&file, r#"{"codex": {"picks": []}}"#).expect("override");
    let mut out = Vec::new();
    let code = run(
        &strings(&[
            "--pick",
            "Code",
            "--endpoint",
            "Local",
            "--model",
            "qwen3-coder",
        ]),
        true,
        Some(&file),
        Some(&rig.root.join(ENDPOINTS_FILE)),
        &mut out,
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&out));
    let v: Value = serde_json::from_slice(&out).expect("json");
    assert_eq!(v["ok"], true);
    assert_eq!(v["endpoint"], "local");
    assert_eq!(
        for_role(Some(&file), "code"),
        Some(AgentPick {
            endpoint: "local".into(),
            model: "qwen3-coder".into(),
            effort: String::new(),
        })
    );
    let root: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("read")).expect("json");
    assert_eq!(root["codex"], json!({"picks": []}));

    let mut out = Vec::new();
    let code = role_models::run_for(&strings(&["--for", "code"]), true, &rig.deps, &mut out);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&out));
    let v: Value = serde_json::from_slice(&out).expect("json");
    assert_eq!(v["picks"][0]["tool"], "agent");
    assert_eq!(v["picks"][0]["endpoint"], "local");
    assert_eq!(v["picks"][0]["model"], "qwen3-coder");

    let mut out = Vec::new();
    role_models::run_for(&strings(&["--for", "code"]), false, &rig.deps, &mut out);
    let text = String::from_utf8(out).expect("utf8");
    assert_eq!(
        text.lines().next(),
        Some("agent --endpoint local --model qwen3-coder")
    );
}

#[test]
fn an_unknown_endpoint_is_refused_for_a_role() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    let mut out = Vec::new();
    let code = run(
        &strings(&["--pick", "fix", "--endpoint", "nowhere", "--model", "m"]),
        false,
        Some(&file),
        Some(&rig.root.join(ENDPOINTS_FILE)),
        &mut out,
    );
    assert_eq!(code, 1);
    assert!(String::from_utf8_lossy(&out).contains("nowhere"));
    assert_eq!(for_role(Some(&file), "fix"), None);
    assert!(!file.exists());
}

#[test]
fn a_bad_role_or_missing_flags_are_refused() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    let endpoints = rig.root.join(ENDPOINTS_FILE);
    let chosen = AgentPick {
        endpoint: "local".into(),
        model: "m".into(),
        effort: String::new(),
    };
    assert!(pick(&file, Some(&endpoints), "boss", &chosen).is_err());
    let mut out = Vec::new();
    assert_eq!(
        run(
            &strings(&["--pick", "code", "--model", "m"]),
            false,
            Some(&file),
            Some(&endpoints),
            &mut out
        ),
        2
    );
    let mut out = Vec::new();
    assert_eq!(
        run(
            &strings(&["--pick"]),
            false,
            Some(&file),
            Some(&endpoints),
            &mut out
        ),
        2
    );
}

#[test]
fn a_pick_whose_endpoint_was_removed_is_skipped_with_a_note() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    let endpoints = rig.root.join(ENDPOINTS_FILE);
    let chosen = AgentPick {
        endpoint: "local".into(),
        model: "m".into(),
        effort: "high".into(),
    };
    pick(&file, Some(&endpoints), "judge", &chosen).expect("picked");
    saved(&rig, &["other"]);
    let mut out = Vec::new();
    role_models::run_for(&strings(&["--for", "judge"]), true, &rig.deps, &mut out);
    let v: Value = serde_json::from_slice(&out).expect("json");
    let picks = v["picks"].as_array().cloned().unwrap_or_default();
    assert!(picks.iter().all(|p| p["tool"] != "agent"));
    assert!(v["notes"].as_array().is_some_and(|n| n
        .iter()
        .any(|n| n.as_str().is_some_and(|s| s.contains("local")))));
}

#[test]
fn bots_reading_the_picks_never_get_an_agent_pick() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    let endpoints = rig.root.join(ENDPOINTS_FILE);
    let chosen = AgentPick {
        endpoint: "local".into(),
        model: "m".into(),
        effort: String::new(),
    };
    pick(&file, Some(&endpoints), "code", &chosen).expect("picked");
    let roles = crate::catalog::roles::Roles::load(Some(file.as_path()));
    let found = role_models::find("code", &roles, &rig.deps);
    assert!(found.picks.iter().all(|(tool, _, _)| tool != "agent"));
    assert_eq!(found.endpoint, None);
}

fn local_pick() -> AgentPick {
    AgentPick {
        endpoint: "local".into(),
        model: "m".into(),
        effort: String::new(),
    }
}

#[test]
fn a_roles_value_that_is_not_an_object_is_refused_not_replaced() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    let endpoints = rig.root.join(ENDPOINTS_FILE);
    let text = r#"{"agent": {"roles": [1, 2]}}"#;
    std::fs::write(&file, text).expect("override");
    let refused = pick(&file, Some(&endpoints), "code", &local_pick()).expect_err("refused");
    assert_eq!(refused, words::agent_pick_bad_file(&file.to_string_lossy()));
    assert_eq!(unpick(&file, "code"), Err(refused));
    assert_eq!(std::fs::read_to_string(&file).expect("read"), text);
}

#[test]
fn unpick_without_a_file_or_a_pick_writes_nothing() {
    let rig = rig(AcpFake::new());
    let file = override_file(&rig);
    assert_eq!(unpick(&file, "code"), Ok(()));
    assert!(!file.exists());
    let text = "{\"codex\": {\"picks\": []}}";
    std::fs::write(&file, text).expect("override");
    assert_eq!(unpick(&file, "code"), Ok(()));
    assert_eq!(std::fs::read_to_string(&file).expect("read"), text);
}

#[test]
fn a_pick_keeps_the_rest_of_the_file_and_its_order() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    let endpoints = rig.root.join(ENDPOINTS_FILE);
    let text = "{\n  \"zeta\": {\"b\": 1, \"a\": 2},\n  \"codex\": {\"picks\": []}\n}\n";
    std::fs::write(&file, text).expect("override");
    pick(&file, Some(&endpoints), "code", &local_pick()).expect("picked");
    let made = std::fs::read_to_string(&file).expect("read");
    assert!(made.starts_with("{\n  \"zeta\": {\"b\": 1, \"a\": 2},\n  \"codex\": {\"picks\": []},"));
    assert_eq!(for_role(Some(&file), "code"), Some(local_pick()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[cfg(unix)]
#[test]
fn a_linked_override_file_is_written_at_its_target() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    let endpoints = rig.root.join(ENDPOINTS_FILE);
    let real = rig.root.join("dotfiles-catalog.json");
    std::fs::write(&real, "{\"codex\": {}}").expect("real");
    std::os::unix::fs::symlink(&real, &file).expect("link");
    pick(&file, Some(&endpoints), "code", &local_pick()).expect("picked");
    assert!(std::fs::symlink_metadata(&file)
        .expect("link meta")
        .file_type()
        .is_symlink());
    assert_eq!(for_role(Some(&real), "code"), Some(local_pick()));
}

#[test]
fn unpick_removes_the_role() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let file = override_file(&rig);
    let endpoints = rig.root.join(ENDPOINTS_FILE);
    let chosen = AgentPick {
        endpoint: "local".into(),
        model: "m".into(),
        effort: String::new(),
    };
    pick(&file, Some(&endpoints), "read", &chosen).expect("picked");
    unpick(&file, "read").expect("unpicked");
    assert_eq!(for_role(Some(&file), "read"), None);
}
