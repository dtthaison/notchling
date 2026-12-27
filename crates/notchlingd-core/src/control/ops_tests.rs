use crate::acting_ops_tests::{app, code, sessions, setup_in, Setup, PROMPT, SESSION};
use crate::catalog_ops_tests::seeded;
use notchling_engine::catalog::LiveModel;
use notchling_engine::control::{
    plan_trust_folder, Call, Command, FakeLauncher, LaunchOutput, Launcher,
};
use notchling_engine::reply::keys;
use notchling_engine::sessions::Roots;
use notchling_local_api::{ops, ErrorCode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn roots(tag: &str) -> (Dir, Roots) {
    let dir = std::env::temp_dir().join(format!("nl-ctl-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lanes.json"),
        r#"[{"name":"b","path":"/lanes/b","accountID":"acc-b","email":"b@example.com"}]"#,
    )
    .unwrap();
    let roots = Roots {
        main_dir: dir.join("claude"),
        lanes_file: dir.join("lanes.json"),
    };
    (Dir(dir), roots)
}

fn control(tag: &str, on: bool) -> (Dir, Setup, Arc<FakeLauncher>) {
    let (dir, roots) = roots(tag);
    let fake = Arc::new(FakeLauncher::new());
    let launcher: Arc<dyn Launcher> = fake.clone();
    let s = setup_in(on, PROMPT, sessions(), roots, Some(launcher));
    (dir, s, fake)
}

fn call(s: &Setup, op: &str, args: Value) -> Result<Value, (ErrorCode, String)> {
    s.ops
        .call(&app(), op, &args)
        .map_err(|e| (e.code, e.message))
}

fn main_login(argv: &[&str]) -> Command {
    Command::new(argv).for_config_dir(None)
}

#[test]
fn nothing_runs_while_acting_is_off() {
    let (_d, s, fake) = control("off", false);
    for op in crate::acting_ops::CONTROL_OPS {
        let args = json!({"id": "job-a", "folder": "/w", "to_config_dir": "/lanes/b", "command": "/compact"});
        assert_eq!(
            code(s.ops.call(&app(), op, &args)).0,
            ErrorCode::Forbidden,
            "{op}"
        );
    }
    assert!(fake.calls().is_empty());
}

#[test]
fn stop_and_remove_run_claude_for_the_job() {
    let (_d, s, fake) = control("stop", true);
    assert_eq!(
        call(&s, ops::SESSION_STOP, json!({"id": "job-a"})),
        Ok(json!({"stopped": true}))
    );
    assert_eq!(
        call(&s, ops::SESSION_REMOVE, json!({"id": "job-a"})),
        Ok(json!({"removed": true}))
    );
    assert_eq!(
        fake.commands(),
        [
            main_login(&["claude", "stop", "abcd1234"]),
            main_login(&["claude", "rm", "abcd1234"])
        ]
    );
    let (c, m) = call(&s, ops::SESSION_STOP, json!({"id": "term"})).unwrap_err();
    assert_eq!(c, ErrorCode::BadRequest);
    assert!(m.contains("only a background session"), "{m}");
    assert_eq!(
        call(&s, ops::SESSION_REMOVE, json!({"id": "nope"}))
            .unwrap_err()
            .0,
        ErrorCode::BadRequest
    );
    assert_eq!(fake.calls().len(), 2);
}

#[test]
fn a_removed_claude_job_is_published_as_deleted() {
    let (_d, s, _fake) = control("remove-published", true);
    assert_eq!(
        call(&s, ops::SESSION_REMOVE, json!({"id": "job-a"})),
        Ok(json!({"removed": true}))
    );
    assert_eq!(
        s.room.named("session.changed"),
        [json!({"id": "job-a", "session": SESSION, "row": null, "deleted": true})]
    );
}

#[test]
fn a_claude_job_that_was_not_removed_is_not_published() {
    let (_d, s, fake) = control("remove-failed", true);
    fake.push_output(Ok(LaunchOutput {
        code: 1,
        output: String::new(),
        stderr: "no such job".into(),
    }));
    let (code, _) = call(&s, ops::SESSION_REMOVE, json!({"id": "job-a"})).unwrap_err();
    assert_eq!(code, ErrorCode::Failed);
    assert_eq!(fake.calls().len(), 1);
    assert!(s.room.named("session.changed").is_empty());
}

#[test]
fn a_row_of_no_known_tool_is_refused_never_run_as_claude() {
    let (_d, s, fake) = control("unknown-tool", true);
    for op in [ops::SESSION_STOP, ops::SESSION_REMOVE] {
        let err = s.ops.call(&app(), op, &json!({"id": "zz:1"})).unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{op}");
        assert_eq!(
            err.data.as_ref().and_then(|d| d["reason"].as_str()),
            Some("unknown_tool"),
            "{op}"
        );
    }
    assert!(fake.calls().is_empty());
}

#[test]
fn foreign_codex_session_stop_and_remove_reach_the_provider() {
    use crate::codex_ops::tests::{setup, SESSION};
    use notchling_engine::tools::codex::fake::FakeRun;

    let (_dir, acting, _) = control("codex-actions", true);
    let codex = setup("session-actions", true);
    acting.ops.attach_codex(codex.ops.clone());
    let args = json!({"id": format!("codex:{SESSION}")});
    codex.spawner.push(FakeRun::held(&[]));
    codex
        .call(ops::CODEX_SEND, json!({"id": args["id"], "text": "go"}))
        .unwrap();

    assert_eq!(
        call(&acting, ops::SESSION_STOP, args.clone()),
        Ok(json!({"stopped": true}))
    );
    assert_eq!(codex.spawner.processes()[0].interrupts(), 1);
    assert_eq!(
        call(&acting, ops::SESSION_REMOVE, args),
        Ok(json!({"removed": true}))
    );
    assert_eq!(
        codex.launcher.commands()[0].argv,
        ["/opt/codex/bin/codex", "delete", "--force", SESSION]
    );
}

#[cfg(unix)]
#[test]
fn foreign_antigravity_session_stop_and_remove_reach_the_provider() {
    use crate::agy_ops::tests::{rig, ROW, SESSION};

    let (_dir, acting, fake) = control("agy-actions", true);
    let agy = rig(true);
    acting.ops.attach_agy(agy.ops.clone());
    agy.loaded();
    let args = json!({"id": ROW});

    assert_eq!(
        call(&acting, ops::SESSION_STOP, args.clone()),
        Ok(json!({"stopped": true}))
    );
    let state = agy.call(ops::AGY_STATE, args.clone()).unwrap();
    assert_eq!(state["open"], false);
    assert_eq!(
        call(&acting, ops::SESSION_REMOVE, args),
        Ok(json!({"removed": true}))
    );
    assert_eq!(
        fake.commands()[0].argv,
        ["/fake/agy", "conversations", "clean", "--yes", SESSION]
    );
    assert!(agy
        .room
        .named("session.changed")
        .iter()
        .any(|event| event["deleted"] == true));
}

#[cfg(unix)]
#[test]
fn foreign_antigravity_remove_refuses_unknown_and_option_like_ids() {
    use crate::agy_ops::tests::rig;

    let (_dir, acting, fake) = control("agy-invalid-actions", true);
    let agy = rig(true);
    acting.ops.attach_agy(agy.ops.clone());
    for id in [
        "agy:--older-than",
        "agy:11111111-1111-4111-8111-111111111111",
    ] {
        assert_eq!(
            call(&acting, ops::SESSION_REMOVE, json!({"id": id}))
                .unwrap_err()
                .0,
            ErrorCode::BadRequest
        );
    }
    assert!(fake.commands().is_empty());
}

#[test]
fn a_failed_stop_is_failed_with_what_claude_said() {
    let (_d, s, fake) = control("stopfail", true);
    fake.push_output(Ok(LaunchOutput::failed(1, "no such job")));
    assert_eq!(
        call(&s, ops::SESSION_STOP, json!({"id": "job-a"})),
        Err((ErrorCode::Failed, "no such job".into()))
    );
}

#[test]
fn new_session_starts_claude_bg_and_names_the_job() {
    let (_d, s, fake) = control("new", true);
    fake.push_output(Ok(LaunchOutput::ok(
        "backgrounded · 6ce4c19c · api (idle)\n",
    )));
    assert_eq!(
        call(
            &s,
            ops::SESSION_NEW,
            json!({"folder": "/w/api", "flags": ["--model", "claude-opus-5-5"]})
        ),
        Ok(json!({"jobId": "6ce4c19c"}))
    );
    fake.push_output(Ok(LaunchOutput::ok("backgrounded · 1234abcd (idle)\n")));
    assert_eq!(
        call(
            &s,
            ops::SESSION_NEW,
            json!({"folder": "/w/api", "config_dir": "/lanes/b/"})
        ),
        Ok(json!({"jobId": "1234abcd"}))
    );
    assert_eq!(
        fake.commands(),
        [
            main_login(&["claude", "--model", "claude-opus-5-5", "--bg"]).in_dir("/w/api"),
            Command::new(&["claude", "--bg"])
                .in_dir("/w/api")
                .for_config_dir(Some("/lanes/b")),
        ]
    );
}

#[test]
fn new_session_passes_the_chrome_flag_alone_or_after_a_model() {
    let (_d, s, fake) = control("newchrome", true);
    for (flags, job) in [
        (json!(["--chrome"]), "aaaa0001"),
        (json!(["--no-chrome"]), "aaaa0002"),
        (
            json!(["--model", "claude-opus-5-5", "--chrome"]),
            "aaaa0003",
        ),
    ] {
        fake.push_output(Ok(LaunchOutput::ok(&format!(
            "backgrounded · {job} (idle)\n"
        ))));
        assert_eq!(
            call(
                &s,
                ops::SESSION_NEW,
                json!({"folder": "/w/api", "flags": flags})
            ),
            Ok(json!({"jobId": job}))
        );
    }
    assert_eq!(
        fake.commands(),
        [
            main_login(&["claude", "--chrome", "--bg"]).in_dir("/w/api"),
            main_login(&["claude", "--no-chrome", "--bg"]).in_dir("/w/api"),
            main_login(&["claude", "--model", "claude-opus-5-5", "--chrome", "--bg"])
                .in_dir("/w/api"),
        ]
    );
}

fn live(id: &str) -> LiveModel {
    LiveModel {
        id: id.into(),
        ..LiveModel::default()
    }
}

#[test]
fn session_new_takes_a_model_the_live_list_reports() {
    let (_d, s, fake) = control("newlive", true);
    let (_tmp, service) = seeded("newlive-cat", &[live("claude-fable-5-3")], None);
    s.ops.attach_catalog(service);
    fake.push_output(Ok(LaunchOutput::ok(
        "backgrounded · 6ce4c19c · api (idle)\n",
    )));
    assert_eq!(
        call(
            &s,
            ops::SESSION_NEW,
            json!({"folder": "/w/api", "flags": ["--model", "claude-fable-5-3"]})
        ),
        Ok(json!({"jobId": "6ce4c19c"}))
    );
    assert_eq!(
        fake.commands(),
        [main_login(&["claude", "--model", "claude-fable-5-3", "--bg"]).in_dir("/w/api")]
    );
}

#[test]
fn session_new_takes_a_built_in_model_with_a_suffix_or_an_older_one() {
    let (_d, s, fake) = control("newsuffix", true);
    for id in [
        "claude-opus-5-5[1m]",
        "claude-sonnet-5-5-20261101",
        "claude-opus-4-6",
    ] {
        fake.push_output(Ok(LaunchOutput::ok("backgrounded · 6ce4c19c (idle)\n")));
        assert_eq!(
            call(
                &s,
                ops::SESSION_NEW,
                json!({"folder": "/w/api", "flags": ["--model", id]})
            ),
            Ok(json!({"jobId": "6ce4c19c"})),
            "{id}"
        );
    }
}

#[test]
fn session_new_takes_a_family_name_and_leaves_it_to_claude_code() {
    let (_d, s, fake) = control("newfamily", true);
    for name in ["opus", "sonnet", "haiku", "fable"] {
        fake.push_output(Ok(LaunchOutput::ok("backgrounded · 6ce4c19c (idle)\n")));
        let args = json!({"folder": "/w/api", "flags": ["--model", name]});
        assert_eq!(
            call(&s, ops::SESSION_NEW, args),
            Ok(json!({"jobId": "6ce4c19c"})),
            "{name}"
        );
        assert_eq!(
            fake.commands().last(),
            Some(&main_login(&["claude", "--model", name, "--bg"]).in_dir("/w/api"))
        );
    }
}

#[test]
fn session_new_refuses_a_model_only_the_override_names() {
    let (_d, s, fake) = control("newoverride", true);
    let (_tmp, service) = seeded(
        "newoverride-cat",
        &[],
        Some(
            r#"{"claude": {"current": ["claude-evil-1"], "prices": [{"match": "claude-evil-1", "input": 1, "output": 1}]}}"#,
        ),
    );
    s.ops.attach_catalog(service);
    let (code, message) = call(
        &s,
        ops::SESSION_NEW,
        json!({"folder": "/w", "flags": ["--model", "claude-evil-1"]}),
    )
    .unwrap_err();
    assert_eq!(code, ErrorCode::BadRequest);
    assert!(message.contains("claude-opus-5-5"), "{message}");
    assert!(!message.contains("evil"), "{message}");
    let family = json!({"folder": "/w", "flags": ["--model", "evil"]});
    assert_eq!(
        call(&s, ops::SESSION_NEW, family).unwrap_err().0,
        ErrorCode::BadRequest
    );
    assert!(fake.calls().is_empty());
}

#[test]
fn new_session_refuses_a_folder_it_cannot_use() {
    let (_d, s, fake) = control("newbad", true);
    for args in [
        json!({}),
        json!({"folder": ""}),
        json!({"folder": "/w", "flags": "--bg"}),
        json!({"folder": "/w", "config_dir": "/somewhere/else"}),
        json!({"folder": "/w", "flags": ["--dangerously-skip-permissions"]}),
        json!({"folder": "/w", "flags": ["--model", "gpt-6"]}),
        json!({"folder": "/w", "flags": ["--model", "claude"]}),
        json!({"folder": "/w", "flags": ["--model", "opus --dangerously-skip-permissions"]}),
        json!({"folder": "/w", "flags": ["--model"]}),
        json!({"folder": "/w", "flags": ["--model=claude-opus-5-5"]}),
        json!({"folder": "/w", "flags": ["--model", "claude-opus-5-5", "--settings", "/x"]}),
        json!({"folder": "/w", "flags": ["--settings", "/x", "--model", "claude-opus-5-5"]}),
        json!({"folder": "/w", "flags": ["--model", "claude-opus-9-9"]}),
        json!({"folder": "/w", "flags": ["--model", "claude-opus-5-5[1m] --dangerously-skip-permissions"]}),
        json!({"folder": "/w", "flags": ["--model", "claude-opus-5-5[x]\n/permissions"]}),
        json!({"folder": "/w", "flags": ["--chrome", "--no-chrome"]}),
        json!({"folder": "/w", "flags": ["--chrome", "--model", "claude-opus-5-5"]}),
        json!({"folder": "/w", "flags": ["--chrome=1"]}),
        json!({"folder": "/w", "flags": ["--model", "claude-opus-5-5", "--chrome", "--chrome"]}),
    ] {
        assert_eq!(
            call(&s, ops::SESSION_NEW, args.clone()).unwrap_err().0,
            ErrorCode::BadRequest,
            "{args}"
        );
    }
    assert!(fake.calls().is_empty());
    fake.push_output(Ok(LaunchOutput::failed(1, "Workspace not trusted: /w/new")));
    let (c, m) = call(&s, ops::SESSION_NEW, json!({"folder": "/w/new"})).unwrap_err();
    assert_eq!(c, ErrorCode::Failed);
    assert!(m.contains("not trusted"), "{m}");
}

fn refused_new(s: &Setup, fake: &FakeLauncher, folder: &str) {
    fake.push_output(Ok(LaunchOutput::failed(
        1,
        &format!("Workspace not trusted: {folder}"),
    )));
    let (c, _) = call(s, ops::SESSION_NEW, json!({"folder": folder})).unwrap_err();
    assert_eq!(c, ErrorCode::Failed);
}

#[test]
fn trust_plays_the_trust_script_in_a_hidden_pty() {
    let (d, s, fake) = control("trust", true);
    let new = d.0.join("work/new");
    std::fs::create_dir_all(&new).unwrap();
    let folder = new.to_str().unwrap();
    refused_new(&s, &fake, folder);
    assert_eq!(
        call(&s, ops::FOLDER_TRUST, json!({"folder": folder})),
        Ok(json!({"trusted": true}))
    );
    refused_new(&s, &fake, folder);
    assert_eq!(
        call(
            &s,
            ops::FOLDER_TRUST,
            json!({"folder": folder, "config_dir": "/lanes/b"})
        ),
        Ok(json!({"trusted": true}))
    );
    let ptys: Vec<Call> = fake
        .calls()
        .into_iter()
        .filter(|c| matches!(c, Call::Pty(_)))
        .collect();
    assert_eq!(
        ptys,
        [
            Call::Pty(plan_trust_folder(folder, None)),
            Call::Pty(plan_trust_folder(folder, Some("/lanes/b")))
        ]
    );
    refused_new(&s, &fake, folder);
    fake.push_pty(Ok(false));
    let (c, m) = call(&s, ops::FOLDER_TRUST, json!({"folder": folder})).unwrap_err();
    assert_eq!(c, ErrorCode::Failed);
    assert!(m.starts_with("Couldn't trust the folder"), "{m}");
}

#[test]
fn trust_takes_only_a_real_folder_that_session_new_was_just_refused() {
    let (d, s, fake) = control("trustbad", true);
    let home = d.0.clone();
    let work = d.0.join("work/api");
    std::fs::create_dir_all(&work).unwrap();
    let file = d.0.join("work/notes.txt");
    std::fs::write(&file, "x").unwrap();
    let folder = work.to_str().unwrap().to_string();
    let (c, m) = call(&s, ops::FOLDER_TRUST, json!({"folder": folder})).unwrap_err();
    assert_eq!(c, ErrorCode::BadRequest, "{m}");
    let dotted = format!("{}/work/..", home.display());
    for bad in [
        "work/api".to_string(),
        format!("{}/work/missing", home.display()),
        file.to_string_lossy().into_owned(),
        "/".to_string(),
        home.to_string_lossy().into_owned(),
        dotted,
    ] {
        refused_new(&s, &fake, &bad);
        let (c, m) = call(&s, ops::FOLDER_TRUST, json!({"folder": bad})).unwrap_err();
        assert_eq!(c, ErrorCode::BadRequest, "{bad}: {m}");
    }
    let other = d.0.join("work/other");
    std::fs::create_dir_all(&other).unwrap();
    refused_new(&s, &fake, other.to_str().unwrap());
    assert_eq!(
        call(&s, ops::FOLDER_TRUST, json!({"folder": folder}))
            .unwrap_err()
            .0,
        ErrorCode::BadRequest
    );
    refused_new(&s, &fake, &folder);
    s.ops.age_refusals(std::time::Duration::from_secs(11 * 60));
    assert_eq!(
        call(&s, ops::FOLDER_TRUST, json!({"folder": folder}))
            .unwrap_err()
            .0,
        ErrorCode::BadRequest
    );
    assert!(
        !fake.calls().iter().any(|c| matches!(c, Call::Pty(_))),
        "nothing was trusted"
    );
    refused_new(&s, &fake, &folder);
    let spelled = format!("{}/work/../work/api/", home.display());
    assert_eq!(
        call(&s, ops::FOLDER_TRUST, json!({"folder": spelled})),
        Ok(json!({"trusted": true}))
    );
}

#[test]
fn move_stops_then_resumes_in_the_target_folder() {
    let (d, s, fake) = control("move", true);
    fake.push_output(Ok(LaunchOutput::ok("")));
    fake.push_output(Ok(LaunchOutput::ok("backgrounded · 9f8e7d6c (idle)\n")));
    assert_eq!(
        call(
            &s,
            ops::SESSION_MOVE,
            json!({"id": "job-a", "to_config_dir": "/lanes/b"})
        ),
        Ok(json!({"jobId": "9f8e7d6c"}))
    );
    let commands = fake.commands();
    assert_eq!(commands[0], main_login(&["claude", "stop", "abcd1234"]));
    let argv = &commands[1].argv;
    assert_eq!(argv[0], "claude");
    for word in ["--bg", "--resume", SESSION] {
        assert!(argv.iter().any(|a| a == word), "{word}: {argv:?}");
    }
    assert_eq!(
        commands[1].env.get("CLAUDE_CONFIG_DIR"),
        Some(&Some("/lanes/b".into()))
    );
    let main = d.0.join("claude");
    let _ = call(
        &s,
        ops::SESSION_MOVE,
        json!({"id": "job-a", "to_config_dir": main}),
    );
    assert_eq!(fake.commands()[3].env.get("CLAUDE_CONFIG_DIR"), Some(&None));
    assert_eq!(
        call(
            &s,
            ops::SESSION_MOVE,
            json!({"id": "job-a", "to_config_dir": "/tmp/x"})
        )
        .unwrap_err()
        .0,
        ErrorCode::BadRequest
    );
    let (c, m) = call(
        &s,
        ops::SESSION_MOVE,
        json!({"id": "job-idle", "to_config_dir": "/lanes/b"}),
    )
    .unwrap_err();
    assert_eq!(c, ErrorCode::BadRequest);
    assert!(m.contains("transcript"), "{m}");
    assert_eq!(fake.commands().len(), 4);
}

fn control_in(tag: &str, cwd: &str) -> (Dir, Setup, Arc<FakeLauncher>) {
    let (dir, roots) = roots(tag);
    let mut list = sessions();
    list[0]["cwd"] = json!(cwd);
    let fake = Arc::new(FakeLauncher::new());
    let launcher: Arc<dyn Launcher> = fake.clone();
    let s = setup_in(true, PROMPT, list, roots, Some(launcher));
    (dir, s, fake)
}

fn work_folder(tag: &str) -> (Dir, PathBuf, String) {
    let base = std::env::temp_dir().join(format!("nl-ctl-work-{tag}-{}", std::process::id()));
    let folder = base.join("api");
    std::fs::create_dir_all(&folder).unwrap();
    let real = std::fs::canonicalize(&folder).unwrap();
    let parent = real.parent().unwrap().to_path_buf();
    (Dir(base), parent, real.to_string_lossy().into_owned())
}

#[test]
fn move_trusts_the_folder_for_an_account_that_never_did_then_moves() {
    let (_w, _, folder) = work_folder("move-trust");
    let (_d, s, fake) = control_in("move-trust", &folder);
    fake.push_output(Ok(LaunchOutput::ok("")));
    fake.push_output(Ok(LaunchOutput::ok("backgrounded · 9f8e7d6c (idle)\n")));
    assert_eq!(
        call(
            &s,
            ops::SESSION_MOVE,
            json!({"id": "job-a", "to_config_dir": "/lanes/b"})
        ),
        Ok(json!({"jobId": "9f8e7d6c"}))
    );
    assert_eq!(
        fake.calls()[0],
        Call::Pty(plan_trust_folder(&folder, Some("/lanes/b")))
    );
    assert_eq!(
        fake.commands()[0],
        main_login(&["claude", "stop", "abcd1234"])
    );
}

#[test]
fn move_to_an_account_that_trusts_a_parent_folder_asks_nothing() {
    let (_w, parent, folder) = work_folder("move-trusted");
    let (d, s, fake) = control_in("move-trusted", &folder);
    let mut projects = serde_json::Map::new();
    projects.insert(
        parent.to_string_lossy().into_owned(),
        json!({"hasTrustDialogAccepted": true}),
    );
    std::fs::write(
        d.0.join(".claude.json"),
        json!({ "projects": projects }).to_string(),
    )
    .unwrap();
    fake.push_output(Ok(LaunchOutput::ok("")));
    fake.push_output(Ok(LaunchOutput::ok("backgrounded · 9f8e7d6c (idle)\n")));
    let main = d.0.join("claude");
    assert!(call(
        &s,
        ops::SESSION_MOVE,
        json!({"id": "job-a", "to_config_dir": main}),
    )
    .is_ok());
    assert!(
        !fake.calls().iter().any(|c| matches!(c, Call::Pty(_))),
        "the main login trusts it already"
    );
}

#[test]
fn a_refused_trust_stops_nothing() {
    let (_w, _, folder) = work_folder("move-refused");
    let (_d, s, fake) = control_in("move-refused", &folder);
    fake.push_pty(Ok(false));
    assert!(call(
        &s,
        ops::SESSION_MOVE,
        json!({"id": "job-a", "to_config_dir": "/lanes/b"})
    )
    .is_err());
    assert!(fake.commands().is_empty(), "the session keeps running");
}

#[test]
fn a_command_is_typed_like_a_reply_unless_it_opens_a_menu() {
    let (_d, s, fake) = control("cmd", true);
    assert_eq!(
        call(
            &s,
            ops::SESSION_COMMAND,
            json!({"id": "job-a", "command": "/compact"})
        ),
        Ok(json!({"sent": true}))
    );
    assert_eq!(
        *s.writes.lock().unwrap(),
        [
            keys::clear_input(),
            "\x1b[200~/compact\x1b[201~".to_string(),
            "\r".to_string()
        ]
    );
    for command in ["/plugin", "/mcp", "compact", ""] {
        let (c, _) = call(
            &s,
            ops::SESSION_COMMAND,
            json!({"id": "job-a", "command": command}),
        )
        .unwrap_err();
        assert_eq!(c, ErrorCode::BadRequest, "{command}");
    }
    let (_, m) = call(
        &s,
        ops::SESSION_COMMAND,
        json!({"id": "job-a", "command": "/plugin"}),
    )
    .unwrap_err();
    assert!(m.contains("terminal"), "{m}");
    assert_eq!(
        s.attached.lock().unwrap().len(),
        1,
        "only /compact attached"
    );
    assert!(fake.calls().is_empty(), "a command starts no process");
}

#[cfg(unix)]
#[test]
fn a_command_goes_the_way_its_tool_lists_it() {
    use crate::agy_ops::tests::{rig, ROW};

    let (_d, roots) = roots("cmd-tools");
    let mut main_login = sessions();
    main_login[0]["configDir"] = Value::Null;
    let fake = Arc::new(FakeLauncher::new());
    let launcher: Arc<dyn Launcher> = fake.clone();
    let s = setup_in(true, PROMPT, main_login, roots, Some(launcher));
    let agy = rig(true);
    s.ops.attach_agy(agy.ops.clone());
    let run = |id: &str, command: &str| {
        s.ops.call(
            &app(),
            ops::SESSION_COMMAND,
            &json!({"id": id, "command": command}),
        )
    };
    let reason = |id: &str, command: &str| {
        let data = run(id, command).unwrap_err().data.unwrap_or_default();
        data["reason"].as_str().unwrap_or_default().to_string()
    };

    assert_eq!(reason(ROW, "/goal ship it"), "not_loaded");
    let process = agy.loaded();
    assert_eq!(reason(ROW, "/goal ship it"), "not_loaded", "no list yet");
    agy.call(
        ops::AGY_SEND,
        json!({"id": ROW, "text": "Change hello.txt"}),
    )
    .unwrap();
    let asked = agy.wait(notchling_local_api::topics::AGY_PERMISSION_PENDING);
    assert_eq!(reason(ROW, "/nope"), "unknown_command");
    agy.call(
        ops::AGY_PERMISSION,
        json!({"id": ROW, "rpc_id": asked["rpcId"], "option_id": "allow"}),
    )
    .unwrap();
    agy.change("turn_ended");
    run(ROW, "/goal ship it").unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while process.requests("session/prompt").len() < 2 {
        assert!(std::time::Instant::now() < end, "no prompt was sent");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(process.requests("session/prompt")[1]["params"]
        .to_string()
        .contains("/goal ship it"));
    for (id, command, why) in [
        ("codex:abc", "/status", "needs_terminal"),
        ("codex:abc", "/model", "app_action"),
        ("codex:abc", "/nope", "unknown_command"),
    ] {
        assert_eq!(reason(id, command), why, "{id} {command}");
    }
    assert!(s.writes.lock().unwrap().is_empty());
    assert!(fake.calls().is_empty());
    assert!(run("job-a", "/statusline").is_ok(), "typed as before");
    assert!(!s.writes.lock().unwrap().is_empty());
}

#[test]
fn resume_session_starts_claude_bg_resume_in_the_sessions_lane() {
    let (d, s, fake) = control("resume", true);
    let lane = d.0.join("lane-b");
    std::fs::create_dir_all(&lane).unwrap();
    let lane_str = lane.to_string_lossy().into_owned();
    std::fs::write(
        d.0.join("lanes.json"),
        json!([{"name": "b", "path": lane_str, "accountID": "acc-b", "email": "b@example.com"}])
            .to_string(),
    )
    .unwrap();
    {
        let mut list = s.ops.sessions.lock().unwrap();
        list.as_array_mut().unwrap().push(json!({
            "id": "ended-1",
            "name": "billing",
            "project": "api",
            "cwd": "/w/api",
            "group": "completed",
            "label": "Exited",
            "detail": null,
            "sinceMs": 100,
            "target": {"resume": {"session_id": "sess-99", "cwd": "/w/api"}},
            "suggestedReply": null,
            "transcriptPath": null,
            "host": "",
            "headless": false,
            "configDir": lane_str,
            "command": null,
            "resumeSessionId": null,
        }));
    }
    fake.push_output(Ok(LaunchOutput::ok(
        "backgrounded · 77aa11bb · api (idle)\n",
    )));
    assert_eq!(
        s.ops.resume_session(&json!({"id": "ended-1"})).unwrap(),
        json!({"jobId": "77aa11bb"})
    );
    assert_eq!(
        fake.commands(),
        [Command::new(&["claude", "--bg", "--resume", "sess-99"])
            .in_dir("/w/api")
            .for_config_dir(Some(&lane_str))]
    );

    let running = s.ops.resume_session(&json!({"id": "job-a"})).unwrap_err();
    assert_eq!(running.code, ErrorCode::BadRequest);
    assert_eq!(
        running.message, "Notchling can't tell whether this session is still running.",
        "no record of it"
    );
    assert_eq!(fake.calls().len(), 1);
}

fn resume(s: &Setup) -> Result<Value, (ErrorCode, String)> {
    s.ops
        .resume_session(&json!({"id": "job-a"}))
        .map_err(|e| (e.code, e.message))
}

fn job_file(base: &std::path::Path, state: &str) {
    let dir = base.join("jobs/abcd1234");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("state.json"),
        json!({"state": state, "sessionId": SESSION, "cwd": base.join("work")}).to_string(),
    )
    .unwrap();
}

fn process_of_the_job(base: &std::path::Path) {
    let dir = base.join("sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let pid = std::process::id();
    std::fs::write(
        dir.join(format!("{pid}.json")),
        json!({"pid": pid, "jobId": "abcd1234", "sessionId": SESSION}).to_string(),
    )
    .unwrap();
}

#[test]
fn resume_restarts_a_background_job_that_has_ended() {
    for state in ["stopped", "done"] {
        let (d, s, fake) = control(&format!("resume-{state}"), true);
        job_file(&d.0.join("claude"), state);
        assert_eq!(resume(&s), Ok(json!({"jobId": "abcd1234"})), "{state}");
        assert_eq!(
            fake.commands(),
            [main_login(&["claude", "respawn", "abcd1234"])],
            "{state}"
        );
    }
}

#[test]
fn resume_restarts_an_ended_job_in_its_lane() {
    let (d, s, fake) = control("resume-ended-lane", true);
    let lane = d.0.join("lane-b");
    std::fs::create_dir_all(&lane).unwrap();
    let lane_str = lane.to_string_lossy().into_owned();
    std::fs::write(
        d.0.join("lanes.json"),
        json!([{"name": "b", "path": lane_str, "accountID": "acc-b", "email": "b@example.com"}])
            .to_string(),
    )
    .unwrap();
    job_file(&lane, "done");
    assert_eq!(
        s.ops.resume_session(&json!({"id": "job-a"})).unwrap(),
        json!({"jobId": "abcd1234"})
    );
    assert_eq!(
        fake.commands(),
        [Command::new(&["claude", "respawn", "abcd1234"]).for_config_dir(Some(&lane_str))]
    );
}

#[test]
fn resume_leaves_a_job_that_runs_alone() {
    for state in ["working", "done", "stopped"] {
        let (d, s, fake) = control(&format!("resume-runs-{state}"), true);
        let claude = d.0.join("claude");
        job_file(&claude, state);
        process_of_the_job(&claude);
        assert_eq!(
            resume(&s),
            Err((
                ErrorCode::BadRequest,
                "That session is still running.".to_string()
            )),
            "{state}"
        );
        assert!(fake.calls().is_empty(), "{state}");
    }
}

#[test]
fn a_refused_restart_answers_with_claude_codes_reason_masked() {
    let (d, s, fake) = control("resume-refused", true);
    job_file(&d.0.join("claude"), "stopped");
    fake.push_output(Ok(LaunchOutput {
        code: 1,
        output: String::new(),
        stderr: "No conversation for mia@example.com in /Users/mia/work/app".into(),
    }));
    assert_eq!(
        resume(&s),
        Err((
            ErrorCode::Failed,
            "No conversation for m***@e***.com in …".to_string()
        ))
    );
    assert_eq!(fake.calls().len(), 1);
}

#[path = "resume_tests.rs"]
mod resuming;

#[path = "resume_wake_tests.rs"]
mod resume_and_wake;
