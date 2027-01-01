use super::*;
use crate::checks::clear::remove_tree;
use crate::checks::config::{ResolvedSet, REPRO, REPRO_FETCH};
use crate::checks::runner::{command, RunPlan, SANDBOX_EXEC};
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
    left_by(boxed(root, rules, LEAVE))
}

fn left_by(mut child: Child) -> u32 {
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(child.wait().unwrap().success());
    line.trim().parse().unwrap()
}

fn only(pid: u32) -> Pids {
    Pids::of(move || vec![pid])
}

fn found(root: &Path, pid: u32) -> Vec<u32> {
    let all = boxed_in(root, &only(pid));
    all.into_iter().map(|(pid, _)| pid).collect()
}

fn unmarked(root: &Path) -> PathBuf {
    root.join(&mark_names().refused)
}

fn end(pid: u32, ident: Ident) {
    kill_if_same(pid, ident);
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
    let (ident, _) = ident_of(pid).unwrap();
    let places = crate::checks::procs::places_of(pid);
    assert!(places.iter().all(|p| !p.starts_with(&own)), "{places:?}");
    let (elsewhere, here, before) = (found(&other, pid), found(&own, pid), alive(pid));
    let left = end_boxed(&own, &only(pid));
    let after = alive(pid);
    end(pid, ident);
    assert!(elsewhere.is_empty());
    assert_eq!(here, [pid]);
    assert!(before && !after);
    assert_eq!(left, 0);
}

#[test]
fn a_box_that_may_hold_sockets_of_its_own_is_still_found() {
    let own = root("sockets");
    let rules = format!(
        "{}(allow system-socket (socket-domain AF_UNIX))
(allow network-bind (local unix-socket (subpath (param \"MARK\"))))
(allow network-outbound (remote unix-socket (subpath (param \"MARK\"))))\n",
        marked_rules()
    );
    let pid = left_behind(&own, &rules);
    let (ident, _) = ident_of(pid).unwrap();
    let (here, before) = (found(&own, pid), alive(pid));
    let left = end_boxed(&own, &only(pid));
    let after = alive(pid);
    end(pid, ident);
    assert_eq!(here, [pid]);
    assert!(before && !after);
    assert_eq!(left, 0);
}

#[test]
fn a_process_in_another_programs_sandbox_is_never_found() {
    let own = root("others");
    let pid = left_behind(&own, "(version 1)(allow default)(deny network*)");
    let (ident, _) = ident_of(pid).unwrap();
    let mut seen = vec![found(&own, pid)];
    std::fs::remove_dir(unmarked(&own)).unwrap();
    seen.push(found(&own, pid));
    std::os::unix::fs::symlink(mark_of(&own), unmarked(&own)).unwrap();
    seen.push(found(&own, pid));
    let kept = alive(pid);
    end(pid, ident);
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

#[test]
fn a_sandbox_that_only_hides_hidden_files_is_not_taken_for_a_box() {
    let own = root("hides");
    let rules = "(version 1)(allow default)(deny network*)(deny file-read* (regex #\"/\\.[^/]+\"))";
    let pid = left_behind(&own, rules);
    let (ident, _) = ident_of(pid).unwrap();
    let seen = found(&own, pid);
    end(pid, ident);
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn the_marks_have_plain_random_names_and_nothing_tells_them_apart() {
    let (one, two) = (MarkNames::random(), MarkNames::random());
    assert!(one.plain() && two.plain());
    assert_ne!(one.read, two.read);
    assert_ne!(one.refused, two.refused);
    assert_eq!(mark_names(), mark_names());
    let own = root("names");
    for name in [&mark_names().read, &mark_names().refused] {
        assert!(own.join(name).is_dir());
        assert!(!name.starts_with('.') && !name.contains("mark"), "{name}");
    }
}

#[test]
fn a_program_left_by_an_earlier_daemon_is_found_by_its_marks_and_they_go_after_it() {
    let own = root("earlier");
    let before = MarkNames::random();
    before.make_in(&own).unwrap();
    keep_marks(&own, &[before.clone(), mark_names().clone()]).unwrap();
    let rules = format!(
        "{}(allow file-read* (subpath \"{}\"))\n",
        super::rules(),
        own.join(&before.read).display()
    );
    let pid = left_behind(&own, &rules);
    let (ident, _) = ident_of(pid).unwrap();
    let seen = found(&own, pid);
    let left = end_boxed(&own, &only(pid));
    let after = alive(pid);
    end(pid, ident);
    assert_eq!(seen, [pid]);
    assert_eq!(left, 0);
    assert!(!after);
    assert_eq!(marks_in(&own), [mark_names().clone()]);
    assert!(!own.join(&before.read).exists() && !own.join(&before.refused).exists());
}

#[test]
fn a_reproduction_left_running_is_found_by_the_marks_of_its_root() {
    for name in [REPRO, REPRO_FETCH] {
        let (own, other) = (root(name), root(&format!("{name}-other")));
        let run = own.join("run-1");
        for folder in ["project", "tmp"] {
            std::fs::create_dir_all(run.join(folder)).unwrap();
        }
        let mut plan =
            RunPlan::new(run.join("project"), run.join("tmp")).in_own_folders(Pids::of(Vec::new));
        plan.marks = Some(own.clone());
        let argv = ["/usr/bin/perl", "-e", LEAVE].map(String::from);
        let set = ResolvedSet {
            name: name.into(),
            budget_seconds: 60,
            steps: Vec::new(),
            env_pass: Vec::new(),
            network: false,
            loopback: false,
            writes: Vec::new(),
            scripts: Default::default(),
            ci: Default::default(),
        };
        let mut cmd = command(&set, &argv, &plan, &[], &|_| None);
        let pid = left_by(cmd.stdout(Stdio::piped()).spawn().unwrap());
        let (ident, _) = ident_of(pid).unwrap();
        let (here, elsewhere) = (found(&own, pid), found(&other, pid));
        let left = end_boxed(&own, &only(pid));
        let after = alive(pid);
        end(pid, ident);
        assert_eq!(here, [pid], "{name}");
        assert!(elsewhere.is_empty(), "{name}");
        assert!(left == 0 && !after, "{name}");
    }
}

#[test]
fn a_changed_marks_file_names_no_folder_outside() {
    let own = root("odd-marks");
    let odd = MarkNames {
        read: "../other".into(),
        refused: "x".repeat(NAME_CHARS),
    };
    keep_marks(&own, &[odd]).unwrap();
    assert!(marks_in(&own).is_empty());
}
