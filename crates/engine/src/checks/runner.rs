use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::config::ResolvedSet;

pub const OUTPUT_TAIL: usize = 64 * 1024;
pub const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const POLL: Duration = Duration::from_millis(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Pass,
    Fail,
    Timeout,
    Error,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResult {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    pub ms: u64,
    pub output: String,
    pub output_cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub set: String,
    pub verdict: Verdict,
    pub ms: u64,
    pub sandboxed: bool,
    pub network: bool,
    pub steps: Vec<StepResult>,
}

#[derive(Debug, Clone)]
pub struct RunPlan {
    pub project: PathBuf,
    pub temp: PathBuf,
    pub home: Option<PathBuf>,
    pub sandbox: bool,
}

pub fn sandbox_available() -> bool {
    cfg!(target_os = "macos") && Path::new(SANDBOX_EXEC).exists()
}

pub fn profile(writes: usize, network: bool) -> String {
    let mut out = String::from(
        "(version 1)\n(allow default)\n(deny file-write*)\n(allow file-write*\n  (subpath (param \"PROJECT\"))\n  (subpath (param \"TEMP\"))\n  (literal \"/dev/null\")\n  (literal \"/dev/zero\")\n  (literal \"/dev/tty\")\n  (literal \"/dev/dtracehelper\")\n  (regex #\"^/dev/fd/\")",
    );
    for i in 0..writes {
        out.push_str(&format!("\n  (subpath (param \"W{i}\"))"));
    }
    out.push_str(")\n");
    if !network {
        out.push_str("(deny network*)\n(allow network* (remote unix-socket))\n");
    }
    out
}

pub fn write_paths(set: &ResolvedSet, project: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    set.writes
        .iter()
        .filter_map(|w| match w.strip_prefix("~/") {
            Some(rel) => home.map(|h| h.join(rel)),
            None => Some(project.join(w)),
        })
        .collect()
}

fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn command(
    set: &ResolvedSet,
    argv: &[String],
    plan: &RunPlan,
    env: &dyn Fn(&str) -> Option<String>,
) -> Command {
    let project = real(&plan.project);
    let temp = real(&plan.temp);
    let mut cmd = if plan.sandbox {
        let writes = write_paths(set, &project, plan.home.as_deref());
        let mut cmd = Command::new(SANDBOX_EXEC);
        cmd.arg("-D")
            .arg(format!("PROJECT={}", project.display()))
            .arg("-D")
            .arg(format!("TEMP={}", temp.display()));
        for (i, w) in writes.iter().enumerate() {
            let _ = std::fs::create_dir_all(w);
            cmd.arg("-D").arg(format!("W{i}={}", real(w).display()));
        }
        cmd.arg("-p").arg(profile(writes.len(), set.network));
        cmd.args(argv);
        cmd
    } else {
        let mut cmd = Command::new(&argv[0]);
        cmd.args(&argv[1..]);
        cmd
    };
    cmd.env_clear();
    for name in &set.env_pass {
        if let Some(value) = env(name) {
            cmd.env(name, value);
        }
    }
    cmd.env("TMPDIR", &temp);
    cmd.current_dir(&project);
    cmd.stdin(Stdio::null());
    cmd
}

fn tail(file: &mut std::fs::File) -> (String, bool) {
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let cut = len > OUTPUT_TAIL as u64;
    let start = len.saturating_sub(OUTPUT_TAIL as u64);
    let mut buf = Vec::new();
    if file.seek(SeekFrom::Start(start)).is_ok() {
        let _ = file.take(OUTPUT_TAIL as u64).read_to_end(&mut buf);
    }
    (String::from_utf8_lossy(&buf).into_owned(), cut)
}

#[cfg(unix)]
fn kill_group(pid: u32) {
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
    }
}

#[cfg(not(unix))]
fn kill_group(_pid: u32) {}

pub fn run_step(
    set: &ResolvedSet,
    index: usize,
    plan: &RunPlan,
    limit: Duration,
    env: &dyn Fn(&str) -> Option<String>,
) -> StepResult {
    let step = &set.steps[index];
    let started = Instant::now();
    let done = |verdict, exit, output: String, cut| StepResult {
        id: step.id.clone(),
        layer: step.layer.clone(),
        verdict,
        exit,
        ms: started.elapsed().as_millis() as u64,
        output,
        output_cut: cut,
    };
    let log_path = plan.temp.join(format!("step-{index}.log"));
    let Ok(log) = std::fs::File::create(&log_path) else {
        return done(Verdict::Error, None, "no output file".to_string(), false);
    };
    let Ok(err) = log.try_clone() else {
        return done(Verdict::Error, None, "no output file".to_string(), false);
    };
    let mut cmd = command(set, &step.run, plan, env);
    cmd.stdout(Stdio::from(log)).stderr(Stdio::from(err));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return done(Verdict::Error, None, format!("could not start: {e}"), false),
    };
    let pid = child.id();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() >= limit => {
                kill_group(pid);
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(POLL),
            Err(_) => {
                kill_group(pid);
                let _ = child.wait();
                break None;
            }
        }
    };
    if status.is_some() {
        kill_group(pid);
    }
    let (output, cut) = match std::fs::File::open(&log_path) {
        Ok(mut f) => tail(&mut f),
        Err(_) => (String::new(), false),
    };
    let _ = std::fs::remove_file(&log_path);
    match status {
        None => done(Verdict::Timeout, None, output, cut),
        Some(s) if s.success() => done(Verdict::Pass, Some(0), output, cut),
        Some(s) => done(Verdict::Fail, s.code(), output, cut),
    }
}

pub fn run_set(
    set: &ResolvedSet,
    plan: &RunPlan,
    env: &dyn Fn(&str) -> Option<String>,
) -> RunResult {
    let started = Instant::now();
    let budget = Duration::from_secs(set.budget_seconds);
    let mut steps = Vec::new();
    let mut stop = false;
    for (i, step) in set.steps.iter().enumerate() {
        let left = budget.saturating_sub(started.elapsed());
        if stop || left.is_zero() {
            steps.push(StepResult {
                id: step.id.clone(),
                layer: step.layer.clone(),
                verdict: Verdict::Skipped,
                exit: None,
                ms: 0,
                output: String::new(),
                output_cut: false,
            });
            continue;
        }
        let limit = step
            .timeout_seconds
            .map(Duration::from_secs)
            .map_or(left, |t| t.min(left));
        let result = run_step(set, i, plan, limit, env);
        if result.verdict == Verdict::Timeout {
            stop = true;
        }
        steps.push(result);
    }
    let verdict = overall(&steps);
    RunResult {
        set: set.name.clone(),
        verdict,
        ms: started.elapsed().as_millis() as u64,
        sandboxed: plan.sandbox,
        network: set.network,
        steps,
    }
}

pub fn overall(steps: &[StepResult]) -> Verdict {
    let any = |v: Verdict| steps.iter().any(|s| s.verdict == v);
    if any(Verdict::Error) {
        Verdict::Error
    } else if any(Verdict::Fail) {
        Verdict::Fail
    } else if any(Verdict::Timeout) {
        Verdict::Timeout
    } else if steps.iter().all(|s| s.verdict == Verdict::Skipped) && !steps.is_empty() {
        Verdict::Skipped
    } else {
        Verdict::Pass
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod runner_tests;
