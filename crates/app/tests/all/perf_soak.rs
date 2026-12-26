#![cfg(target_os = "macos")]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use notchling_app::chat::bench_fixture::{soak_files, PROJECT};
use notchling_engine::bridge::net::files::now_ms;
use serde_json::{json, Value};

#[path = "../../../transcript/tests/all/memory/fixture.rs"]
mod fixture;

const SESSIONS: usize = 50;
const ROUNDS: usize = 100;
const TURNS: usize = 4;
const IDLE_SECONDS: u64 = 10;
const SOAK_SECONDS: u64 = 60;
const LEVEL_MB: f64 = 25.0;

struct Root(PathBuf);

impl Root {
    fn new() -> Root {
        let dir = std::env::temp_dir().join(format!("notchling-perf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (path, text) in soak_files(SESSIONS, TURNS, now_ms()) {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("make the folder");
            std::fs::write(&path, text).expect("write the file");
        }
        Root(dir)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Run(Child);

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn rss_mb(pid: u32) -> Option<f64> {
    let out = Command::new("/bin/ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    let kb: f64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
    Some(kb / 1000.0)
}

fn footprint_mb(pid: u32) -> Option<f64> {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let at = &mut info as *mut libc::rusage_info_v4 as *mut libc::rusage_info_t;
    let read = unsafe { libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V4, at) };
    (read == 0).then_some(info.ri_phys_footprint as f64 / 1e6)
}

struct Outcome {
    bench: Value,
    rss: Vec<f64>,
    footprint: Vec<f64>,
}

fn run_once_so_macos_has_checked_the_new_file() {
    let ran = Command::new(env!("CARGO_BIN_EXE_notchling-app"))
        .arg("--version")
        .stdout(Stdio::null())
        .status()
        .expect("run notchling-app once");
    assert!(ran.success(), "notchling-app --version: {ran}");
}

fn run(mode: &str, seconds: u64, root: &Root) -> Outcome {
    let out = root.0.join(format!("{mode}.png"));
    let child = Command::new(env!("CARGO_BIN_EXE_notchling-app"))
        .args(["--render", "chat", "--out"])
        .arg(&out)
        .env("NOTCHLING_DATA_ROOT", &root.0)
        .env("NOTCHLING_RENDER_BENCH", seconds.to_string())
        .env("NOTCHLING_RENDER_BENCH_MODE", mode)
        .stdout(Stdio::piped())
        .spawn()
        .expect("run notchling-app");
    let mut run = Run(child);
    let pid = run.0.id();
    let stdout = run.0.stdout.take().expect("piped stdout");
    let (lines, heard) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(seconds * 4 + 90);
    let (mut seen, mut ready, mut json_line, mut rss) = (Vec::new(), false, None, Vec::new());
    let mut footprint = Vec::new();
    loop {
        assert!(Instant::now() < deadline, "the run took too long: {seen:?}");
        while let Ok(line) = heard.try_recv() {
            ready |= line == "bench: ready";
            if line.starts_with("startup: ") {
                println!("{line}");
            }
            if let Some(text) = line.strip_prefix("bench-json: ") {
                json_line = Some(text.to_owned());
            }
            seen.push(line);
        }
        if run.0.try_wait().expect("wait").is_some() {
            break;
        }
        if ready {
            rss.extend(rss_mb(pid));
            footprint.extend(footprint_mb(pid));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    std::thread::sleep(Duration::from_millis(200));
    while let Ok(line) = heard.try_recv() {
        if let Some(text) = line.strip_prefix("bench-json: ") {
            json_line = Some(text.to_owned());
        }
        seen.push(line);
    }
    let status = run.0.wait().expect("wait");
    assert!(status.success(), "exit {status:?}: {seen:?}");
    let text = json_line.unwrap_or_else(|| panic!("no bench-json line: {seen:?}"));
    Outcome {
        bench: serde_json::from_str(&text).expect("bench-json is JSON"),
        rss,
        footprint,
    }
}

fn thirds(rss: &[f64]) -> (f64, f64) {
    let n = rss.len() / 3;
    let top = |s: &[f64]| s.iter().copied().fold(0.0, f64::max);
    (top(&rss[n..2 * n]), top(&rss[2 * n..]))
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn write(path: &Path, value: &Value) {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).expect("make the results folder");
    }
    std::fs::write(path, serde_json::to_string_pretty(value).expect("json"))
        .expect("write results");
}

#[test]
#[ignore = "opens a window for over a minute; a Mac with a display; tools/perf/soak.sh runs it"]
fn idle_and_soak_stay_within_budgets() {
    let out = PathBuf::from(
        std::env::var("NOTCHLING_PERF_OUT").expect("NOTCHLING_PERF_OUT names the results file"),
    );
    run_once_so_macos_has_checked_the_new_file();
    let root = Root::new();
    let idle = run("idle", IDLE_SECONDS, &root);
    let soak = run("soak", SOAK_SECONDS, &root);
    assert!(
        soak.bench["frames"].as_u64().unwrap_or(0) > 0,
        "{}",
        soak.bench
    );
    assert!(
        soak.rss.len() >= 9,
        "too few memory samples: {:?}",
        soak.rss
    );
    assert!(!idle.rss.is_empty(), "no memory sample while idle");

    let cpu_ms = idle.bench["cpu_ms"].as_f64().unwrap_or(0.0);
    let wall = idle.bench["seconds"]
        .as_f64()
        .unwrap_or(IDLE_SECONDS as f64)
        .max(0.1);
    let idle_cpu = cpu_ms / (wall * 1000.0) * 100.0;
    let first = idle.bench["first_frame_ms"].as_f64().unwrap_or(f64::MAX);
    let start_mb = idle.rss.iter().copied().fold(0.0, f64::max);
    let peak_mb = soak.rss.iter().copied().fold(0.0, f64::max);
    let (middle, last) = thirds(&soak.rss);
    let leveled = last - middle <= LEVEL_MB;

    write(
        &out,
        &json!({
            "cold_start_ms": first,
            "app_memory_start_mb": round2(start_mb),
            "app_memory_day_mb": round2(peak_mb),
            "idle_cpu_chat_percent": round2(idle_cpu),
        }),
    );
    let mut detail = out.clone().into_os_string();
    detail.push(".detail.json");
    write(
        Path::new(&detail),
        &json!({
            "sessions": SESSIONS,
            "rounds": ROUNDS,
            "idle": {"frames": idle.bench["frames"], "seconds": wall, "rootDraws": idle.bench["root"]},
            "soak": {"frames": soak.bench["frames"], "memoryMb": soak.rss, "middleThirdMaxMb": round2(middle), "lastThirdMaxMb": round2(last), "levelMb": LEVEL_MB, "leveled": leveled},
        }),
    );
    assert!(
        leveled,
        "memory kept growing in the soak: {middle:.1} MB then {last:.1} MB"
    );
}

#[test]
#[ignore = "opens a window for minutes over 300 MB of made-up sessions; run it by hand"]
fn what_visiting_long_sessions_costs() {
    run_once_so_macos_has_checked_the_new_file();
    let root = Root::new();
    let project = root.0.join("claude/projects").join(PROJECT);
    for n in 0..SESSIONS {
        let name = format!("soak-{n:03}");
        fixture::write_session(&project, &name, fixture::size_of_session(n));
    }
    for (mode, seconds) in [("idle", IDLE_SECONDS), ("soak", SOAK_SECONDS)] {
        let ran = run(mode, seconds, &root);
        let top = |s: &[f64]| s.iter().copied().fold(0.0, f64::max);
        println!(
            "memory: app, {mode}: footprint {:.1} MB at the end, {:.1} MB at most, resident {:.1} MB at most, {}",
            ran.footprint.last().copied().unwrap_or(0.0),
            top(&ran.footprint),
            top(&ran.rss),
            ran.bench
        );
    }
}
