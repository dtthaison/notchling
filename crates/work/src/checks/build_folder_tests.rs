use super::*;

const CARGO_TEST: [&str; 2] = ["cargo", "test"];

#[cfg(unix)]
fn fake_cargo(dir: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("home/.cargo/bin");
    std::fs::create_dir_all(&bin).unwrap();
    let tool = bin.join("cargo");
    std::fs::write(&tool, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn run(s: &ResolvedSet, p: &RunPlan, env: &dyn Fn(&str) -> Option<String>) -> StepResult {
    run_step(s, 0, p, &[], Duration::from_secs(10), env)
}

#[cfg(unix)]
fn cargo_set(name: &str, pass: &[&str]) -> ResolvedSet {
    set(name, pass, &[("test", &CARGO_TEST)])
}

#[cfg(unix)]
#[test]
fn a_missing_configured_folder_is_made_for_a_run_and_may_be_written() {
    let dir = temp("made");
    let target = dir.join("cache/deep/target");
    fake_cargo(&dir, "exit 0");
    configure(&dir, &target.display().to_string());
    let s = cargo_set("full", &["PATH", "HOME"]);
    let env = env_of(&dir, &[]);
    let p = plan(&dir, true);
    assert!(writable(&s, &CARGO_TEST, &p, &env).is_empty());
    assert!(!dir.join("cache").exists(), "reading a plan made it");
    run(&s, &p, &env);
    assert!(target.is_dir());
    assert!(target.join("CACHEDIR.TAG").is_file());
    assert_eq!(
        writable(&s, &CARGO_TEST, &p, &env),
        vec![target.display().to_string()]
    );
}

#[cfg(unix)]
#[test]
fn a_missing_folder_a_passed_variable_names_is_made_too() {
    let dir = temp("made-env");
    let chosen = dir.join("cache/chosen");
    fake_cargo(&dir, "exit 0");
    let s = cargo_set("full", &["PATH", "HOME", "CARGO_TARGET_DIR"]);
    let env = env_of(&dir, &[("CARGO_TARGET_DIR", chosen.display().to_string())]);
    let p = plan(&dir, true);
    run(&s, &p, &env);
    assert!(chosen.is_dir());
    assert_eq!(
        writable(&s, &CARGO_TEST, &p, &env),
        vec![chosen.display().to_string()]
    );
}

#[cfg(unix)]
#[test]
fn a_missing_job_folder_stays_ignored_while_the_configured_one_is_made() {
    let dir = temp("made-job");
    let target = dir.join("cache/target");
    let own = dir.join("cache/own");
    fake_cargo(&dir, "exit 0");
    configure(&dir, &target.display().to_string());
    let s = cargo_set("full", &["PATH", "HOME"]);
    let env = env_of(&dir, &[]);
    let mut p = plan(&dir, true);
    p.build = Some(own.clone());
    run(&s, &p, &env);
    assert!(target.is_dir());
    assert!(!own.exists());
    assert_eq!(
        writable(&s, &CARGO_TEST, &p, &env),
        vec![target.display().to_string()]
    );
}

#[cfg(unix)]
#[test]
fn a_missing_folder_is_left_alone_when_nothing_would_be_built_in_it() {
    let dir = temp("unused");
    let target = dir.join("cache/target");
    fake_cargo(&dir, "exit 0");
    configure(&dir, &target.display().to_string());
    let env = env_of(&dir, &[]);
    let sandboxed = plan(&dir, true);
    let pass = ["PATH", "HOME"];
    run(&cargo_set("repro", &pass), &sandboxed, &env);
    run(&cargo_set("full", &pass), &plan(&dir, false), &env);
    run(&cargo_set("full", &["PATH"]), &sandboxed, &env);
    let other = set("full", &pass, &[("test", &["true"])]);
    run(&other, &sandboxed, &env);
    assert!(!dir.join("cache").exists());
}

#[cfg(unix)]
fn assert_refused(dir: &Path, wanted: &Path, unmade: &Path) {
    let pass = ["PATH", "HOME", "CARGO_TARGET_DIR"];
    let s = cargo_set("full", &pass);
    let p = plan(dir, true);
    let shown = wanted.display().to_string();
    for chosen in [false, true] {
        let env = if chosen {
            env_of(dir, &[("CARGO_TARGET_DIR", shown.clone())])
        } else {
            configure(dir, &shown);
            env_of(dir, &[])
        };
        run(&s, &p, &env);
        assert!(!unmade.exists(), "made {shown}, by variable: {chosen}");
        assert!(
            writable(&s, &CARGO_TEST, &p, &env).is_empty(),
            "writable {shown}, by variable: {chosen}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_missing_folder_under_a_guarded_folder_is_neither_made_nor_writable() {
    let dir = temp("guarded-missing");
    fake_cargo(&dir, "exit 0");
    let home = dir.join("home");
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::create_dir_all(dir.join("cache")).unwrap();
    for inner in [
        ".ssh/target",
        ".codex/target",
        ".claude/a/b",
        ".cargo/target",
        "Library/target",
    ] {
        let target = home.join(inner);
        assert_refused(&dir, &target, &target);
    }
    assert_refused(
        &dir,
        &dir.join("cache/gone/../../home/.ssh/dots"),
        &home.join(".ssh/dots"),
    );
    assert_refused(
        &dir,
        &dir.join("cache/../home/.ssh/dots"),
        &home.join(".ssh/dots"),
    );
    assert!(!dir.join("cache/gone").exists());
}

#[cfg(unix)]
#[test]
fn a_missing_folder_reached_through_a_link_is_neither_made_nor_writable() {
    use std::os::unix::fs::symlink;
    let dir = temp("linked-missing");
    fake_cargo(&dir, "exit 0");
    let ssh = dir.join("home/.ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    symlink(&ssh, dir.join("linked")).unwrap();
    assert_refused(&dir, &dir.join("linked/target"), &ssh.join("target"));
    symlink(ssh.join("later"), dir.join("dangling")).unwrap();
    assert_refused(&dir, &dir.join("dangling/target"), &ssh.join("later"));
}

#[cfg(unix)]
#[test]
fn a_missing_folder_inside_the_projects_git_is_neither_made_nor_writable() {
    let dir = temp("git-missing");
    fake_cargo(&dir, "exit 0");
    for inner in [".git/target", ".git/a/b", ".notchling/target"] {
        let target = dir.join("project").join(inner);
        assert_refused(&dir, &target, &target);
    }
}

#[cfg(unix)]
#[test]
fn a_missing_folder_that_cannot_be_made_is_not_granted() {
    let dir = temp("unmakeable");
    fake_cargo(&dir, "exit 0");
    std::fs::write(dir.join("file"), "x").unwrap();
    assert_refused(&dir, &dir.join("file/target"), &dir.join("file/target"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_run_whose_build_folder_is_gone_passes_in_the_real_sandbox() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("made-run");
    let target = dir.join("cache/target");
    let shown = target.display().to_string();
    fake_cargo(
        &dir,
        &format!("set -e\nmkdir -p '{shown}/debug'\necho ok > '{shown}/debug/out'"),
    );
    configure(&dir, &shown);
    let env = env_of(&dir, &[]);
    let s = cargo_set("full", &["PATH", "HOME"]);
    let done = run(&s, &plan(&dir, true), &env);
    assert_eq!(done.verdict, Verdict::Pass, "{done:?}");
    assert!(target.join("debug/out").is_file());
}
