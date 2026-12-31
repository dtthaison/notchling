use super::*;
use crate::checks::clear::remove_tree;
use crate::checks::runner::SANDBOX_EXEC;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

const LEAVE: &str =
    "use POSIX; exit 0 if fork; setsid; chdir '/'; $| = 1; print \"$$\\n\"; close STDOUT; sleep 60";

fn root(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-box-{name}-{}", std::process::id())),
    );
    let _ = remove_tree(&dir);
    make_marks(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn boxed(root: &Path, rules: &str, script: &str) -> Child {
    Command::new(SANDBOX_EXEC)
        .arg("-D")
        .arg(format!("MARK={}", mark_of(root).display()))
        .args(["-p", rules, "/usr/bin/perl", "-e", script])
        .current_dir(mark_of(root))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

fn left_behind(root: &Path, rules: &str) -> u32 {
    let mut child = boxed(root, rules, LEAVE);
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(child.wait().unwrap().success());
    line.trim().parse().unwrap()
}

fn found(root: &Path) -> Vec<u32> {
    boxed_in(root).into_iter().map(|(pid, _)| pid).collect()
}

fn alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn marked_rules() -> String {
    format!(
        "{}(allow file-read* (subpath (param \"MARK\")))\n",
        super::rules()
    )
}

#[test]
fn a_detached_process_of_a_box_is_found_by_its_sandbox_and_not_by_its_folder() {
    let own = root("left");
    let other = root("other");
    let pid = left_behind(&own, &marked_rules());
    let places = crate::checks::procs::places_of(pid);
    assert!(places.iter().all(|p| !p.starts_with(&own)), "{places:?}");
    assert!(found(&other).is_empty());
    assert_eq!(found(&own), [pid]);
    assert!(alive(pid));
    assert_eq!(end_boxed(&own), 0);
    assert!(!alive(pid));
}

#[test]
fn a_process_in_another_programs_sandbox_is_never_found() {
    let own = root("others");
    let pid = left_behind(&own, "(version 1)(allow default)(deny network*)");
    let mut seen = vec![found(&own)];
    std::fs::remove_dir(own.join(UNMARKED)).unwrap();
    seen.push(found(&own));
    std::os::unix::fs::symlink(mark_of(&own), own.join(UNMARKED)).unwrap();
    seen.push(found(&own));
    let kept = alive(pid);
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    assert!(kept);
    assert!(seen.iter().all(Vec::is_empty), "{seen:?}");
}

#[test]
fn the_box_starts_from_nothing_and_names_a_reason_for_every_service() {
    let rules = super::rules();
    assert!(rules.contains("(deny default)"));
    assert!(!rules.contains("(allow default)"));
    assert!(rules.contains("(allow signal (target same-sandbox))"));
    for never in [
        "job-creation",
        "user-preference",
        "/Volumes",
        "network-outbound",
    ] {
        assert!(!rules.contains(never), "{never}");
    }
    assert_eq!(rules.matches("mach-lookup").count(), SERVICES.len());
    assert!(SERVICES.iter().all(|s| !s.why.is_empty()));
}
