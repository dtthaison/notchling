use super::*;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::{FakeRun, FakeSpawner};

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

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

fn args(list: &[&str]) -> Vec<String> {
    strings(list)
}

#[test]
fn the_command_line_takes_endpoint_model_write_folder_and_timeout() {
    let cwd = Path::new("/work");
    let agent = parse(
        &args(&[
            "--endpoint",
            "Local",
            "--model",
            "qwen3",
            "--write",
            "--folder",
            "sub",
            "--timeout",
            "90",
            "--json",
            "--",
            "fix",
            "the",
            "bug",
        ]),
        cwd,
    )
    .expect("parses");
    assert_eq!(agent.endpoint, "Local");
    assert!(agent.json);
    assert_eq!(agent.job.model.as_deref(), Some("qwen3"));
    assert!(agent.job.write);
    assert_eq!(agent.job.folder, cwd.join("sub").to_string_lossy());
    assert_eq!(agent.job.timeout, Duration::from_secs(90));
    assert_eq!(agent.job.prompt, "fix the bug");

    let plain =
        parse(&args(&["--endpoint", "l", "--model", "m", "--", "-x"]), cwd).expect("parses");
    assert!(!plain.job.write);
    assert_eq!(plain.job.folder, cwd.to_string_lossy());
    assert_eq!(plain.job.prompt, "-x");
    assert_eq!(plain.job.timeout, Duration::from_secs(DEFAULT_TIMEOUT_SECS));
}

#[test]
fn the_command_line_needs_an_endpoint_a_model_and_a_prompt() {
    let cwd = Path::new("/work");
    assert!(parse(&args(&["--model", "m", "--", "x"]), cwd).is_err());
    assert!(parse(&args(&["--endpoint", "e", "--", "x"]), cwd).is_err());
    assert!(parse(&args(&["--endpoint", "e", "--model", "m"]), cwd).is_err());
    assert!(parse(&args(&["--endpoint", "--model", "m", "--", "x"]), cwd).is_err());
    assert!(parse(
        &args(&[
            "--endpoint",
            "e",
            "--model",
            "m",
            "--timeout",
            "0",
            "--",
            "x"
        ]),
        cwd
    )
    .is_err());
    assert!(parse(
        &args(&[
            "--endpoint",
            "e",
            "--model",
            "m",
            "--account",
            "a",
            "--",
            "x"
        ]),
        cwd
    )
    .is_err());
}

#[test]
fn a_read_only_job_runs_the_agent_headless_in_plan_mode() {
    let job = parse(
        &args(&[
            "--endpoint",
            "local",
            "--model",
            "qwen3",
            "--timeout",
            "60",
            "--",
            "look",
        ]),
        Path::new("/work"),
    )
    .expect("parses")
    .job;
    assert_eq!(
        arguments("local", &job),
        strings(&[
            "agent",
            "/work",
            "-p",
            "look",
            "--endpoint",
            "local",
            "--model",
            "qwen3",
            "--mode",
            "plan",
            "--fail-on-deny",
            "--output-format",
            "json",
            "--timeout",
            "60",
        ])
    );
}

#[test]
fn a_write_job_runs_in_edits_mode() {
    let job = parse(
        &args(&[
            "--endpoint",
            "local",
            "--model",
            "qwen3",
            "--write",
            "--effort",
            "high",
            "--",
            "fix",
        ]),
        Path::new("/work"),
    )
    .expect("parses")
    .job;
    let argv = arguments("local", &job);
    assert!(argv.windows(2).any(|w| w == ["--mode", "edits"]));
    assert!(argv.windows(2).any(|w| w == ["--effort", "high"]));
    assert!(argv.contains(&"--fail-on-deny".to_string()));
}

#[test]
fn the_launch_runs_notchling_in_the_folder() {
    let rig = rig(AcpFake::new());
    let job = parse(
        &args(&["--endpoint", "local", "--model", "m", "--", "x"]),
        &rig.folder,
    )
    .expect("parses")
    .job;
    let target = AgentCli {
        endpoint: "local".into(),
    };
    let spec = target.launch(&job, &rig.deps).expect("launch");
    assert_eq!(spec.program, PathBuf::from("/fake/notchling"));
    assert_eq!(spec.cwd, job.folder);
    assert_eq!(spec.args, arguments("local", &job));
    assert!(spec
        .env
        .contains(&(DEPTH_VARIABLE.to_string(), Some("1".to_string()))));
}

