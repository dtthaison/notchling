use super::*;

const QUIET: &str = "c0ffee00-1111-4222-8333-444455556666";
const ENDED: &str = "c0ffee00-1111-4222-8333-444455557777";

fn row(id: &str, running: bool) -> Row {
    Row {
        id: id.to_string(),
        title: id.to_string(),
        folder: "/work/app".to_string(),
        modified: 0.0,
        running,
        steps: None,
    }
}

fn running(rows: &[Row]) -> Vec<&str> {
    rows.iter()
        .filter(|row| row.running)
        .map(|row| row.id.as_str())
        .collect()
}

fn holding(ids: &[&str]) -> Held {
    let ids: HashSet<String> = ids.iter().map(|id| id.to_string()).collect();
    Arc::new(move || Some(ids.clone()))
}

#[test]
fn a_running_row_no_program_holds_has_ended_and_a_quiet_one_that_is_held_has_not() {
    let rows = vec![row(QUIET, true), row(ENDED, true), row("idle", false)];
    let left = without_ended(rows, &holding(&[QUIET, "idle"]));
    assert_eq!(running(&left), [QUIET]);
    assert_eq!(left.len(), 3);
}

#[test]
fn a_look_that_fails_ends_nothing() {
    let rows = without_ended(vec![row(QUIET, true)], &Programs::unknown().cli);
    assert_eq!(running(&rows), [QUIET]);
}

#[test]
fn the_programs_are_looked_at_only_when_a_row_says_it_runs() {
    let never: Held = Arc::new(|| panic!("nothing runs"));
    assert_eq!(without_ended(vec![row("idle", false)], &never).len(), 1);
}

#[test]
fn a_program_holds_the_sessions_whose_files_it_has_open() {
    let base = std::env::temp_dir();
    let root = &base.join("agy");
    let files = |paths: &[&str]| Some(paths.iter().map(|p| base.join(p)).collect::<Vec<_>>());
    let one = files(&[
        "null",
        "agy/brain/one",
        "agy/brain/one/.system_generated/logs/transcript.jsonl",
        "agy/conversations/two.db-wal",
        "agy/conversation_summaries.db",
        "work/brain/three",
    ]);
    let bare = files(&["null"]);
    let ids = |ids: &[&str]| Some(ids.iter().map(|id| id.to_string()).collect::<HashSet<_>>());
    let all = [one.clone(), bare.clone()];
    assert_eq!(held_in(root, all.into_iter(), true), ids(&["one", "two"]));
    assert_eq!(held_in(root, [].into_iter(), false), ids(&[]));
    assert_eq!(held_in(root, [one.clone(), None].into_iter(), true), None);
    let hidden = [one, bare];
    assert_eq!(held_in(root, hidden.into_iter(), false), None);
}

#[test]
fn the_app_is_known_by_its_own_processes() {
    for name in ["Antigravity", "Antigravity Hel", "language_server_"] {
        assert!(is_app(name), "{name}");
    }
    for name in ["agy", "node", "notchling"] {
        assert!(!is_app(name), "{name}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn the_agy_notchling_itself_holds_does_not_make_a_session_run() {
    let home = tempfile::tempdir().unwrap();
    let layout = Layout {
        claude_dir: home.path().join(".claude"),
        data_dir: home.path().join("data"),
        socket: home.path().join("s"),
        socket_given: false,
        fixture: false,
    };
    let root = layout.antigravity_dir();
    let brain = root.join("brain").join(QUIET);
    std::fs::create_dir_all(&brain).unwrap();
    let agy = home.path().join("agy");
    std::fs::copy("/bin/sleep", &agy).unwrap();
    let daemon = Programs::for_layout(&layout).cli;
    let anyone = Programs::of_this_machine(&root).cli;
    let holds = |held: &Held| held().is_some_and(|ids| ids.contains(QUIET));
    let mut child = std::process::Command::new(&agy)
        .arg("60")
        .stdin(std::fs::File::open(&brain).unwrap())
        .spawn()
        .unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !holds(&anyone) && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (seen, own) = (holds(&anyone), holds(&daemon));
    let _ = child.kill();
    let _ = child.wait();
    assert!(seen);
    assert!(!own);
}

#[cfg(target_os = "macos")]
#[test]
fn a_live_agy_holds_its_session_until_it_ends() {
    let dir = tempfile::tempdir().unwrap();
    let brain = dir.path().join("brain").join(QUIET);
    std::fs::create_dir_all(&brain).unwrap();
    let agy = dir.path().join("agy");
    std::fs::copy("/bin/sleep", &agy).unwrap();
    let held = Programs::of_this_machine(dir.path()).cli;
    let holds = || held().is_some_and(|ids| ids.contains(QUIET));
    let mut child = std::process::Command::new(&agy)
        .arg("60")
        .stdin(std::fs::File::open(&brain).unwrap())
        .spawn()
        .unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !holds() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let seen = holds();
    let _ = child.kill();
    let _ = child.wait();
    assert!(seen);
    assert!(!holds());
}
