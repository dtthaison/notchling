use super::*;

fn with_modes(base: Responder, modes: &'static [&'static str], set_mode: Value) -> Responder {
    Arc::new(move |m: &Value, h: &FakeHandle| {
        let method = m.get("method").and_then(Value::as_str).unwrap_or("");
        match method {
            "session/new" | "session/load" => {
                let available: Vec<Value> = modes.iter().map(|id| json!({"id": id})).collect();
                let session = if method == "session/new" {
                    json!("sess-1")
                } else {
                    m["params"]["sessionId"].clone()
                };
                answer(
                    h,
                    m,
                    json!({"sessionId": session, "configOptions": config(),
                        "modes": {"currentModeId": "default", "availableModes": available}}),
                );
            }
            "session/set_mode" => {
                if set_mode.get("error").is_some() {
                    h.push(&json!({"jsonrpc": "2.0", "id": m["id"], "error": set_mode["error"]}));
                } else {
                    answer(h, m, json!({}));
                }
            }
            _ => base(m, h),
        }
    })
}

const ALL: &[&str] = &["default", "accept-edits", "auto", "plan"];
const NO_AUTO: &[&str] = &["default", "accept-edits", "plan"];

fn set_modes(h: &FakeHandle) -> Vec<String> {
    h.requests("session/set_mode")
        .iter()
        .map(|r| r["params"]["modeId"].as_str().unwrap().to_string())
        .collect()
}

fn auto_rig(on_prompt: OnPrompt) -> Rig {
    rig_with(with_modes(agent(on_prompt), ALL, json!({})))
}

fn write_options(rig: &Rig) -> Options {
    let mut options = rig.options(Tool::Agy, "build it");
    options.write = true;
    options
}