#[test]
fn a_job_without_tools_says_so_on_the_command_line() {
    let mut rig = rig(AcpFake::new());
    let job = parse(
        &args(&["--endpoint", "local", "--model", "m", "--", "x"]),
        &rig.folder,
    )
    .expect("parses")
    .job;
    let target = AgentCli {
        endpoint: "local".into(),
    };
    let flags = ["--tools", "off", "--no-mcp"].map(String::from);
    let with_tools = target.launch(&job, &rig.deps).expect("launch").args;
    assert!(!with_tools.contains(&flags[0]), "{with_tools:?}");
    rig.deps.tools_off = true;
    let without = target.launch(&job, &rig.deps).expect("launch").args;
    assert!(without.windows(3).any(|w| w == flags), "{without:?}");
    assert!(target.keeps_tools_off());
}

#[test]
fn an_unknown_endpoint_is_refused_before_anything_runs() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let target = AgentCli {
        endpoint: "other".into(),
    };
    assert!(matches!(
        target.availability(&rig.deps),
        Availability::NoEndpoint(_)
    ));
    assert_eq!(
        AgentCli {
            endpoint: " LOCAL ".into()
        }
        .availability(&rig.deps),
        Availability::Ready
    );

    let spawner = FakeSpawner::new();
    let folder = rig.folder.to_string_lossy().into_owned();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = command(
        &args(&[
            "--endpoint",
            "other",
            "--model",
            "m",
            "--folder",
            &folder,
            "--json",
            "--",
            "x",
        ]),
        &rig.folder,
        &rig.deps,
        &spawner,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 1);
    assert!(spawner.specs().is_empty());
    let v: Value = serde_json::from_slice(&out).expect("json");
    assert_eq!(v["ok"], false);
    assert_eq!(v["code"], "no_endpoint");
    assert_eq!(v["tool"], "agent");
}

#[test]
fn no_endpoint_list_means_no_endpoint() {
    let rig = rig(AcpFake::new());
    assert!(!endpoint_known(
        endpoints_file(&rig.deps).as_deref(),
        "local"
    ));
    assert!(endpoint_names(&rig.root.join("missing.json")).is_empty());
}

#[test]
fn the_reply_comes_back_like_the_other_tools() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let spawner = FakeSpawner::new();
    spawner.push(FakeRun::ok(&[
        r#"{"session":"ag-1","text":"Fixed it.","turns":3,"usage":{"input":100,"cached":0,"output":20,"reasoning":0},"cost":0.25,"stop":"done","toolsOff":false,"denied":0,"denials":[]}"#,
    ]));
    let folder = rig.folder.to_string_lossy().into_owned();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = command(
        &args(&[
            "--endpoint",
            "local",
            "--model",
            "m",
            "--write",
            "--folder",
            &folder,
            "--",
            "fix",
        ]),
        &rig.folder,
        &rig.deps,
        &spawner,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0);
    let text = String::from_utf8(out).expect("utf8");
    assert!(
        text.starts_with("Notchling Agent (local, m): done in "),
        "{text}"
    );
    assert!(text.contains(", 120 tokens"));
    assert!(text.contains("Session: ag-1"));
    assert!(text.trim_end().ends_with("Fixed it."));
    let spec = spawner.specs().remove(0);
    assert!(spec.args.windows(2).any(|w| w == ["--mode", "edits"]));
}

