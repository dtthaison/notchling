use super::*;
use std::path::PathBuf;

struct Fake(Option<Space>);

impl FreeSpace for Fake {
    fn space(&self, _path: &Path) -> Option<Space> {
        self.0
    }
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn space(free_gb: u64) -> Space {
    Space {
        free: free_gb * GB,
        total: 500 * GB,
    }
}

fn root() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("settings.json");
    (dir, settings)
}

#[test]
fn a_write_job_under_the_threshold_is_refused_as_busy_with_a_retry() {
    let (dir, settings) = root();
    let failure = write_refusal(
        &args(&["codex", "--write", "--", "build it"]),
        dir.path(),
        dir.path(),
        &settings,
        &Fake(Some(space(12))),
    )
    .unwrap();
    assert_eq!(failure.exit, contract::BUSY);
    assert_eq!(failure.code, "busy");
    assert_eq!(failure.reason, "busy");
    assert_eq!(failure.retry_after_ms, Some(RETRY_AFTER_MS));
    assert!(!failure.message.contains("12"));
    let human = failure.human.unwrap();
    assert!(human.contains("12 GB"), "{human}");
    assert!(human.contains("40 GB"), "{human}");
}

#[test]
fn a_write_job_with_room_starts() {
    let (dir, settings) = root();
    let refused = write_refusal(
        &args(&["codex", "--write", "--", "build it"]),
        dir.path(),
        dir.path(),
        &settings,
        &Fake(Some(space(41))),
    );
    assert_eq!(refused, None);
}

#[test]
fn a_read_only_job_never_checks_the_disk() {
    let (dir, settings) = root();
    let refused = write_refusal(
        &args(&["codex", "--", "read it"]),
        dir.path(),
        dir.path(),
        &settings,
        &Fake(Some(space(1))),
    );
    assert_eq!(refused, None);
}

#[test]
fn an_unreadable_disk_does_not_block() {
    let (dir, settings) = root();
    let refused = write_refusal(
        &args(&["codex", "--write", "--", "build it"]),
        dir.path(),
        dir.path(),
        &settings,
        &Fake(None),
    );
    assert_eq!(refused, None);
}

#[test]
fn the_thresholds_come_from_settings() {
    let (dir, settings) = root();
    let mut store = Settings::open(&settings).unwrap();
    store.set(DISK_MIN_FREE_FOR_WRITE, json!(10)).unwrap();
    store.set(DISK_WARN_FREE, json!(5)).unwrap();
    let thresholds = Thresholds::read(&settings);
    assert_eq!(
        thresholds,
        Thresholds {
            write_gb: 10,
            warn_gb: 5,
            pause_gb: 10
        }
    );
    let refused = write_refusal(
        &args(&["codex", "--write", "--", "build it"]),
        dir.path(),
        dir.path(),
        &settings,
        &Fake(Some(space(12))),
    );
    assert_eq!(refused, None);
}

#[test]
fn missing_settings_use_the_defaults() {
    let (_dir, settings) = root();
    assert_eq!(Thresholds::read(&settings), Thresholds::default());
    assert_eq!(Thresholds::default().write_gb, 40);
    assert_eq!(Thresholds::default().warn_gb, 30);
}

#[test]
fn the_status_names_free_total_and_thresholds() {
    let value = status(Path::new("/data"), Some(space(25)), Thresholds::default());
    assert_eq!(value["freeGb"], 25);
    assert_eq!(value["totalGb"], 500);
    assert_eq!(value["free"], 25 * GB);
    assert_eq!(value["writeMinFreeGb"], 40);
    assert_eq!(value["warnFreeGb"], 30);
    assert_eq!(value["pauseFreeGb"], 10);
    assert_eq!(value["blocksWrite"], true);
    assert_eq!(value["warns"], true);
    let lines = status_lines(&value);
    assert_eq!(lines.len(), 4);
    assert!(lines[0].contains("25 GB of 500 GB"), "{}", lines[0]);
}

#[test]
fn an_unknown_status_says_so() {
    let value = status(Path::new("/data"), None, Thresholds::default());
    assert!(value["freeGb"].is_null());
    assert!(value["warns"].is_null());
    assert_eq!(status_lines(&value)[0], words::status_unknown());
}

#[test]
fn the_daemon_watches_the_disk_unless_the_environment_turns_it_off() {
    use std::ffi::OsStr;
    assert!(daemon_probe(None).is_some());
    assert!(daemon_probe(Some(OsStr::new("on"))).is_some());
    assert!(daemon_probe(Some(OsStr::new("off"))).is_none());
}

#[test]
fn the_pause_threshold_is_the_setting_and_defaults_to_ten() {
    let (dir, settings) = root();
    assert_eq!(Thresholds::read(&settings).pause_gb, 10);
    let mut store = Settings::open(&settings).unwrap();
    store.set(DISK_PAUSE_FREE, json!(20)).unwrap();
    let thresholds = Thresholds::read(&settings);
    assert_eq!(thresholds.pause_gb, 20);
    assert!(thresholds.pauses(space(19)));
    assert!(!thresholds.pauses(space(20)));
    drop(dir);
}

#[test]
fn a_write_job_in_a_cargo_folder_is_recorded_and_a_read_only_job_is_not() {
    let (dir, _settings) = root();
    let data = dir.path().join("data");
    let project = dir.path().join("project");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::write(project.join("Cargo.toml"), "[package]\n").unwrap();
    assert!(!note_write_job(
        &args(&["codex", "--", "read it"]),
        &project,
        dir.path(),
        &data
    ));
    assert!(folders::read_all(&data).is_empty());
    assert!(note_write_job(
        &args(&["codex", "--write", "--", "build it"]),
        &project,
        dir.path(),
        &data
    ));
    let found = folders::read_all(&data);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].worktree,
        std::fs::canonicalize(&project)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    );
    assert_eq!(found[0].jobs[0].pid, std::process::id());
}

#[test]
fn a_write_job_outside_a_cargo_folder_records_nothing() {
    let (dir, _settings) = root();
    let data = dir.path().join("data");
    assert!(!note_write_job(
        &args(&["codex", "--write", "--", "build it"]),
        dir.path(),
        dir.path(),
        &data
    ));
    assert!(folders::read_all(&data).is_empty());
}
