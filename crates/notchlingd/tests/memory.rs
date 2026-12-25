#![cfg(target_os = "macos")]

#[path = "../../transcript/tests/memory/fixture.rs"]
mod fixture;
#[path = "../../transcript/tests/memory/heap.rs"]
mod heap;

use fixture::{append, size_of_session, write_session, Folder};
use heap::{footprint_mb, holders, live_mb, peak_mb, sample};
use notchling_local_api::{Client, ClientKind, ConnectOptions};
use notchling_notchlingd::daemon::{run, DaemonOptions};
use notchling_notchlingd::layout::Layout;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[global_allocator]
static MEMORY: heap::Counting = heap::Counting;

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

fn line(what: &str, began: Instant) {
    let (footprint, peak) = footprint_mb();
    println!(
        "memory: {:>4.0} s, {what}: live heap {:.1} MB, peak heap {:.1} MB, footprint {footprint:.1} MB, peak {peak:.1} MB",
        began.elapsed().as_secs_f64(),
        live_mb(),
        peak_mb(),
    );
}

fn measure(sites: bool) {
    let folder = Folder::new("daemon");
    let home = folder.0.join("home");
    std::fs::create_dir_all(&home).expect("make a home");
    std::env::set_var("HOME", &home);
    std::env::set_var("NOTCHLING_DISK_WATCH", "off");
    let root = folder.0.join("root");
    let paths = fill(&root);
    let socket = root.join("s/notchlingd.sock");
    let layout = Layout::resolve(Some(&socket), Some(root.as_os_str()), || None).expect("a layout");
    let stop = Arc::new(AtomicBool::new(false));
    sample(sites);
    let began = Instant::now();
    line("before the start", began);
    let daemon = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            run(layout, DaemonOptions::default(), &|| {
                stop.load(Ordering::SeqCst)
            })
            .map_err(|e| e.to_string())
        })
    };
    while std::os::unix::net::UnixStream::connect(&socket).is_err() {
        assert!(began.elapsed() < Duration::from_secs(60), "no daemon");
        std::thread::sleep(Duration::from_millis(50));
    }
    let list = || {
        let options = ConnectOptions {
            timeout: Duration::from_secs(60),
            check_server: false,
        };
        let mut client =
            Client::connect_with(&socket, ClientKind::Cli, "0.1.0", &options).expect("connect");
        let listed = client.call("sessions.list", json!({})).expect("list");
        listed.to_string().len()
    };
    println!("memory: sessions.list is {} bytes", list());
    for at in [5, 20, 70, 100, 135, 200] {
        while began.elapsed() < Duration::from_secs(at) {
            std::thread::sleep(Duration::from_millis(200));
        }
        list();
        line("running", began);
        if at == 20 {
            let start = Instant::now();
            notchling_platform::heap::give_back_freed_memory();
            let took = start.elapsed().as_secs_f64() * 1000.0;
            line(&format!("freed memory handed back in {took:.2} ms"), began);
        }
        if at == 100 {
            for (n, path) in paths.iter().enumerate().take(20) {
                append(path, n);
            }
        }
    }
    if sites {
        for (mb, site) in holders(25) {
            println!("holds: {mb:.1} MB {site}");
        }
    }
    sample(false);
    stop.store(true, Ordering::SeqCst);
    daemon.join().expect("join").expect("the daemon ran");
}

#[test]
#[ignore = "runs a daemon over 300 MB of made-up sessions for over three minutes; by hand, in release"]
fn what_the_daemon_holds() {
    measure(false);
}

#[test]
#[ignore = "as what_the_daemon_holds, with the code that allocated what is held; slower"]
fn where_the_daemon_allocated_it() {
    measure(true);
}
