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
                machines: None,
                layer: None,
                timeout_seconds: *t,
            })
            .collect(),
        env_pass: vec!["PATH".to_string()],
        network,
        loopback: false,
        writes: Vec::new(),
        scripts: BTreeMap::new(),
        ci: BTreeMap::new(),
    }
}

fn plan(dir: &Path, sandbox: bool) -> RunPlan {
    let mut plan = RunPlan::new(dir.join("project"), dir.join("tmp"));
    plan.sandbox = sandbox;
    plan
}

fn ok() -> Result<(), String> {
    Ok(())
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
    let result = run_set(&s, &plan(&dir, false), &path_only, &ok);
    assert_eq!(result.steps[0].verdict, Verdict::Pass);
    assert_eq!(result.steps[0].output.trim(), "hello");
    assert_eq!(result.steps[2].verdict, Verdict::Fail);
    assert_eq!(result.verdict, Verdict::Fail);
}

#[cfg(unix)]
#[test]
fn the_environment_is_scrubbed_to_the_passed_names() {
    let dir = temp("env");
    let home = dir.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let vars = [
        ("PATH", "/usr/bin:/bin".to_string()),
        ("HOME", home.display().to_string()),
        ("NL_CHECKS_SECRET_PROBE", "leak".to_string()),
    ];
    let s = set(&[("env", &["/usr/bin/env"], None)], 20, false);
    let result = run_set(
        &s,
        &plan(&dir, false),
        &|n| vars.iter().find(|(k, _)| *k == n).map(|(_, v)| v.clone()),
        &ok,
    );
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
    let result = run_set(&s, &plan(&dir, false), &path_only, &ok);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(result.steps[0].verdict, Verdict::Timeout);
    assert_eq!(result.steps[1].verdict, Verdict::Skipped);
    assert_eq!(result.verdict, Verdict::Timeout);
}

#[cfg(unix)]
#[test]
fn a_stop_kills_a_running_step_before_its_timeout() {
    let dir = temp("stop");
    let s = set(&[("hang", &["/bin/sleep", "30"], Some(30))], 30, false);
    let started = Instant::now();
    let stop = move || started.elapsed() > Duration::from_millis(300);
    let step = run_step_until(
        &s,
        0,
        &plan(&dir, false),
        &[],
        Duration::from_secs(30),
        &path_only,
        &stop,
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(step.verdict, Verdict::Timeout);
}

#[cfg(unix)]
#[test]
fn a_cancel_kills_the_running_step_and_skips_the_rest() {
    let dir = temp("cancel");
    let s = set(
        &[
            ("hang", &["/bin/sleep", "30"], Some(30)),
            ("next", &["/bin/echo", "never"], None),
        ],
        30,
        false,
    );
    let started = Instant::now();
    let cancel = move || started.elapsed() > Duration::from_millis(300);
    let result = run_set_until(&s, &plan(&dir, false), &path_only, &ok, &cancel);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(result.steps[0].verdict, Verdict::Timeout);
    assert_eq!(result.steps[1].verdict, Verdict::Skipped);
}

#[cfg(unix)]
#[test]
fn the_budget_caps_a_step_without_its_own_timeout() {
    let dir = temp("budget");
    let s = set(&[("hang", &["/bin/sleep", "30"], None)], 1, false);
    let started = Instant::now();
    let result = run_set(&s, &plan(&dir, false), &path_only, &ok);
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(result.steps[0].verdict, Verdict::Timeout);
}

#[test]
fn a_program_given_by_path_that_is_not_there_fails() {
    let dir = temp("missing");
    let s = set(&[("x", &["/no/such/program-nl"], None)], 5, false);
    let result = run_set(&s, &plan(&dir, false), &path_only, &ok);
    assert_eq!(result.verdict, Verdict::Fail);
    assert_eq!(result.steps[0].exit, None);
    assert!(
        result.steps[0].output.contains("/no/such/program-nl"),
        "{:?}",
        result.steps[0]
    );
    assert!(!result.steps[0].output.starts_with("couldn't run"));
}

#[cfg(unix)]
#[test]
fn a_step_that_cannot_start_leaves_no_log_for_the_next_run() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("missing-reuse");
    let plan = plan(&dir, false);
    let broken = dir.join("project/broken.sh");
    std::fs::write(&broken, "#!/no/such/interpreter-nl\n").unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    let s = set(&[("x", &["./broken.sh"], None)], 5, false);
    let first = run_step(&s, 0, &plan, &[], Duration::from_secs(5), &path_only);
    assert_eq!(first.verdict, Verdict::Fail);
    assert!(
        first.output.starts_with("couldn't run: "),
        "{}",
        first.output
    );
    assert!(!plan.temp.join("step-0.log").exists());
    let s = set(&[("echo", &["/bin/echo", "again"], None)], 5, false);
    let second = run_step(&s, 0, &plan, &[], Duration::from_secs(5), &path_only);
    assert_eq!(second.verdict, Verdict::Pass);
}

