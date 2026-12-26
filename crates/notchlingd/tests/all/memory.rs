#![cfg(target_os = "macos")]

#[path = "../../../transcript/tests/all/memory/fixture.rs"]
mod fixture;

use super::common::{socket, Daemon};
use fixture::{append, size_of_session, write_session, Folder};
use notchling_local_api::{Client, ClientKind, ConnectOptions};
use serde_json::json;
use std::path::Path;
use std::time::{Duration, Instant};

const SESSIONS: usize = 60;

fn iso(seconds_ago: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock");
    notchling_engine::bridge::net::files::iso8601(
        now.as_millis() as i64 - seconds_ago as i64 * 1000,
    )
}

fn fill(root: &Path) -> Vec<String> {
    let project = root.join("claude/projects/-Users-me-work-bench");
    std::fs::create_dir_all(&project).expect("make the project");
    (0..SESSIONS)
        .map(|n| {
            let name = format!("soak-{n:03}");
            let path = write_session(&project, &name, size_of_session(n));
            let job = root.join(format!("claude/jobs/bk{n:06}"));
            std::fs::create_dir_all(&job).expect("make the job");
            let state = json!({
                "state": if n % 6 == 0 { "working" } else { "done" },
                "sessionId": name,
                "name": format!("soak {n}"),
                "cwd": "/Users/me/work/bench",
                "updatedAt": iso(n as u64 * 60),
                "linkScanPath": path,
            });
            std::fs::write(job.join("state.json"), state.to_string()).expect("write the job");
            path
        })
        .collect()
}

fn footprint_mb(pid: u32) -> (f64, f64) {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let at = &mut info as *mut libc::rusage_info_v4 as *mut libc::rusage_info_t;
    let read = unsafe { libc::proc_pid_rusage(pid as libc::pid_t, libc::RUSAGE_INFO_V4, at) };
    assert_eq!(read, 0, "the daemon's numbers");
    (
        info.ri_phys_footprint as f64 / 1e6,
        info.ri_lifetime_max_phys_footprint as f64 / 1e6,
    )
}

#[test]
#[ignore = "runs a daemon over 300 MB of made-up sessions for over three minutes; by hand, in release"]
fn what_the_daemon_holds() {
    let folder = Folder::new("d");
    let home = folder.0.join("home");
    std::fs::create_dir_all(&home).expect("make a home");
    let root = folder.0.join("root");
    let paths = fill(&root);
    let began = Instant::now();
    let daemon = Daemon::start(&root, &home);
    let pid = daemon.pid().expect("the daemon's process");
    let list = || {
        let options = ConnectOptions {
            timeout: Duration::from_secs(60),
            check_server: false,
        };
        let mut client = Client::connect_with(&socket(&root), ClientKind::Cli, "0.1.0", &options)
            .expect("connect");
        let listed = client.call("sessions.list", json!({})).expect("list");
        listed.to_string().len()
    };
    println!("memory: sessions.list is {} bytes", list());
    for at in [5, 20, 70, 100, 135, 200] {
        while began.elapsed() < Duration::from_secs(at) {
            std::thread::sleep(Duration::from_millis(200));
        }
        list();
        let (footprint, peak) = footprint_mb(pid);
        println!(
            "memory: {:>4.0} s: footprint {footprint:.1} MB, peak {peak:.1} MB",
            began.elapsed().as_secs_f64(),
        );
        if at == 100 {
            for (n, path) in paths.iter().enumerate().take(20) {
                append(path, n);
            }
        }
    }
}