fn prompt_text(h: &FakeHandle) -> String {
    h.requests("session/prompt")[0]["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn a_write_run_asks_for_auto_mode_and_not_accept_edits() {
    let rig = auto_rig(plain_text_turn());
    let (outcome, _) = run_it(&rig, &write_options(&rig));
    assert_eq!(outcome.error, None, "{outcome:?}");
    let h = rig.agy.spawned().remove(0);
    assert_eq!(set_modes(&h), ["auto"]);
    assert!(set_options(&h).iter().all(|(id, _)| id != "mode"));
    let prompt = prompt_text(&h);
    assert!(prompt.contains("sandbox"), "{prompt}");
    assert!(prompt.contains("the caller commits"), "{prompt}");
}

#[test]
fn auto_mode_is_set_before_the_prompt() {
    let rig = auto_rig(plain_text_turn());
    run_it(&rig, &write_options(&rig));
    let h = rig.agy.spawned().remove(0);
    let methods: Vec<String> = h
        .written()
        .iter()
        .filter_map(|m| m.get("method").and_then(Value::as_str).map(String::from))
        .collect();
    let at = |name: &str| methods.iter().position(|m| m == name).unwrap();
    assert!(at("session/new") < at("session/set_mode"), "{methods:?}");
    assert!(at("session/set_mode") < at("session/prompt"), "{methods:?}");
}

#[test]
fn a_continued_write_run_sets_auto_mode_too() {
    let rig = auto_rig(plain_text_turn());
    let mut options = write_options(&rig);
    options.session = Some("sess-1".into());
    let (outcome, _) = run_it(&rig, &options);
    assert_eq!(outcome.error, None, "{outcome:?}");
    assert_eq!(set_modes(&rig.agy.spawned()[0]), ["auto"]);
}

#[test]
fn a_read_only_run_never_asks_for_auto_mode() {
    let rig = auto_rig(plain_text_turn());
    let (outcome, _) = run_it(&rig, &rig.options(Tool::Agy, "look"));
    assert_eq!(outcome.error, None, "{outcome:?}");
    let h = rig.agy.spawned().remove(0);
    assert!(set_modes(&h).is_empty());
    assert!(set_options(&h).is_empty());
}

#[test]
fn tools_off_and_confined_runs_never_ask_for_auto_mode() {
    let mut off = auto_rig(plain_text_turn());
    off.deps.tools_off = true;
    run_it(&off, &write_options(&off));
    assert!(set_modes(&off.agy.spawned()[0]).is_empty());

    let mut confined = auto_rig(plain_text_turn());
    confined.deps.confine = true;
    run_it(&confined, &write_options(&confined));
    let h = confined.agy.spawned().remove(0);
    assert!(set_modes(&h).is_empty());
    assert_eq!(set_options(&h), [("mode".into(), "default".into())]);
}

#[test]
fn without_auto_on_the_account_the_run_falls_back_to_accept_edits() {
    let rig = rig_with(with_modes(agent(plain_text_turn()), NO_AUTO, json!({})));
    let (outcome, _) = run_it(&rig, &write_options(&rig));
    assert_eq!(outcome.error, None, "{outcome:?}");
    let h = rig.agy.spawned().remove(0);
    assert!(set_modes(&h).is_empty());
    assert_eq!(set_options(&h), [("mode".into(), "accept-edits".into())]);
    assert!(prompt_text(&h).contains("the caller builds, tests and commits"));
}

#[test]
fn a_refused_set_mode_fails_the_run_before_prompting() {
    let refusal = json!({"error": {"code": -32602, "message": "no such mode"}});
    let rig = rig_with(with_modes(agent(plain_text_turn()), ALL, refusal));
    let (outcome, _) = run_it(&rig, &write_options(&rig));
    assert_eq!(
        outcome.error.as_deref(),
        Some("Couldn't set mode: no such mode")
    );
    assert!(rig.agy.spawned()[0].requests("session/prompt").is_empty());
}

#[test]
fn the_child_gets_cargo_on_its_path_and_a_target_under_tmp_only_for_a_write_run() {
    let rig = auto_rig(plain_text_turn());
    run_it(&rig, &write_options(&rig));
    let env = rig.agy.envs().remove(0);
    let target = env
        .iter()
        .find(|(k, _)| k == "CARGO_TARGET_DIR")
        .map(|(_, v)| v.clone())
        .expect("a target folder");
    assert!(target.starts_with("/tmp/") || target.starts_with("/private/tmp/"));

    let read = auto_rig(plain_text_turn());
    run_it(&read, &read.options(Tool::Agy, "look"));
    assert!(read.agy.envs()[0]
        .iter()
        .all(|(k, _)| k != "CARGO_TARGET_DIR" && k != "PATH"));
}

#[cfg(unix)]
#[test]
fn the_sandbox_env_puts_cargo_first_and_keeps_only_a_tmp_target() {
    use std::ffi::OsStr;
    let env = agy_confine::sandbox_env(
        Some(OsStr::new("/usr/bin:/bin")),
        Some(Path::new("/home/me")),
        Some(OsStr::new("/home/me/.cache/cargo-target")),
    );
    assert_eq!(
        env,
        [
            (
                "PATH".to_string(),
                "/home/me/.cargo/bin:/usr/bin:/bin".to_string()
            ),
            (
                "CARGO_TARGET_DIR".to_string(),
                agy_confine::SANDBOX_TARGET.to_string()
            ),
        ]
    );
    let kept = agy_confine::sandbox_env(
        Some(OsStr::new("/home/me/.cargo/bin:/bin")),
        Some(Path::new("/home/me")),
        Some(OsStr::new("/tmp/nl-target-shared")),
    );
    assert_eq!(kept[0].1, "/home/me/.cargo/bin:/bin");
    assert_eq!(kept[1].1, "/tmp/nl-target-shared");
}

fn permission_in_auto(kind: &'static str, call: Value, folder: &Path) -> (String, Vec<String>) {
    let rig = auto_rig(asking_with(kind, call, json!("q")));
    let mut options = write_options(&rig);
    options.folder = folder.to_string_lossy().into_owned();
    let (outcome, _) = run_it(&rig, &options);
    let h = rig.agy.spawned().remove(0);
    let option = replies_to(&h, &json!("q"))[0]["result"]["outcome"]["optionId"]
        .as_str()
        .unwrap()
        .to_string();
    (option, outcome.declined)
}

#[test]
fn in_auto_mode_an_edit_inside_the_folder_is_allowed_and_one_outside_is_declined() {
    let dir = crate::delegate::test_support::scratch("auto-edit");
    let dir = std::fs::canonicalize(dir).unwrap();
    let inside = json!({"locations": [{"path": dir.join("src/new.rs")}]});
    assert_eq!(permission_in_auto("edit", inside, &dir).0, "allow");
    let relative = json!({"rawInput": {"Path": "docs/a.md"}});
    assert_eq!(permission_in_auto("edit", relative, &dir).0, "allow");
    for path in [
        "/etc/passwd".to_string(),
        dir.join("../escape.txt").to_string_lossy().into_owned(),
        dir.join(".git/config").to_string_lossy().into_owned(),
        "/tmp/elsewhere.txt".to_string(),
    ] {
        let call = json!({"locations": [{"path": path}]});
        let (option, declined) = permission_in_auto("edit", call, &dir);
        assert_eq!(option, "deny", "{path}");
        assert_eq!(declined, ["edit request"], "{path}");
    }
    assert_eq!(permission_in_auto("edit", json!({}), &dir).0, "deny");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc", dir.join("link")).unwrap();
        let call = json!({"locations": [{"path": dir.join("link/hosts")}]});
        assert_eq!(permission_in_auto("edit", call, &dir).0, "deny");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn in_auto_mode_a_command_that_bypasses_the_sandbox_is_declined() {
    let dir = crate::delegate::test_support::scratch("auto-bypass");
    let dir = std::fs::canonicalize(dir).unwrap();
    for raw in [
        json!({"CommandLine": "cargo test", "BypassSandbox": true}),
        json!({"CommandLine": "curl https://example.com", "BypassSandbox": false}),
    ] {
        let (option, declined) = permission_in_auto("execute", json!({"rawInput": raw}), &dir);
        assert_eq!(option, "deny");
        assert_eq!(declined, ["execute request"]);
    }
    let _ = std::fs::remove_dir_all(dir);
}
