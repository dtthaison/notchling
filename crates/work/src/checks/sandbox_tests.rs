use super::*;
use crate::checks::config::{self, ResolvedSet, Step};
use std::collections::BTreeMap;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-sbx-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["project/.git", "project/.notchling", "tmp", "home/.cargo"] {
        std::fs::create_dir_all(dir.join(sub)).ok();
    }
    dir.canonicalize().unwrap_or(dir)
}

fn set(name: &str, pass: &[&str], steps: &[(&str, &[&str])]) -> ResolvedSet {
    ResolvedSet {
        name: name.to_string(),
        budget_seconds: 20,
        steps: steps
            .iter()
            .map(|(id, run)| Step {
                id: id.to_string(),
                run: run.iter().map(|a| a.to_string()).collect(),
                machines: None,
                layer: None,
                timeout_seconds: None,
            })
            .collect(),
        env_pass: pass.iter().map(|p| p.to_string()).collect(),
        network: false,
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

fn configure(dir: &Path, target: &str) {
    std::fs::write(
        dir.join("home/.cargo/config.toml"),
        format!("[build]\ntarget-dir = {target:?}\n"),
    )
    .unwrap();
}

fn env_of(dir: &Path, extra: &[(&str, String)]) -> impl Fn(&str) -> Option<String> {
    let mut vars: Vec<(String, String)> = vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("HOME".into(), dir.join("home").display().to_string()),
    ];
    vars.extend(extra.iter().map(|(k, v)| (k.to_string(), v.clone())));
    move |name: &str| vars.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
}

fn writable(
    s: &ResolvedSet,
    argv: &[&str],
    p: &RunPlan,
    env: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
    let cmd = command(s, &argv, p, &[], env);
    let args: Vec<String> = cmd
        .get_args()
        .filter_map(|a| a.to_str())
        .map(str::to_string)
        .collect();
    let profile = args
        .iter()
        .find(|a| a.contains("(version 1)"))
        .cloned()
        .unwrap_or_default();
    args.iter()
        .filter_map(|a| a.strip_prefix("W").and_then(|rest| rest.split_once('=')))
        .map(|(i, path)| {
            assert!(profile.contains(&format!("(param \"W{i}\")")), "{profile}");
            path.to_string()
        })
        .collect()
}

#[test]
fn a_cargo_step_may_write_the_build_folder_its_cargo_config_names() {
    let dir = temp("config");
    let target = dir.join("cache/target");
    std::fs::create_dir_all(&target).unwrap();
    configure(&dir, &target.display().to_string());
    let s = set("full", &["PATH", "HOME"], &[]);
    let env = env_of(&dir, &[]);
    let p = plan(&dir, true);
    assert_eq!(
        writable(&s, &["cargo", "clippy", "--offline"], &p, &env),
        vec![target.display().to_string()]
    );
    assert_eq!(
        writable(
            &s,
            &["env", "RUSTFLAGS=-Dwarnings", "cargo", "test"],
            &p,
            &env
        ),
        vec![target.display().to_string()]
    );
    assert!(writable(&s, &["python3", "tools/x.py"], &p, &env).is_empty());
    let repro = set("repro", &["HOME"], &[]);
    assert!(writable(&repro, &["cargo", "test"], &p, &env).is_empty());
    assert!(writable(&s, &["cargo", "test"], &plan(&dir, false), &env).is_empty());
}

#[test]
fn a_passed_cargo_target_dir_wins_over_the_config_and_an_unpassed_one_is_ignored() {
    let dir = temp("env");
    let configured = dir.join("cache/configured");
    let chosen = dir.join("cache/chosen");
    std::fs::create_dir_all(&configured).unwrap();
    std::fs::create_dir_all(&chosen).unwrap();
    configure(&dir, &configured.display().to_string());
    let env = env_of(&dir, &[("CARGO_TARGET_DIR", chosen.display().to_string())]);
    let p = plan(&dir, true);
    let passing = set("full", &["PATH", "HOME", "CARGO_TARGET_DIR"], &[]);
    assert_eq!(
        writable(&passing, &["cargo", "build"], &p, &env),
        vec![chosen.display().to_string()]
    );
    let not_passing = set("full", &["PATH", "HOME"], &[]);
    assert_eq!(
        writable(&not_passing, &["cargo", "build"], &p, &env),
        vec![configured.display().to_string()]
    );
}

#[cfg(unix)]
#[test]
fn a_build_folder_that_is_home_a_link_or_holds_the_project_is_refused() {
    let dir = temp("refused");
    let s = set("full", &["PATH", "HOME", "CARGO_TARGET_DIR"], &[]);
    let p = plan(&dir, true);
    let outside = dir.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("linked")).unwrap();
    for bad in [
        dir.join("home"),
        dir.join("linked"),
        dir.join("project"),
        dir.clone(),
        dir.join("project/.git"),
        PathBuf::from("/"),
    ] {
        configure(&dir, &bad.display().to_string());
        let env = env_of(&dir, &[]);
        assert!(
            writable(&s, &["cargo", "test"], &p, &env).is_empty(),
            "{}",
            bad.display()
        );
        let env = env_of(&dir, &[("CARGO_TARGET_DIR", bad.display().to_string())]);
        assert!(
            writable(&s, &["cargo", "test"], &p, &env).is_empty(),
            "{}",
            bad.display()
        );
    }
}