#[test]
fn the_profile_denies_network_only_when_asked() {
    assert!(profile(0, 0, false).contains("(deny network*)"));
    assert!(!profile(0, 0, true).contains("(deny network*)"));
    assert!(profile(2, 0, false).contains("(param \"W1\")"));
    assert!(profile(0, 0, false).contains("(deny file-write*)"));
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
    let result = run_set(&s, &plan(&dir, true), &path_only, &ok);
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
        &ok,
    );
    assert_eq!(denied.steps[0].exit, Some(7), "{:?}", denied.steps[0]);
    let allowed = run_set(
        &set(&[("net", &probe, Some(20))], 30, true),
        &plan(&dir, true),
        &path_only,
        &ok,
    );
    assert_eq!(allowed.steps[0].exit, Some(0), "{:?}", allowed.steps[0]);
}

#[cfg(target_os = "macos")]
fn sandboxed(dir: &Path, steps: &[(&str, &[&str], Option<u64>)], network: bool) -> RunResult {
    run_set(&set(steps, 30, network), &plan(dir, true), &path_only, &ok)
}

#[cfg(target_os = "macos")]
#[test]
fn the_sandbox_denies_writes_to_git_and_notchling_inside_the_project() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("sandbox-git");
    std::fs::create_dir_all(dir.join("project/.git/hooks")).ok();
    std::fs::create_dir_all(dir.join("project/.notchling")).ok();
    let hook = dir
        .join("project/.git/hooks/pre-commit")
        .display()
        .to_string();
    let conf = dir
        .join("project/.notchling/checks.json")
        .display()
        .to_string();
    let result = sandboxed(
        &dir,
        &[
            ("hook", &["/usr/bin/touch", hook.as_str()], Some(10)),
            ("conf", &["/usr/bin/touch", conf.as_str()], Some(10)),
        ],
        false,
    );
    assert_eq!(
        result.steps[0].verdict,
        Verdict::Fail,
        "{:?}",
        result.steps[0]
    );
    assert_eq!(
        result.steps[1].verdict,
        Verdict::Fail,
        "{:?}",
        result.steps[1]
    );
    assert!(!dir.join("project/.git/hooks/pre-commit").exists());
    assert!(!dir.join("project/.notchling/checks.json").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn the_sandbox_denies_unix_sockets_even_with_the_network_on() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("sandbox-unix");
    let sock = std::env::temp_dir().join(format!("nl-cs-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);
    let Ok(listener) = std::os::unix::net::UnixListener::bind(&sock) else {
        return;
    };
    let script = format!(
        "import socket,sys\ns=socket.socket(socket.AF_UNIX)\ntry:\n s.connect({:?})\nexcept PermissionError:\n sys.exit(7)\nexcept OSError:\n sys.exit(8)\nsys.exit(0)",
        sock.display().to_string()
    );
    let probe = ["/usr/bin/python3", "-I", "-c", script.as_str()];
    for network in [false, true] {
        let result = sandboxed(&dir, &[("unix", &probe, Some(20))], network);
        assert_eq!(result.steps[0].exit, Some(7), "{:?}", result.steps[0]);
    }
    drop(listener);
    let _ = std::fs::remove_file(&sock);
}

#[cfg(target_os = "macos")]
#[test]
fn the_sandbox_opens_the_socket_that_finds_names_only_with_the_network_on() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("sandbox-names");
    let socket = NAME_LOOKUP.split('"').nth(1).unwrap();
    let script = format!(
        "import socket,sys\ntry:\n socket.socket(socket.AF_UNIX).connect({socket:?})\nexcept PermissionError:\n sys.exit(7)"
    );
    let probe = ["/usr/bin/python3", "-I", "-c", script.as_str()];
    for (network, exit) in [(false, 7), (true, 0)] {
        let result = sandboxed(&dir, &[("names", &probe, Some(20))], network);
        assert_eq!(result.steps[0].exit, Some(exit), "{:?}", result.steps[0]);
    }
}

#[cfg(unix)]
#[test]
fn a_finished_program_keeps_its_id_until_it_is_waited_for() {
    let mut child = std::process::Command::new("sh")
        .args(["-c", "read line; exit 4"])
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    assert!(!ended(&mut child).unwrap());
    drop(child.stdin.take());
    let until = Instant::now() + Duration::from_secs(20);
    while !ended(&mut child).unwrap() {
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    assert_eq!(unsafe { libc::kill(child.id() as i32, 0) }, 0);
    assert_eq!(child.wait().unwrap().code(), Some(4));
}

#[cfg(target_os = "macos")]
#[test]
fn the_sandbox_denies_reads_of_notchlings_data_folder() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("sandbox-data");
    std::fs::create_dir_all(dir.join("data/checks")).ok();
    std::fs::write(dir.join("data/checks/approvals.json"), "[]").ok();
    let file = dir.join("data/checks/approvals.json").display().to_string();
    let mut p = plan(&dir, true);
    p.deny = vec![dir.join("data")];
    let result = run_set(
        &set(
            &[("read", &["/bin/cat", file.as_str()], Some(10))],
            30,
            false,
        ),
        &p,
        &path_only,
        &ok,
    );
    assert_eq!(
        result.steps[0].verdict,
        Verdict::Fail,
        "{:?}",
        result.steps[0]
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_sandbox_denies_mach_services_outside_the_list() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("sandbox-mach");
    let script = "import ctypes,sys\nlib=ctypes.CDLL('/usr/lib/libSystem.B.dylib')\nport=ctypes.c_uint(0)\nbp=ctypes.c_uint.in_dll(lib,'bootstrap_port')\nr=lib.bootstrap_look_up(bp,b'com.apple.coreservices.launchservicesd',ctypes.byref(port))\nsys.exit(0 if r==0 else 9)";
    let step: &[&str] = &["/usr/bin/python3", "-I", "-c", script];
    let open = run_set(
        &set(&[("m", step, Some(20))], 30, false),
        &plan(&dir, false),
        &path_only,
        &ok,
    );
    if open.verdict != Verdict::Pass {
        return;
    }
    let shut = sandboxed(&dir, &[("m", step, Some(20))], false);
    assert_eq!(shut.steps[0].exit, Some(9), "{:?}", shut.steps[0]);
    assert!(profile(0, 0, false).contains("(deny mach-lookup)"));
    assert!(!profile(0, 0, false).contains("SystemConfiguration.configd"));
}

#[cfg(unix)]
#[test]
fn a_writes_folder_through_a_link_is_refused_and_nothing_is_created_outside() {
    let dir = temp("writes-link");
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).ok();
    std::os::unix::fs::symlink(&outside, dir.join("project/cache")).ok();
    let mut s = set(&[("x", &["/usr/bin/true"], None)], 10, false);
    s.writes = vec!["cache/deep".to_string()];
    let err = write_targets(&s, &dir.join("project"), None).unwrap_err();
    assert!(err.contains("link"), "{err}");
    assert!(!outside.join("deep").exists());
    let mut p = plan(&dir, true);
    p.sandbox = true;
    let result = run_set(&s, &p, &path_only, &ok);
    assert_eq!(result.steps[0].verdict, Verdict::Error);
    assert!(!outside.join("deep").exists());
}

#[test]
fn a_writes_folder_is_created_under_the_project() {
    let dir = temp("writes-ok");
    let mut s = set(&[("x", &["/usr/bin/true"], None)], 10, false);
    s.writes = vec!["target/cache".to_string()];
    let got = write_targets(&s, &dir.join("project"), None).unwrap_or_default();
    assert_eq!(got.len(), 1);
    assert!(dir.join("project/target/cache").is_dir());
}

#[cfg(unix)]
#[test]
fn a_change_after_approval_stops_the_next_step() {
    let dir = temp("rehash");
    let marker = dir.join("project/second-ran").display().to_string();
    let calls = std::cell::Cell::new(0);
    let still = || {
        calls.set(calls.get() + 1);
        if calls.get() > 1 {
            Err("changed".to_string())
        } else {
            Ok(())
        }
    };
    let s = set(
        &[
            ("first", &["/bin/echo", "x"], None),
            ("second", &["/usr/bin/touch", marker.as_str()], None),
            ("third", &["/bin/echo", "y"], None),
        ],
        20,
        false,
    );
    let result = run_set(&s, &plan(&dir, false), &path_only, &still);
    assert_eq!(result.steps[0].verdict, Verdict::Pass);
    assert_eq!(result.steps[1].verdict, Verdict::Error);
    assert_eq!(result.steps[2].verdict, Verdict::Skipped);
    assert!(!dir.join("project/second-ran").exists());
}

#[cfg(unix)]
#[test]
fn a_secret_name_is_never_passed_even_if_listed() {
    let dir = temp("secret-env");
    let mut s = set(&[("env", &["/usr/bin/env"], None)], 20, false);
    s.env_pass.push("NOTCHLING_SOCKET".to_string());
    s.env_pass.push("GH_TOKEN".to_string());
    let result = run_set(&s, &plan(&dir, false), &|n| Some(format!("v-{n}")), &ok);
    let out = &result.steps[0].output;
    assert!(
        !out.contains("NOTCHLING_SOCKET") && !out.contains("GH_TOKEN"),
        "{out}"
    );
}

#[test]
fn repro_sandbox_denies_reads_by_default() {
    let dir = temp("allowlist");
    let mut s = set(&[], 10, false);
    s.name = "repro".into();
    let cmd = command(&s, &["cargo".into()], &plan(&dir, true), &[], &path_only);
    let profile = cmd
        .get_args()
        .filter_map(|a| a.to_str())
        .find(|a| a.contains("(version 1)"))
        .unwrap();
    assert!(profile.contains("(deny file-read*)") || profile.contains("(deny default)"));
    assert!(profile.contains("(allow file-read*"));
}

#[cfg(unix)]
#[test]
fn only_the_fetch_step_of_a_repro_may_read_the_users_dependency_caches() {
    let dir = temp("repro-caches");
    let home = dir.canonicalize().unwrap().join("home");
    for rel in [
        ".cargo/bin",
        ".cargo/registry",
        ".cargo/git",
        ".rustup/toolchains",
    ] {
        std::fs::create_dir_all(home.join(rel)).unwrap();
    }
    let home_text = home.to_string_lossy().into_owned();
    let env = move |name: &str| (name == "HOME").then(|| home_text.clone());
    let readable = |name: &str| {
        let mut s = set(&[], 10, false);
        s.name = name.into();
        let cmd = command(&s, &["cargo".into()], &plan(&dir, true), &[], &env);
        cmd.get_args()
            .filter_map(|a| a.to_str())
            .filter(|a| a.starts_with('R') && a.contains('='))
            .map(str::to_string)
            .collect::<Vec<_>>()
            .join(" ")
    };
    let run = readable("repro");
    assert!(
        run.contains(".cargo/bin") && run.contains(".rustup/toolchains"),
        "{run}"
    );
    assert!(
        !run.contains("registry") && !run.contains(".cargo/git"),
        "{run}"
    );
    let fetch = readable(super::REPRO_FETCH);
    assert!(
        fetch.contains(".cargo/registry") && fetch.contains(".cargo/git"),
        "{fetch}"
    );
}

#[test]
fn the_repro_sandbox_reads_only_named_sysctls() {
    let dir = temp("sysctl");
    let mut s = set(&[], 10, false);
    s.name = "repro".into();
    let cmd = command(&s, &["cargo".into()], &plan(&dir, true), &[], &path_only);
    let profile = cmd
        .get_args()
        .filter_map(|a| a.to_str())
        .find(|a| a.contains("(version 1)"))
        .unwrap();
    assert!(!profile.contains("(allow sysctl-read)"), "{profile}");
    assert!(profile.contains("(allow sysctl-read"));
    assert!(profile.contains("\"hw.ncpu\"") && profile.contains("\"hw.pagesize\""));
    assert!(profile.contains("(sysctl-name-prefix \"hw.optional.\")"));
    assert!(!profile.contains("kern.proc") && !profile.contains("kern.procargs"));
}

#[cfg(unix)]
fn held(note: &Path) -> Option<(u32, super::super::procs::Ident)> {
    use super::super::procs::{ident_of, ours};
    let pid = std::fs::read_to_string(note).ok()?.trim().parse().ok()?;
    let noted = std::fs::metadata(note).ok()?.modified().ok()?;
    let noted = noted.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let (ident, _) = ident_of(pid)?;
    (ours(ident) && ident.start.0 <= noted + 1).then_some((pid, ident))
}

#[cfg(unix)]
fn end_held(notes: &[&Path]) {
    for (pid, ident) in notes.iter().filter_map(|note| held(note)) {
        super::super::procs::kill_if_same(pid, ident);
    }
}

#[cfg(unix)]
fn plan_seeing(dir: &Path, notes: &[&Path]) -> RunPlan {
    let notes = notes.iter().map(|note| note.to_path_buf()).collect();
    plan(dir, false).in_own_folders(Pids::started_here(notes))
}

#[cfg(unix)]
fn wait_gone(note: &Path) -> bool {
    for _ in 0..50 {
        if held(note).is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[cfg(unix)]
#[test]
fn the_tests_of_this_crate_never_see_the_other_programs_of_the_mac() {
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let seen = Pids::default().list();
    let (own, parent) = (child.id(), std::os::unix::process::parent_id());
    let ident = super::super::procs::ident_of(own).unwrap().0;
    super::super::procs::kill_if_same(own, ident);
    child.wait().unwrap();
    assert!(seen.contains(&own));
    assert!(!seen.contains(&1) && !seen.contains(&parent));
}

#[cfg(unix)]
#[test]
fn a_repro_test_that_starts_its_own_session_does_not_outlive_the_kill() {
    let dir = temp("setsid");
    let pidfile = dir.join("tmp").join("child.pid");
    let script = format!(
        "(exec /usr/bin/perl -MPOSIX -e 'POSIX::setsid(); open(F, \">{}\"); print F $$; close F; sleep 60') & sleep 30",
        pidfile.display()
    );
    let mut s = set(&[("hold", &["/bin/sh", "-c", &script], Some(2))], 5, false);
    s.name = "repro".into();
    let result = run_step_until(
        &s,
        0,
        &plan_seeing(&dir, &[&pidfile]),
        &[],
        Duration::from_secs(2),
        &path_only,
        &|| false,
    );
    assert_eq!(result.verdict, Verdict::Timeout);
    assert!(pidfile.is_file());
    let gone = wait_gone(&pidfile);
    end_held(&[&pidfile]);
    assert!(gone, "the session leader outlived the kill");
}

#[cfg(unix)]
#[test]
fn a_repro_step_and_a_bots_check_have_file_size_and_open_file_limits_and_other_steps_do_not() {
    let dir = temp("limits");
    let script = "echo size=$(ulimit -f) open=$(ulimit -n)";
    let mut s = set(
        &[("limits", &["/bin/sh", "-c", script], Some(30))],
        30,
        false,
    );
    for (name, open) in [("repro", 1024), (BOT_CHECK, 4096)] {
        s.name = name.into();
        let result = run_step_until(
            &s,
            0,
            &plan(&dir, false),
            &[],
            Duration::from_secs(30),
            &path_only,
            &|| false,
        );
        let wanted = [4_194_304, 8_388_608].map(|size| format!("size={size} open={open}"));
        assert!(
            wanted.iter().any(|w| w == result.output.trim()),
            "{name}: {}",
            result.output
        );
    }
    s.name = "fast".into();
    let result = run_step_until(
        &s,
        0,
        &plan(&dir, false),
        &[],
        Duration::from_secs(30),
        &path_only,
        &|| false,
    );
    assert!(
        !result.output.contains("size=8388608 open=1024"),
        "{}",
        result.output
    );
}

#[cfg(unix)]
#[test]
fn a_recorded_pid_whose_start_time_no_longer_matches_is_not_killed() {
    use super::super::procs::{ident_of, Ident, Tracker};
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let pid = child.id();
    let (real, _) = ident_of(pid).unwrap();
    let stale = Ident {
        start: (real.start.0.saturating_sub(100), real.start.1),
        uid: real.uid,
    };
    let mut tracker = Tracker::default();
    tracker.record(pid, stale);
    tracker.kill();
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        child.try_wait().unwrap().is_none(),
        "a stale record killed a live process"
    );
    let foreign = Ident {
        start: real.start,
        uid: real.uid.wrapping_add(1),
    };
    let mut tracker = Tracker::default();
    tracker.record(pid, foreign);
    tracker.kill();
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        child.try_wait().unwrap().is_none(),
        "another owner's record killed a process"
    );
    let mut tracker = Tracker::default();
    tracker.record(pid, real);
    tracker.kill();
    let status = child.wait().unwrap();
    assert!(!status.success());
}

#[cfg(target_os = "macos")]
fn pid_in(path: &Path) -> u32 {
    for _ in 0..50 {
        if let Some(pid) = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return pid;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("no pid in {}", path.display());
}

#[cfg(target_os = "macos")]
#[test]
fn a_double_forked_session_leader_in_the_step_folders_is_swept_and_one_elsewhere_is_not() {
    let dir = temp("orphan");
    let inside = dir.join("tmp").join("inside.pid");
    let outside = dir.join("outside.pid");
    let leader = |at: &Path, to: &Path| {
        format!(
            "cd {} && (/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); open(F, \">{}\"); print F $$; close F; sleep 60' &)",
            at.display(),
            to.display()
        )
    };
    let script = format!(
        "{}; {}; sleep 1; sleep 30",
        leader(&dir.join("tmp"), &inside),
        leader(Path::new("/"), &outside)
    );
    let mut s = set(&[("hold", &["/bin/sh", "-c", &script], Some(3))], 5, false);
    s.name = "repro".into();
    let result = run_step_until(
        &s,
        0,
        &plan_seeing(&dir, &[&inside, &outside]),
        &[],
        Duration::from_secs(3),
        &path_only,
        &|| false,
    );
    assert_eq!(result.verdict, Verdict::Timeout);
    pid_in(&inside);
    pid_in(&outside);
    let swept = wait_gone(&inside);
    let spared = held(&outside).is_some();
    end_held(&[&inside, &outside]);
    assert!(
        swept,
        "the double-forked process in the step's temp folder survived"
    );
    assert!(spared, "a process outside the step folders was killed");
}

#[cfg(unix)]
#[test]
fn an_orphan_is_ours_only_by_owner_parent_and_start_and_by_either_folder_or_sandbox() {
    use super::super::procs::{is_orphan, marks_ours, Ident};
    let since = (1_000_000, 0);
    let ident = |uid, secs| Ident {
        start: (secs, 0),
        uid,
    };
    assert!(is_orphan(ident(501, 1_000_005), 1, since, 501));
    assert!(!is_orphan(ident(501, 1_000_005), 2, since, 501));
    assert!(!is_orphan(ident(502, 1_000_005), 1, since, 501));
    assert!(!is_orphan(ident(501, 999_000), 1, since, 501));
    assert!(marks_ours(true, false));
    assert!(marks_ours(false, true));
    assert!(marks_ours(true, true));
    assert!(!marks_ours(false, false));
}

#[cfg(target_os = "macos")]
fn quiet(command: &mut std::process::Command) {
    use std::process::Stdio;
    let status = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
}

#[cfg(target_os = "macos")]
#[test]
fn only_an_orphan_under_our_sandbox_is_swept_wherever_it_runs() {
    let dir = temp("sandbox-orphan");
    let home = dir.join("tmp").canonicalize().unwrap();
    let ours = dir.join("ours.pid");
    let app = dir.join("app.pid");
    let free = dir.join("free.pid");
    let since = super::super::procs::now();
    let script = |to: &Path| format!("cd /usr/bin; (/bin/sleep 60 & echo $! > {})", to.display());
    let under = |profile: &str, to: &Path| {
        quiet(std::process::Command::new(SANDBOX_EXEC).args([
            "-p",
            profile,
            "/bin/sh",
            "-c",
            &script(to),
        ]));
    };
    let unmarked = home.join(&mark_names().refused);
    std::fs::create_dir_all(&unmarked).unwrap();
    under(
        &format!(
            "(version 1)(allow default)(deny network*)(deny file-read-data (subpath \"{}\"))",
            unmarked.display()
        ),
        &ours,
    );
    under("(version 1)(allow default)(deny network*)", &app);
    quiet(std::process::Command::new("/bin/sh").args(["-c", &script(&free)]));
    let started = [pid_in(&ours), pid_in(&app), pid_in(&free)];
    let only = Pids::of(move || started.to_vec());
    let nowhere = dir.join("nowhere");
    super::super::procs::sweep_orphans(since, &[nowhere.as_path()], &home, &only);
    let swept = wait_gone(&ours);
    let (app_kept, free_kept) = (held(&app).is_some(), held(&free).is_some());
    end_held(&[&ours, &app, &free]);
    assert!(
        swept,
        "the orphan under our sandbox outside the step folders survived"
    );
    assert!(
        app_kept,
        "another program's sandbox without network was killed"
    );
    assert!(
        free_kept,
        "an unsandboxed process outside the step folders was killed"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_children_of_a_swept_orphan_are_swept_too_wherever_they_run() {
    let dir = temp("orphan-children");
    let home = dir.join("tmp");
    let pidfile = dir.join("child.pid");
    let leader = dir.join("leader.pid");
    let since = super::super::procs::now();
    let perl = format!(
        "POSIX::setsid(); open(F, '>{}'); print F \\$\\$; close F; if (!fork) {{ chdir('/usr/bin'); open(F, '>{}'); print F \\$\\$; close F; exec('/bin/sleep', '60'); }} sleep 60",
        leader.display(),
        pidfile.display()
    );
    let script = format!(
        "cd {} && (/usr/bin/perl -MPOSIX -e \"{perl}\" &)",
        home.display()
    );
    quiet(std::process::Command::new("/bin/sh").args(["-c", &script]));
    let started = [pid_in(&leader), pid_in(&pidfile)];
    let only = Pids::of(move || started.to_vec());
    super::super::procs::sweep_orphans(since, &[home.as_path()], &home, &only);
    let swept = wait_gone(&pidfile);
    end_held(&[&leader, &pidfile]);
    assert!(swept, "the child of a swept orphan survived");
}

#[cfg(unix)]
#[test]
fn step_output_cannot_be_replaced_by_the_child() {
    let dir = temp("output-fd");
    let s = set(
        &[(
            "test",
            &[
                "/bin/sh",
                "-c",
                r#"echo original; rm -f "$TMPDIR/step-0.log"; echo replaced > "$TMPDIR/step-0.log""#,
            ],
            None,
        )],
        5,
        false,
    );
    let result = run_set(&s, &plan(&dir, false), &path_only, &ok);
    assert_eq!(result.steps[0].output.trim(), "original");
}

#[cfg(unix)]
#[test]
fn a_step_cannot_redirect_a_later_output_file() {
    let dir = temp("log-link");
    let target = dir.join("target");
    std::fs::write(&target, "unchanged").unwrap();
    let plan = plan(&dir, false);
    std::os::unix::fs::symlink(&target, plan.temp.join("step-0.log")).unwrap();
    let set = set(&[("echo", &["/bin/echo", "data"], Some(2))], 3, false);
    let result = run_set(&set, &plan, &|_| None, &|| Ok(()));
    assert_ne!(result.verdict, Verdict::Fail);
    assert_eq!(std::fs::read_to_string(target).unwrap(), "unchanged");
}

#[cfg(unix)]
#[path = "runner_sweep_tests.rs"]
mod runner_sweep_tests;

#[cfg(target_os = "macos")]
#[path = "repro_box_tests.rs"]
mod repro_box_tests;