#[test]
fn a_denial_fails_the_job_and_names_what_was_refused() {
    let reply = reply_of(
        r#"{"session":"s","text":"","usage":{"input":1,"output":1},"denied":1,"denials":[{"tool":"bash","command":"rm -rf x"}]}"#,
    );
    assert_eq!(reply.denied, vec!["rm -rf x".to_string()]);
    assert!(reply
        .error
        .as_deref()
        .is_some_and(|e| e.contains("rm -rf x")));

    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let spawner = FakeSpawner::new();
    spawner.push(
        FakeRun::ok(&[r#"{"session":"s","text":"","denied":1,"denials":["Bash(rm)"]}"#]).exiting(5),
    );
    let agent = parse(
        &args(&["--endpoint", "local", "--model", "m", "--", "x"]),
        &rig.folder,
    )
    .expect("parses");
    let ran = execute(&agent, &rig.deps, &spawner);
    assert_eq!(ran.exit_code(), 1);
    assert_eq!(ran.code.as_deref(), Some("denied"));
    let v: Value = serde_json::from_str(&to_json(&ran)).expect("json");
    assert_eq!(v["denied"], json!(["Bash(rm)"]));
}

#[test]
fn a_run_with_no_result_says_why() {
    assert!(reply_of("not json").error.is_some());
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let spawner = FakeSpawner::new();
    spawner.push(
        FakeRun::ok(&[])
            .stderr("error: the endpoint refused the key")
            .exiting(1),
    );
    let agent = parse(
        &args(&["--endpoint", "local", "--model", "m", "--", "x"]),
        &rig.folder,
    )
    .expect("parses");
    let ran = execute(&agent, &rig.deps, &spawner);
    assert_eq!(ran.exit_code(), 1);
    assert_eq!(
        ran.reply.error.as_deref(),
        Some("error: the endpoint refused the key")
    );
}

#[test]
fn output_over_the_cap_keeps_the_final_result_line() {
    let mut small = String::from("aaaa\nbbbb\ncccc\n");
    keep_tail(&mut small, 10);
    assert_eq!(small, "cccc\n");

    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let noise = "x".repeat(1024 * 1024);
    let result = r#"{"session":"big","text":"kept","usage":{"input":1,"output":1}}"#;
    let mut lines: Vec<&str> = vec![noise.as_str(); MAX_OUTPUT_BYTES / noise.len() + 2];
    lines.push(result);
    let spawner = FakeSpawner::new();
    spawner.push(FakeRun::ok(&lines));
    let agent = parse(
        &args(&["--endpoint", "local", "--model", "m", "--", "x"]),
        &rig.folder,
    )
    .expect("parses");
    let ran = execute(&agent, &rig.deps, &spawner);
    assert_eq!(ran.reply.error, None);
    assert_eq!(ran.reply.session.as_deref(), Some("big"));
    assert_eq!(ran.reply.text, "kept");
    assert_eq!(ran.exit_code(), 0);
}

#[test]
fn the_watcher_kills_the_agent_at_the_callers_timeout() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    let spawner = FakeSpawner::new();
    spawner.push(FakeRun::held(&[]));
    let agent = parse(
        &args(&[
            "--endpoint",
            "local",
            "--model",
            "m",
            "--timeout",
            "1",
            "--",
            "x",
        ]),
        &rig.folder,
    )
    .expect("parses");
    let started = std::time::Instant::now();
    let ran = execute(&agent, &rig.deps, &spawner);
    let took = started.elapsed();
    assert!(ran.timed_out);
    assert_eq!(ran.exit_code(), 124);
    assert_eq!(spawner.processes()[0].kills(), 1);
    assert!(took >= Duration::from_secs(1), "{took:?}");
    assert!(took < Duration::from_secs(10), "{took:?}");
    let spec = spawner.specs().remove(0);
    assert!(spec.args.windows(2).any(|w| w == ["--timeout", "1"]));
}

#[test]
fn a_stop_kills_the_agent_without_calling_it_a_timeout() {
    let rig = rig(AcpFake::new());
    saved(&rig, &["local"]);
    rig.deps.stop.store(true, Ordering::SeqCst);
    let spawner = FakeSpawner::new();
    spawner.push(FakeRun::held(&[]));
    let agent = parse(
        &args(&["--endpoint", "local", "--model", "m", "--", "x"]),
        &rig.folder,
    )
    .expect("parses");
    let ran = execute(&agent, &rig.deps, &spawner);
    assert!(!ran.timed_out);
    assert_eq!(spawner.processes()[0].kills(), 1);
    assert_eq!(ran.exit_code(), 1);
    assert!(ran.reply.error.is_some());
}

#[test]
fn a_pretty_printed_result_is_read_whole() {
    let reply = reply_of("{\n  \"session\": \"p\",\n  \"text\": \"hi\"\n}\n");
    assert_eq!(reply.session.as_deref(), Some("p"));
    assert_eq!(reply.text, "hi");
    assert_eq!(reply.error, None);
}
