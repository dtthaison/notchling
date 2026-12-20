#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::cli::{self, Deps};
use notchling_agent::permission::{Answer, Mode, Permissions, Prompter};
use notchling_agent::run::{Config, Event, Outcome, Session, Stop};
use notchling_agent::secrets::{MapEnv, Masker};
use notchling_agent::tools::Registry;
use notchling_agent::transcript::{self, Line, Meta, Writer};
use notchling_engine::providers::http_stream::ScriptedStream;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Fixed {
    answers: Mutex<Vec<Answer>>,
}

impl Prompter for Fixed {
    fn confirm(&self, _tool: &str, _detail: &str) -> Answer {
        let mut a = self.answers.lock().unwrap();
        if a.is_empty() {
            Answer::No
        } else {
            a.remove(0)
        }
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        Some("blue".into())
    }
}

fn config() -> Config {
    Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 12,
        max_budget_tokens: None,
        tools: ToolsMode::Native,
        window: 32768,
        source: "oneshot".into(),
        context: String::new(),
    }
}

fn meta(cwd: &Path) -> Meta {
    Meta {
        id: "s1".into(),
        cwd: cwd.display().to_string(),
        endpoint: "e".into(),
        host: String::new(),
        api: "openai".into(),
        model: "qwen".into(),
        mode: "ask".into(),
        network: false,
        sandbox: "none".into(),
        tool_calls: "native".into(),
        profile: "full".into(),
        parent: None,
        agent: "0".into(),
        instructions: Vec::new(),
    }
}

struct Run {
    out: Outcome,
    seen: Vec<String>,
    lines: Vec<Line>,
    folder: PathBuf,
    home: Temp,
    _folder: Temp,
    transcript: PathBuf,
}

fn drive(
    f: &Arc<ScriptedStream>,
    mode: Mode,
    answers: Option<Vec<Answer>>,
    setup: &dyn Fn(&Path),
) -> Run {
    let folder_guard = temp("tools-folder");
    let folder = folder_guard.canonicalize().unwrap();
    setup(&folder);
    let home = temp("tools-home");
    let writer = Writer::create(&home, meta(&folder), 1_796_380_800_000, Masker::none()).unwrap();
    let transcript = writer.path().to_path_buf();
    let registry = Registry::standard();
    let provider: &'static _ = Box::leak(Box::new(keyless(f)));
    let permissions = match answers {
        Some(a) => Permissions::new(
            mode,
            Some(Arc::new(Fixed {
                answers: Mutex::new(a),
            })),
        ),
        None => Permissions::headless(mode),
    };
    let mut session = Session::new(
        provider,
        &registry,
        config(),
        folder.clone(),
        Some(writer),
        Masker::none(),
    )
    .with_permissions(permissions)
    .with_id("s1");
    let mut seen = Vec::new();
    let out = session.run("work", &cancel(), &mut |e| match e {
        Event::ToolUse { name, .. } => seen.push(format!("use:{name}")),
        Event::ToolResult { content, error, .. } => seen.push(format!(
            "result:{error}:{}",
            content.lines().next().unwrap_or("")
        )),
        _ => {}
    });
    let lines = transcript::read(&transcript)
        .unwrap()
        .into_iter()
        .map(|r| r.line)
        .collect();
    Run {
        out,
        seen,
        lines,
        folder,
        home,
        _folder: folder_guard,
        transcript,
    }
}

fn call(f: &Arc<ScriptedStream>, id: &str, name: &str, args: Value) {
    f.push(Ok(tool_answer(id, name, &args.to_string())));
}

