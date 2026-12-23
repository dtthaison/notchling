use super::*;

#[test]
fn this_process_is_alive_and_a_child_names_it_as_parent() {
    let me = std::process::id();
    assert!(RealPids.start_of(me).is_some());
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("5")
        .spawn()
        .expect("starts");
    let pid = child.id();
    assert_eq!(RealPids.parent_of(pid), Some(me));
    assert!(RealPids.start_of(pid).is_some());
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(RealPids.start_of(pid), None);
}

#[test]
#[ignore]
fn a_sleeper_for_the_scan() {
    std::thread::sleep(std::time::Duration::from_secs(30));
}

#[test]
fn the_scan_reads_the_lane_and_job_of_this_processs_own_child() {
    let dir = format!("/tmp/nl-scan-probe-{}", std::process::id());
    let mut child = std::process::Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "delegate_modules::delegate_claude_pids::tests::a_sleeper_for_the_scan",
            "--ignored",
            "--test-threads=1",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .env("CLAUDE_CONFIG_DIR", &dir)
        .env("NOTCHLING_DELEGATE_JOB", "dj-scan-probe")
        .spawn()
        .expect("starts");
    let pid = child.id();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut env = None;
    while std::time::Instant::now() < deadline {
        env = crate::process_facts::env_of(pid).filter(|e| {
            e.iter()
                .any(|v| v == "NOTCHLING_DELEGATE_JOB=dj-scan-probe")
        });
        if env.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let scanned = RealPids.scan();
    let _ = child.kill();
    let _ = child.wait();
    let seen = Seen::from_env(pid, env.expect("the child's environment"));
    assert_eq!(seen.config_dir.as_deref(), Some(dir.as_str()));
    assert_eq!(seen.job.as_deref(), Some("dj-scan-probe"));
    if let Some(all) = scanned {
        assert!(all.iter().any(|s| s.pid == pid && s.job == seen.job));
    }
}

#[test]
fn a_list_that_was_cut_or_could_not_be_read_is_no_scan() {
    assert!(crate::process_facts::own_pids(1).is_none());
    assert!(crate::process_facts::own_pids(MAX_SCAN).is_some());
}

#[test]
fn a_process_is_claude_by_the_name_of_its_program() {
    assert!(named_claude("claude"));
    assert!(named_claude("/Users/x/.local/bin/claude"));
    assert!(!named_claude("/usr/bin/claude-code-helper"));
    assert!(!named_claude("/usr/bin/node"));
    assert!(!named_claude(""));
}