#[test]
fn a_loopback_profile_allows_localhost_and_still_denies_unix_sockets() {
    let loopback = net_profile(0, 0, Net::Loopback);
    let deny = loopback.find("(deny network*)\n").unwrap();
    let allow = loopback.find(LOOPBACK).unwrap();
    assert!(allow > deny, "{loopback}");
    assert!(loopback.contains("(deny network* (local unix-socket))"));
    assert!(loopback.contains("(deny network* (remote unix-socket))"));
    assert!(!loopback.contains("SystemConfiguration.configd"));
    let off = profile(0, 0, false);
    assert_eq!(off, net_profile(0, 0, Net::Off));
    assert!(!off.contains("localhost"));
    assert!(!profile(0, 0, true).contains("localhost"));
}

#[test]
fn only_a_step_with_the_network_can_ask_for_the_address_of_a_name() {
    let on = net_profile(0, 0, Net::On);
    let deny = on.find("(deny network* (remote unix-socket))").unwrap();
    let allow = on.find(NAME_LOOKUP).unwrap();
    assert!(allow > deny, "{on}");
    for net in [Net::Off, Net::Loopback] {
        assert!(!net_profile(0, 0, net).contains(NAME_LOOKUP));
    }
}

#[test]
fn network_loopback_is_read_per_set_and_hashed_only_when_used() {
    let text = r#"{"version":1,"sets":{
        "fast":{"steps":[{"id":"a","run":["cargo","fmt"]}]},
        "full":{"extends":"fast","network":"loopback","steps":[{"id":"b","run":["cargo","test"]}]}},
        "network":false}"#;
    let file = config::parse(text).unwrap();
    assert!(file.unknown.is_empty(), "{:?}", file.unknown);
    let probe = |_: &str| crate::checks::files::Probe::Missing;
    let full = config::resolve(&file, "full", &probe).unwrap();
    assert!(full.loopback && !full.network);
    assert_eq!(Net::of(&full), Net::Loopback);
    assert!(config::canonical(&full).contains("\"network\":\"loopback\""));
    let fast = config::resolve(&file, "fast", &probe).unwrap();
    assert!(!fast.loopback && !fast.network);
    assert!(config::canonical(&fast).contains("\"network\":false"));
    let top = r#"{"version":1,"sets":{"a":{}},"network":"loopback"}"#;
    let a = config::resolve(&config::parse(top).unwrap(), "a", &probe).unwrap();
    assert!(a.loopback);
    for bad in [r#""all""#, "1", "null"] {
        let text = format!(r#"{{"version":1,"sets":{{"a":{{"network":{bad}}}}}}}"#);
        assert!(config::parse(&text).is_err(), "{bad}");
        let text = format!(r#"{{"version":1,"sets":{{"a":{{}}}},"network":{bad}}}"#);
        assert!(config::parse(&text).is_err(), "{bad}");
    }
}

#[test]
fn a_step_whose_program_given_by_path_is_gone_fails() {
    let dir = temp("spawn");
    let s = set("fast", &["PATH"], &[("x", &["/no/such/program-nl"])]);
    let env = env_of(&dir, &[]);
    let step = run_step(&s, 0, &plan(&dir, false), &[], Duration::from_secs(5), &env);
    assert_eq!(step.verdict, Verdict::Fail);
    assert_eq!(step.exit, None);
    assert!(
        step.output.contains("/no/such/program-nl"),
        "{}",
        step.output
    );
}

#[cfg(unix)]
#[test]
fn a_failed_step_is_summed_up_by_its_exit_code() {
    let dir = temp("exit");
    let s = set(
        "fast",
        &["PATH"],
        &[(
            "python",
            &["/bin/sh", "-c", "echo Ran 2 tests; echo OK; exit 3"],
        )],
    );
    let env = env_of(&dir, &[]);
    let result = run_set(&s, &plan(&dir, false), &env, &|| Ok(()));
    assert_eq!(result.steps[0].exit, Some(3));
    assert_eq!(
        crate::checks::gate::summary(&result),
        "Checks failed: python failed (exit 3)"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_sandbox_with_loopback_lets_a_local_server_answer_and_nothing_else() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("loopback-run");
    let probe = "import socket,sys\ns=socket.socket()\ntry:\n s.bind(('127.0.0.1',0))\n s.listen(1)\n c=socket.create_connection(s.getsockname(),2)\nexcept PermissionError:\n sys.exit(7)\no=socket.socket()\no.settimeout(1)\ntry:\n o.connect(('192.0.2.1',9))\nexcept PermissionError:\n sys.exit(0)\nexcept OSError:\n sys.exit(8)\nsys.exit(9)";
    let mut s = set(
        "full",
        &["PATH"],
        &[("net", &["/usr/bin/python3", "-I", "-c", probe])],
    );
    let env = env_of(&dir, &[]);
    let shut = run_set(&s, &plan(&dir, true), &env, &|| Ok(()));
    assert_eq!(shut.steps[0].exit, Some(7), "{:?}", shut.steps[0]);
    s.loopback = true;
    let local = run_set(&s, &plan(&dir, true), &env, &|| Ok(()));
    assert_eq!(local.steps[0].exit, Some(0), "{:?}", local.steps[0]);
}

#[test]
fn only_a_bare_cargo_with_home_passed_gets_the_configured_folder() {
    let dir = temp("bare");
    let target = dir.join("cache/target");
    std::fs::create_dir_all(&target).unwrap();
    configure(&dir, &target.display().to_string());
    let env = env_of(&dir, &[]);
    let p = plan(&dir, true);
    let with_home = set("full", &["PATH", "HOME"], &[]);
    assert!(writable(&with_home, &["./cargo", "test"], &p, &env).is_empty());
    assert!(writable(&with_home, &["tools/cargo", "test"], &p, &env).is_empty());
    let no_home = set("full", &["PATH"], &[]);
    assert!(writable(&no_home, &["cargo", "test"], &p, &env).is_empty());
}

#[test]
fn a_configured_folder_inside_a_private_home_folder_is_refused() {
    let dir = temp("private");
    for inner in [
        ".ssh/target",
        "Library/target",
        ".claude/target",
        ".cargo/bin",
        ".rustup/x",
    ] {
        let target = dir.join("home").join(inner);
        std::fs::create_dir_all(&target).unwrap();
        configure(&dir, &target.display().to_string());
        let s = set("full", &["PATH", "HOME"], &[]);
        let env = env_of(&dir, &[]);
        assert!(
            writable(&s, &["cargo", "test"], &plan(&dir, true), &env).is_empty(),
            "{inner}"
        );
    }
}

#[test]
fn a_configured_folder_in_library_caches_is_granted_but_a_file_is_not() {
    let dir = temp("caches");
    let target = dir.join("home/Library/Caches/cargo-target");
    std::fs::create_dir_all(&target).unwrap();
    configure(&dir, &target.display().to_string());
    let s = set("full", &["PATH", "HOME"], &[]);
    let env = env_of(&dir, &[]);
    let p = plan(&dir, true);
    assert_eq!(
        writable(&s, &["cargo", "test"], &p, &env),
        vec![target.display().to_string()]
    );
    let file = dir.join("home/rc");
    std::fs::write(&file, "x").unwrap();
    configure(&dir, &file.display().to_string());
    assert!(writable(&s, &["cargo", "test"], &p, &env).is_empty());
}

#[test]
fn a_program_missing_from_the_path_is_one_that_could_not_run() {
    let dir = temp("missing");
    let s = set(
        "fast",
        &["PATH", "HOME"],
        &[("fmt", &["nl-no-such-tool-567", "--check"])],
    );
    let env = env_of(&dir, &[]);
    let done = run_step(&s, 0, &plan(&dir, true), &[], Duration::from_secs(5), &env);
    assert_eq!(done.verdict, Verdict::Error, "{done:?}");
    assert_eq!(done.exit, None);
    assert!(done.output.starts_with("couldn't run:"), "{done:?}");
    assert!(done.output.contains("nl-no-such-tool-567"), "{done:?}");
}

fn named(channel: &str) -> String {
    format!("{channel}-{}", host_triple().unwrap())
}

fn toolchain(dir: &Path, rustup: &str, name: &str) -> PathBuf {
    let bin = dir.join(rustup).join("toolchains").join(name).join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    bin
}

fn env_with(vars: Vec<(&'static str, String)>) -> impl Fn(&str) -> Option<String> {
    move |name: &str| {
        vars.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    }
}

#[test]
fn the_toolchain_comes_from_the_environment_then_the_project_file() {
    let dir = temp("toolchain");
    let home = dir.join("home");
    let first = toolchain(&dir, "home/.rustup", &named("1.80.0"));
    let pinned = toolchain(&dir, "home/.rustup", &named("1.99.1"));
    let project = dir.join("project");
    std::fs::write(
        project.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.99.1\"\ncomponents = [\"clippy\"]\n",
    )
    .unwrap();
    let plain = env_with(vec![("PATH", "/usr/bin:/bin".to_string())]);
    let path = tool_path(&plain, Some(&home), &project);
    assert!(path.contains(&pinned.display().to_string()), "{path}");
    assert!(!path.contains(&first.display().to_string()), "{path}");
    let chosen = env_with(vec![
        ("PATH", "/usr/bin:/bin".to_string()),
        ("RUSTUP_TOOLCHAIN", "1.80.0".to_string()),
    ]);
    let path = tool_path(&chosen, Some(&home), &project);
    assert!(path.contains(&first.display().to_string()), "{path}");
    assert!(!path.contains(&pinned.display().to_string()), "{path}");
}

#[test]
fn no_toolchain_folder_is_added_when_none_is_named_or_the_named_one_is_absent() {
    let dir = temp("toolchain-none");
    let home = dir.join("home");
    let other = toolchain(&dir, "home/.rustup", &named("1.80.0"));
    let project = dir.join("project");
    let env = env_with(vec![("PATH", "/usr/bin:/bin".to_string())]);
    let path = tool_path(&env, Some(&home), &project);
    assert!(!path.contains(&other.display().to_string()), "{path}");
    std::fs::write(
        project.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.99.1\"\n",
    )
    .unwrap();
    let path = tool_path(&env, Some(&home), &project);
    assert!(!path.contains(&other.display().to_string()), "{path}");
    assert!(!path.contains("toolchains"), "{path}");
}

#[test]
fn the_toolchain_folder_is_picked_by_exact_name_never_by_prefix() {
    let dir = temp("toolchain-exact");
    let home = dir.join("home");
    let project = dir.join("project");
    let dated = toolchain(
        &dir,
        "home/.rustup",
        "nightly-2025-01-01-aarch64-apple-darwin",
    );
    let other_host = toolchain(&dir, "home/.rustup", "nightly-riscv64gc-unknown-linux-gnu");
    let env = env_with(vec![("PATH", "/usr/bin:/bin".to_string())]);
    std::fs::write(
        project.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"nightly\"\n",
    )
    .unwrap();
    let path = tool_path(&env, Some(&home), &project);
    assert!(!path.contains(&dated.display().to_string()), "{path}");
    assert!(!path.contains(&other_host.display().to_string()), "{path}");
    let right = toolchain(&dir, "home/.rustup", &named("nightly"));
    let path = tool_path(&env, Some(&home), &project);
    assert!(path.contains(&right.display().to_string()), "{path}");
    let exact = toolchain(&dir, "home/.rustup", "custom");
    let chosen = env_with(vec![
        ("PATH", "/usr/bin:/bin".to_string()),
        ("RUSTUP_TOOLCHAIN", "custom".to_string()),
    ]);
    let path = tool_path(&chosen, Some(&home), &project);
    assert!(path.contains(&exact.display().to_string()), "{path}");
}

#[test]
fn the_channel_is_what_sits_between_the_first_pair_of_quotes() {
    let dir = temp("toolchain-quotes");
    let home = dir.join("home");
    let project = dir.join("project");
    let pinned = toolchain(&dir, "home/.rustup", &named("1.99.1"));
    let env = env_with(vec![("PATH", "/usr/bin:/bin".to_string())]);
    for line in [
        "channel = \"1.99.1\"  # pin",
        "channel = '1.99.1' # pin",
        "channel=\"1.99.1\"",
        "channel = 1.99.1 # pin",
    ] {
        std::fs::write(
            project.join("rust-toolchain.toml"),
            format!("[toolchain]\n{line}\n"),
        )
        .unwrap();
        let path = tool_path(&env, Some(&home), &project);
        assert!(
            path.contains(&pinned.display().to_string()),
            "{line}: {path}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_project_script_that_fails_to_start_is_a_failure_sandboxed_or_not() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("bad-script");
    let project = dir.join("project");
    let broken = project.join("broken.sh");
    std::fs::write(&broken, "#!/no/such/interpreter-nl\n").unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    let s = set("fast", &["PATH"], &[("x", &["./broken.sh"])]);
    let env = env_of(&dir, &[]);
    for sandbox in [false, true] {
        if sandbox && !sandbox_available() {
            continue;
        }
        let done = run_step(
            &s,
            0,
            &plan(&dir, sandbox),
            &[],
            Duration::from_secs(10),
            &env,
        );
        assert_eq!(done.verdict, Verdict::Fail, "sandbox {sandbox}: {done:?}");
    }
}

#[test]
fn rustup_home_and_cargo_home_are_honoured() {
    let dir = temp("toolchain-homes");
    let home = dir.join("home");
    let elsewhere = toolchain(&dir, "elsewhere/rustup", &named("1.99.1"));
    let home_one = toolchain(&dir, "home/.rustup", &named("1.99.1"));
    let project = dir.join("project");
    let env = env_with(vec![
        ("PATH", "/usr/bin:/bin".to_string()),
        ("RUSTUP_TOOLCHAIN", "1.99.1".to_string()),
        (
            "RUSTUP_HOME",
            dir.join("elsewhere/rustup").display().to_string(),
        ),
        (
            "CARGO_HOME",
            dir.join("elsewhere/cargo").display().to_string(),
        ),
    ]);
    let path = tool_path(&env, Some(&home), &project);
    assert!(path.contains(&elsewhere.display().to_string()), "{path}");
    assert!(!path.contains(&home_one.display().to_string()), "{path}");
    let cargo_bin = dir.join("elsewhere/cargo/bin").display().to_string();
    assert!(path.contains(&cargo_bin), "{path}");
    assert!(
        !path.contains(&home.join(".cargo/bin").display().to_string()),
        "{path}"
    );
}

#[cfg(unix)]
#[test]
fn only_absolute_path_entries_are_kept_and_a_planted_tool_is_not_found() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("relative-path");
    let project = dir.join("project");
    let planted = project.join("nl-planted-567");
    std::fs::write(&planted, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = env_with(vec![("PATH", ".:bin:/usr/bin:/bin".to_string())]);
    let path = tool_path(&env, None, &project);
    assert_eq!(path, "/usr/bin:/bin");
    let s = set("fast", &["PATH"], &[("x", &["nl-planted-567"])]);
    let done = run_step(&s, 0, &plan(&dir, false), &[], Duration::from_secs(5), &env);
    assert_eq!(done.verdict, Verdict::Error, "{done:?}");
    assert!(done.output.starts_with("couldn't run:"), "{done:?}");
}

#[cfg(unix)]
#[test]
fn a_tool_in_the_cargo_bin_folder_is_found_though_the_daemon_path_lacks_it() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("cargo-bin");
    let bin = dir.join("home/.cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let tool = bin.join("nl-fake-cargo-567");
    std::fs::write(&tool, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    let s = set(
        "fast",
        &["PATH", "HOME"],
        &[("fmt", &["nl-fake-cargo-567"])],
    );
    let env = env_of(&dir, &[]);
    let done = run_step(
        &s,
        0,
        &plan(&dir, false),
        &[],
        Duration::from_secs(10),
        &env,
    );
    assert_eq!(done.verdict, Verdict::Pass, "{done:?}");
    let argv = vec!["nl-fake-cargo-567".to_string()];
    let cmd = command(&s, &argv, &plan(&dir, true), &[], &env);
    let path = cmd
        .get_envs()
        .find(|(k, _)| *k == "PATH")
        .and_then(|(_, v)| v)
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_string();
    assert!(path.contains(&bin.display().to_string()), "{path}");
    assert!(path.starts_with("/usr/bin:/bin"), "{path}");
}

fn env_set(cmd: &Command, name: &str) -> Option<String> {
    cmd.get_envs()
        .find(|(key, _)| *key == name)
        .and_then(|(_, value)| value)
        .map(|value| value.to_string_lossy().into_owned())
}

#[test]
fn checks_after_a_job_build_in_the_jobs_own_folder() {
    let dir = temp("job-build");
    let configured = dir.join("cache/configured");
    let own = dir.join("cache/own");
    std::fs::create_dir_all(&configured).unwrap();
    std::fs::create_dir_all(&own).unwrap();
    configure(&dir, &configured.display().to_string());
    let env = env_of(&dir, &[]);
    let s = set("full", &["PATH", "HOME"], &[]);
    let mut p = plan(&dir, true);
    let run =
        |set: &ResolvedSet, p: &RunPlan, argv: &[&str], env: &dyn Fn(&str) -> Option<String>| {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            command(set, &argv, p, &[], env)
        };
    let plain = run(&s, &p, &["cargo", "test"], &env);
    assert_eq!(env_set(&plain, "CARGO_INCREMENTAL").as_deref(), Some("0"));
    assert_eq!(env_set(&plain, "CARGO_TARGET_DIR"), None);
    p.build = Some(own.clone());
    let built = run(&s, &p, &["cargo", "test"], &env);
    let shown = own.display().to_string();
    assert_eq!(env_set(&built, "CARGO_TARGET_DIR"), Some(shown.clone()));
    assert_eq!(env_set(&built, "CARGO_INCREMENTAL").as_deref(), Some("0"));
    assert_eq!(writable(&s, &["cargo", "test"], &p, &env), vec![shown]);
    let script = run(&s, &p, &["python3", "tools/x.py"], &env);
    assert_eq!(env_set(&script, "CARGO_TARGET_DIR"), None);
    assert_eq!(env_set(&script, "CARGO_INCREMENTAL"), None);
    let passing = set("full", &["PATH", "HOME", "CARGO_TARGET_DIR"], &[]);
    let chosen = configured.display().to_string();
    let env = env_of(&dir, &[("CARGO_TARGET_DIR", chosen.clone())]);
    let kept = run(&passing, &p, &["cargo", "test"], &env);
    assert_eq!(env_set(&kept, "CARGO_TARGET_DIR"), Some(chosen));
    let env = env_of(&dir, &[]);
    std::fs::remove_file(dir.join("home/.cargo/config.toml")).unwrap();
    let unshared = run(&s, &p, &["cargo", "test"], &env);
    assert_eq!(env_set(&unshared, "CARGO_TARGET_DIR"), None);
    configure(&dir, &configured.display().to_string());
    p.build = Some(dir.join("missing"));
    let gone = run(&s, &p, &["cargo", "test"], &env);
    assert_eq!(env_set(&gone, "CARGO_TARGET_DIR"), None);
}

#[path = "build_folder_tests.rs"]
mod build_folder;