fn permissions(r: &Run) -> Vec<(String, String, String)> {
    r.lines
        .iter()
        .filter_map(|l| match l {
            Line::Permission {
                tool, state, by, ..
            } => Some((tool.clone(), state.clone(), by.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn headless_ask_mode_reads_then_soft_denies_a_write_and_goes_on() {
    let f = fake();
    call(
        &f,
        "c1",
        "Read",
        json!({"file_path": "a.txt", "offset": null, "limit": null}),
    );
    call(
        &f,
        "c2",
        "Write",
        json!({"file_path": "b.txt", "content": "new"}),
    );
    call(
        &f,
        "c3",
        "Bash",
        json!({"command": "touch c.txt", "timeout": null, "description": null}),
    );
    f.push(Ok(text_answer("Could not write; here is what I found.")));
    let r = drive(&f, Mode::Ask, None, &|d| {
        std::fs::write(d.join("a.txt"), "hello\n").unwrap()
    });
    assert_eq!(r.out.stop, Stop::Done);
    assert_eq!(r.out.text, "Could not write; here is what I found.");
    assert_eq!(r.out.denied, 2);
    assert_eq!(r.out.denials.len(), 2);
    assert!(r.out.denials[0].starts_with("Write: "));
    assert!(!r.folder.join("b.txt").exists() && !r.folder.join("c.txt").exists());
    assert_eq!(
        r.seen,
        [
            "use:Read",
            "result:false:     1\thello",
            "use:Write",
            "result:true:Write needs the user's approval and this run has no one to ask (-p). Skipped; go on without it.",
            "use:Bash",
            "result:true:Bash needs the user's approval and this run has no one to ask (-p). Skipped; go on without it.",
        ]
    );
    assert_eq!(
        permissions(&r),
        [
            ("Write".to_string(), "deny".to_string(), "mode".to_string()),
            ("Bash".to_string(), "deny".to_string(), "mode".to_string())
        ]
    );
}

#[test]
fn plan_mode_refuses_edits_and_says_why() {
    let f = fake();
    call(
        &f,
        "c1",
        "Write",
        json!({"file_path": "b.txt", "content": "x"}),
    );
    f.push(Ok(text_answer("Plan only.")));
    let r = drive(&f, Mode::Plan, Some(vec![Answer::Yes]), &|_| {});
    assert_eq!(r.out.denied, 1);
    assert!(!r.folder.join("b.txt").exists());
    assert!(r.seen[1].contains("Plan mode: Write isn't allowed"));
    assert_eq!(
        permissions(&r),
        [("Write".to_string(), "deny".to_string(), "mode".to_string())]
    );
}

#[test]
fn a_terminal_session_asks_and_the_edit_goes_through_once_read() {
    let f = fake();
    call(
        &f,
        "c1",
        "Edit",
        json!({"file_path": "a.txt", "old_string": "hello", "new_string": "bye", "replace_all": null}),
    );
    call(
        &f,
        "c2",
        "Read",
        json!({"file_path": "a.txt", "offset": null, "limit": null}),
    );
    call(
        &f,
        "c3",
        "Edit",
        json!({"file_path": "a.txt", "old_string": "hello", "new_string": "bye", "replace_all": null}),
    );
    call(
        &f,
        "c4",
        "Bash",
        json!({"command": "echo hi", "timeout": 10000, "description": null}),
    );
    call(
        &f,
        "c5",
        "Ask",
        json!({"question": "Colour?", "options": ["red", "blue"]}),
    );
    f.push(Ok(text_answer("done")));
    let r = drive(
        &f,
        Mode::Ask,
        Some(vec![Answer::Yes, Answer::Yes, Answer::No]),
        &|d| std::fs::write(d.join("a.txt"), "hello\n").unwrap(),
    );
    assert_eq!(r.out.stop, Stop::Done);
    assert_eq!(
        std::fs::read_to_string(r.folder.join("a.txt")).unwrap(),
        "bye\n"
    );
    assert_eq!(r.out.denied, 1);
    assert!(r.seen[1].starts_with("result:true:") && r.seen[1].contains("Read it first"));
    assert!(r.seen[5].starts_with("result:false:Edited "));
    assert!(r.seen[7].contains("The user denied this."));
    assert_eq!(r.seen[9], "result:false:The user answered: blue");
    let states: Vec<String> = permissions(&r)
        .into_iter()
        .map(|(t, s, b)| format!("{t}:{s}:{b}"))
        .collect();
    assert_eq!(
        states,
        [
            "Edit:waiting:terminal",
            "Edit:allow:terminal",
            "Edit:waiting:terminal",
            "Edit:allow:terminal",
            "Bash:waiting:terminal",
            "Bash:deny:terminal",
        ]
    );
}

#[test]
fn outside_read_and_glob_calls_require_approval() {
    let f = fake();
    call(
        &f,
        "c1",
        "Read",
        json!({"file_path": "/etc/hosts", "offset": null, "limit": null}),
    );
    call(&f, "c2", "Glob", json!({"pattern": "*", "path": "/etc"}));
    f.push(Ok(text_answer("no")));
    let r = drive(&f, Mode::Ask, None, &|d| {
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hosts", d.join("link")).unwrap();
        let _ = d;
    });
    assert!(r.seen[1].contains("needs the user's approval"));
    assert!(r.seen[3].contains("needs the user's approval"));
    let f = fake();
    call(
        &f,
        "c1",
        "Read",
        json!({"file_path": "link", "offset": null, "limit": null}),
    );
    f.push(Ok(text_answer("no")));
    let r2 = drive(&f, Mode::Ask, None, &|d| {
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hosts", d.join("link")).unwrap();
        let _ = d;
    });
    assert!(
        r2.seen[1].contains("needs the user's approval"),
        "{:?}",
        r2.seen
    );
}

#[test]
fn long_output_is_cut_spilled_and_the_spill_can_be_read_back() {
    let f = fake();
    call(
        &f,
        "c1",
        "Bash",
        json!({"command": "seq 1 6000", "timeout": 20000, "description": null}),
    );
    f.push(Ok(text_answer("ok")));
    let r = drive(&f, Mode::Ask, Some(vec![Answer::Yes]), &|_| {});
    let result = r
        .lines
        .iter()
        .find_map(|l| match l {
            Line::ToolResult {
                cut,
                spill,
                content,
                ..
            } => Some((*cut, spill.clone(), content.clone())),
            _ => None,
        })
        .unwrap();
    assert_eq!(result.0, Some(true));
    let spill = result.1.unwrap();
    assert!(spill.starts_with(r.transcript.with_extension("").to_str().unwrap()));
    let full = std::fs::read_to_string(&spill).unwrap();
    assert_eq!(full.lines().count(), 6000);
    let shown = format!("{:?}", result.2);
    assert!(shown.contains("bytes cut here") && shown.contains(&spill));
    assert!(r.home.join("sessions").exists());
}

#[test]
fn the_spill_is_inside_what_the_same_session_may_read() {
    let f = fake();
    call(
        &f,
        "c1",
        "Bash",
        json!({"command": "seq 1 6000", "timeout": 20000, "description": null}),
    );
    f.push(Ok(text_answer("ok")));
    let folder_guard = temp("spill-folder");
    let folder = folder_guard.canonicalize().unwrap();
    let home = temp("spill-home");
    let writer = Writer::create(&home, meta(&folder), 1_796_380_800_000, Masker::none()).unwrap();
    let path = writer.path().to_path_buf();
    let registry = Registry::standard();
    let provider: &'static _ = Box::leak(Box::new(keyless(&f)));
    let mut session = Session::new(
        provider,
        &registry,
        config(),
        folder,
        Some(writer),
        Masker::none(),
    )
    .with_permissions(Permissions::new(
        Mode::Ask,
        Some(Arc::new(Fixed {
            answers: Mutex::new(vec![Answer::Yes]),
        })),
    ))
    .with_id("s1");
    session.run("go", &cancel(), &mut |_| {});
    let spill = path.with_extension("").join("spill/1-c1.txt");
    assert!(spill.exists());
    call(
        &f,
        "c2",
        "Read",
        json!({"file_path": spill.display().to_string(), "offset": 5990, "limit": 2}),
    );
    f.push(Ok(text_answer("read")));
    let mut seen = Vec::new();
    session.run("next", &cancel(), &mut |e| {
        if let Event::ToolResult { content, error, .. } = e {
            seen.push((content.to_string(), error));
        }
    });
    assert_eq!(
        seen[0],
        (
            "  5990\t5990\n  5991\t5991\n[lines 5990-5991 of 6000; read on with offset 5992]"
                .to_string(),
            false
        )
    );
}

fn deps(fake: &Arc<ScriptedStream>, home: &Path) -> Deps {
    Deps {
        env: Box::new(MapEnv::default()),
        http: fake.clone(),
        cancel: cancel(),
        default_home: home.to_path_buf(),
        retry: Some(vec![Duration::ZERO]),
        interactive: false,
        vault: None,
        terminal: None,
    }
}

fn cli_run(f: &Arc<ScriptedStream>, extra: &[&str]) -> (i32, String, String, Temp) {
    let folder = temp("cli-tools-folder");
    let home = temp("cli-tools-home");
    let mut args: Vec<String> = vec![
        folder.display().to_string(),
        "-p".into(),
        "work".into(),
        "--base-url".into(),
        "http://127.0.0.1:8000/v1".into(),
        "--allow-http".into(),
        "--model".into(),
        "qwen".into(),
        "--tools".into(),
        "native".into(),
        "--tools".into(),
        "full".into(),
    ];
    args.extend(extra.iter().map(|s| s.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut d = deps(f, &home);
    let code = cli::run(&args, &mut d, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
        folder,
    )
}

#[test]
fn the_command_line_soft_denies_reports_it_and_fail_on_deny_exits_5() {
    let f = fake();
    call(
        &f,
        "c1",
        "Write",
        json!({"file_path": "b.txt", "content": "x"}),
    );
    f.push(Ok(text_answer("fine")));
    let (code, out, _, folder) = cli_run(&f, &["--json"]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["denied"], 1);
    assert!(v["denials"][0].as_str().unwrap().starts_with("Write: "));
    assert!(!folder.join("b.txt").exists());

    let f = fake();
    call(
        &f,
        "c1",
        "Write",
        json!({"file_path": "b.txt", "content": "x"}),
    );
    f.push(Ok(text_answer("fine")));
    let (code, _, _, _) = cli_run(&f, &["--fail-on-deny"]);
    assert_eq!(code, cli::DENIED);
}

#[test]
fn webfetch_is_soft_denied_in_headless_plan_and_ask() {
    for mode in ["plan", "ask"] {
        let f = fake();
        call(&f, "fetch", "WebFetch", json!({"url": "http://127.0.0.1/"}));
        f.push(Ok(text_answer("Continuing without the page.")));
        let (code, out, _, _) = cli_run(&f, &["--mode", mode, "--json"]);
        assert_eq!(code, 0);
        let result: Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(result["denied"], 1);
        let denial = result["denials"][0].as_str().unwrap();
        assert!(denial.starts_with("WebFetch: ") && denial.contains("no one to ask (-p)"));
    }
}

#[test]
fn webfetch_follows_the_allow_and_deny_rules_in_headless_runs() {
    let f = fake();
    call(&f, "fetch", "WebFetch", json!({"url": "http://127.0.0.1/"}));
    f.push(Ok(text_answer("Done.")));
    let (code, out, _, _) = cli_run(&f, &["--allow", "WebFetch(domain:127.0.0.1)", "--json"]);
    assert_eq!(code, 0);
    let result: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(result["denied"], 0);

    let f = fake();
    call(&f, "fetch", "WebFetch", json!({"url": "http://127.0.0.1/"}));
    f.push(Ok(text_answer("Done.")));
    let (code, out, _, _) = cli_run(&f, &["--deny", "WebFetch(domain:127.0.0.1)", "--json"]);
    assert_eq!(code, 0);
    let result: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(result["denied"], 1);
    assert!(result["denials"][0]
        .as_str()
        .unwrap()
        .contains("A rule denies this: WebFetch(domain:127.0.0.1)"));
}

#[test]
fn the_small_profile_leaves_webfetch_out_and_refuses_a_call_to_it() {
    let f = fake();
    call(&f, "fetch", "WebFetch", json!({"url": "http://127.0.0.1/"}));
    f.push(Ok(text_answer("Done.")));
    let (code, out, _, _) = cli_run(&f, &["--tools", "small", "--json"]);
    assert_eq!(code, 0);
    let result: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(result["denied"], 0);
    let requests = f.requests();
    let first: Value = serde_json::from_slice(requests[0].body.as_ref().unwrap()).unwrap();
    let names: Vec<&str> = first["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Read", "Edit", "Bash", "Glob"]);
    let second: Value = serde_json::from_slice(requests[1].body.as_ref().unwrap()).unwrap();
    let results = serde_json::to_string(&second["messages"]).unwrap();
    assert!(
        results.contains("There is no tool named WebFetch."),
        "{results}"
    );
}

#[test]
fn the_mode_flag_checks_full_safety_and_plan_stops_writes() {
    let f = fake();
    let (code, _, err, _) = cli_run(&f, &["--mode", "full", "--no-sandbox"]);
    assert_eq!(code, cli::BAD_REQUEST);
    assert!(err.contains("Full mode needs a working sandbox"), "{err}");
    let (code, _, err, _) = cli_run(&f, &["--mode", "wild"]);
    assert_eq!(code, cli::BAD_REQUEST);
    assert!(err.contains("plan, ask, edits, full or auto"), "{err}");
    let f = fake();
    call(
        &f,
        "c1",
        "Write",
        json!({"file_path": "b.txt", "content": "x"}),
    );
    f.push(Ok(text_answer("planned")));
    let (code, out, _, folder) = cli_run(&f, &["--mode", "plan"]);
    assert_eq!(code, 0);
    assert_eq!(out, "planned\n");
    assert!(!folder.join("b.txt").exists());
}

#[test]
fn the_registry_has_the_claude_code_names_with_strict_schemas() {
    let specs = Registry::standard().specs();
    let names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Read",
            "Write",
            "Edit",
            "Glob",
            "Grep",
            "Bash",
            "WebFetch",
            "TodoWrite",
            "Ask",
            "Skill"
        ]
    );
    for s in &specs {
        assert_eq!(s.parameters["additionalProperties"], false, "{}", s.name);
        let required: Vec<&str> = s.parameters["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let props = s.parameters["properties"].as_object().unwrap();
        assert_eq!(required.len(), props.len(), "{}", s.name);
    }
}
