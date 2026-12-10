use super::*;
use crate::checks::config::{ResolvedSet, Step};
use std::collections::BTreeMap;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-run-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project")).ok();
    std::fs::create_dir_all(dir.join("tmp")).ok();
    dir
}

fn set(steps: &[(&str, &[&str], Option<u64>)], budget: u64, network: bool) -> ResolvedSet {
    ResolvedSet {
        name: "fast".to_string(),
        budget_seconds: budget,
        steps: steps
            .iter()
            .map(|(id, run, t)| Step {
                id: id.to_string(),
                run: run.iter().map(|a| a.to_string()).collect(),
                layer: None,
                timeout_seconds: *t,
            })
            .collect(),
        env_pass: vec!["PATH".to_string()],
        network,
        writes: Vec::new(),
        scripts: BTreeMap::new(),
    }
}

fn plan(dir: &Path, sandbox: bool) -> RunPlan {
    RunPlan {
        project: dir.join("project"),
        temp: dir.join("tmp"),
        home: None,
        sandbox,
    }
}

fn path_only(name: &str) -> Option<String> {
    (name == "PATH").then(|| "/usr/bin:/bin".to_string())
}

#[cfg(unix)]
#[test]
fn pass_fail_and_output_are_reported() {
    let dir = temp("basic");
    let s = set(
        &[
            ("ok", &["/bin/echo", "hello"], None),
            ("bad", &["/bin/sh", "/dev/null", "x"], None),
            ("no", &["/usr/bin/false"], None),
        ],
        20,
        false,
    );
    let result = run_set(&s, &plan(&dir, false), &path_only);
    assert_eq!(result.steps[0].verdict, Verdict::Pass);
    assert_eq!(result.steps[0].output.trim(), "hello");
    assert_eq!(result.steps[2].verdict, Verdict::Fail);
    assert_eq!(result.verdict, Verdict::Fail);
}

#[cfg(unix)]
#[test]
fn the_environment_is_scrubbed_to_the_passed_names() {
    let dir = temp("env");
    std::env::set_var("NL_CHECKS_SECRET_PROBE", "leak");
    let s = set(&[("env", &["/usr/bin/env"], None)], 20, false);
    let result = run_set(&s, &plan(&dir, false), &|n| std::env::var(n).ok());
    let out = &result.steps[0].output;
    assert!(!out.contains("NL_CHECKS_SECRET_PROBE"));
    assert!(out.contains("PATH="));
    assert!(out.contains("TMPDIR="));
}

#[cfg(unix)]
#[test]
fn a_hung_child_and_its_group_are_killed_at_the_timeout() {
    let dir = temp("hang");
    let s = set(
        &[
            ("hang", &["/bin/sleep", "30"], Some(1)),
            ("after", &["/bin/echo", "x"], None),
        ],
        20,
        false,
    );
    let started = Instant::now();
    let result = run_set(&s, &plan(&dir, false), &path_only);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(result.steps[0].verdict, Verdict::Timeout);
    assert_eq!(result.steps[1].verdict, Verdict::Skipped);
    assert_eq!(result.verdict, Verdict::Timeout);
}

#[cfg(unix)]
#[test]
fn the_budget_caps_a_step_without_its_own_timeout() {
    let dir = temp("budget");
    let s = set(&[("hang", &["/bin/sleep", "30"], None)], 1, false);
    let started = Instant::now();
    let result = run_set(&s, &plan(&dir, false), &path_only);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(result.steps[0].verdict, Verdict::Timeout);
}

#[test]
fn a_missing_program_is_an_error() {
    let dir = temp("missing");
    let s = set(&[("x", &["/no/such/program-nl"], None)], 5, false);
    let result = run_set(&s, &plan(&dir, false), &path_only);
    assert_eq!(result.verdict, Verdict::Error);
}

#[test]
fn the_profile_denies_network_only_when_asked() {
    assert!(profile(0, false).contains("(deny network*)"));
    assert!(!profile(0, true).contains("(deny network*)"));
    assert!(profile(2, false).contains("(param \"W1\")"));
    assert!(profile(0, false).contains("(deny file-write*)"));
}

#[cfg(target_os = "macos")]
#[test]
fn the_sandbox_denies_a_write_outside_and_allows_one_inside() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("sandbox-write");
    let outside = dir.join("outside.txt");
    let inside = dir.join("project/inside.txt");
    let o = outside.display().to_string();
    let i = inside.display().to_string();
    let s = set(
        &[
            ("out", &["/usr/bin/touch", o.as_str()], Some(10)),
            ("in", &["/usr/bin/touch", i.as_str()], Some(10)),
        ],
        30,
        false,
    );
    let result = run_set(&s, &plan(&dir, true), &path_only);
    assert!(result.sandboxed);
    assert_eq!(
        result.steps[0].verdict,
        Verdict::Fail,
        "{:?}",
        result.steps[0]
    );
    assert!(!outside.exists());
    assert_eq!(
        result.steps[1].verdict,
        Verdict::Pass,
        "{:?}",
        result.steps[1]
    );
    assert!(inside.exists());
}

#[cfg(target_os = "macos")]
#[test]
fn the_sandbox_denies_the_network_when_the_set_says_no() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("sandbox-net");
    let probe = [
        "/usr/bin/python3",
        "-I",
        "-c",
        "import socket,sys\ns=socket.socket()\ns.settimeout(2)\ntry:\n s.connect(('127.0.0.1',9))\nexcept PermissionError:\n sys.exit(7)\nexcept OSError:\n sys.exit(0)\nsys.exit(0)",
    ];
    let denied = run_set(
        &set(&[("net", &probe, Some(20))], 30, false),
        &plan(&dir, true),
        &path_only,
    );
    assert_eq!(denied.steps[0].exit, Some(7), "{:?}", denied.steps[0]);
    let allowed = run_set(
        &set(&[("net", &probe, Some(20))], 30, true),
        &plan(&dir, true),
        &path_only,
    );
    assert_eq!(allowed.steps[0].exit, Some(0), "{:?}", allowed.steps[0]);
}
