use super::*;
use crate::sessions::testutil::TempDir;
use serde_json::json;

const FIRST: &str = "5e55a0de-1111-4222-8333-444455556666";
const SECOND: &str = "07e50000-1111-4222-8333-444455556666";
const EARLY: &str = "2026-12-24T14:36:19Z";
const LATE: &str = "2026-12-24T14:36:20Z";

fn rig(tag: &str) -> (TempDir, LaneStore, Lane) {
    let tmp = TempDir::new(tag);
    let store = LaneStore::new(&tmp.path("home"), &tmp.path("data"));
    let lane = Lane {
        name: "work".into(),
        path: store.path_for("work"),
        account_id: "acc:org".into(),
        email: "w@example.com".into(),
        folder: None,
        temporary: false,
    };
    store.save(std::slice::from_ref(&lane)).unwrap();
    (tmp, store, lane)
}

fn job(dir: &Path, id: &str, state: &Value) {
    let folder = dir.join("jobs").join(id);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("state.json"), state.to_string()).unwrap();
    fs::write(folder.join("timeline.jsonl"), "{}\n").unwrap();
}

fn read(dir: &Path, id: &str) -> Value {
    let file = dir.join("jobs").join(id).join("state.json");
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

#[test]
fn an_ended_jobs_record_goes_to_the_main_login_and_names_its_transcript_there() {
    let (_tmp, store, lane) = rig("records-main");
    let here = Path::new(&lane.path);
    let link = here.join("projects/-w/a.jsonl");
    job(
        here,
        "5e55a0de",
        &json!({"state": "stopped", "sessionId": FIRST, "linkScanPath": link, "n": 1}),
    );
    store.remove_folder(&lane, 9).unwrap();
    assert!(!here.exists());
    let kept = read(&store.main_dir, "5e55a0de");
    assert_eq!(kept["state"], "stopped");
    assert_eq!(kept["n"], 1);
    assert_eq!(
        kept["linkScanPath"].as_str(),
        store.main_dir.join("projects/-w/a.jsonl").to_str()
    );
    assert!(store
        .main_dir
        .join("jobs/5e55a0de/timeline.jsonl")
        .is_file());
}

#[test]
fn the_lanes_newer_record_replaces_the_older_copy_and_both_stay() {
    let (_tmp, store, lane) = rig("records-newer");
    let old = json!({"state": "stopped", "sessionId": FIRST, "updatedAt": EARLY});
    let new = json!({"state": "stopped", "sessionId": FIRST, "updatedAt": LATE});
    job(&store.main_dir, "5e55a0de", &old);
    job(Path::new(&lane.path), "5e55a0de", &new);
    store.remove_folder(&lane, 9).unwrap();
    assert_eq!(read(&store.main_dir, "5e55a0de"), new);
    assert_eq!(read(&store.kept_dir().join("work-9"), "5e55a0de"), old);
}

#[test]
fn a_newer_or_running_copy_in_the_main_login_stays_and_the_lanes_is_set_aside() {
    let first = |n: &str, at: &str| json!({"state": "stopped", "sessionId": FIRST, "n": n, "updatedAt": at});
    for (tag, there, theirs, mine, runs) in [
        ("records-older", "5e55a0de", LATE, EARLY, false),
        ("records-same", "5e55a0de", LATE, LATE, false),
        ("records-runs", "5e55a0de", EARLY, LATE, true),
        ("records-other-id", "0ther0id", LATE, EARLY, false),
    ] {
        let (tmp, store, lane) = rig(tag);
        job(&store.main_dir, there, &first("main", theirs));
        job(Path::new(&lane.path), "5e55a0de", &first("lane", mine));
        if runs {
            let pid = std::process::id();
            let session = json!({"pid": pid, "sessionId": FIRST, "jobId": there});
            tmp.write(
                &format!("home/.claude/sessions/{pid}.json"),
                &session.to_string(),
            );
        }
        store.remove_folder(&lane, 9).unwrap();
        assert_eq!(read(&store.main_dir, there)["n"], "main", "{tag}");
        let kept = store.kept_dir().join("work-9");
        assert_eq!(read(&kept, "5e55a0de")["n"], "lane", "{tag}");
    }
}

#[test]
fn an_unreadable_record_is_set_aside_as_it_is() {
    let (tmp, store, lane) = rig("records-torn");
    tmp.write(
        "home/.claude-lanes/work/jobs/5e55a0de/state.json",
        "not json yet",
    );
    store.remove_folder(&lane, 9).unwrap();
    let kept = store.kept_dir().join("work-9/jobs/5e55a0de/state.json");
    assert_eq!(fs::read_to_string(kept).unwrap(), "not json yet");
}

#[test]
fn a_job_still_going_that_is_not_being_moved_keeps_the_folder() {
    let (tmp, store, lane) = rig("records-going");
    let here = Path::new(&lane.path);
    let state = json!({"state": "working", "name": "fix it", "sessionId": FIRST});
    job(here, "5e55a0de", &state);
    tmp.write(
        &format!("home/.claude-lanes/work/projects/w/{FIRST}.jsonl"),
        "{}\n",
    );
    let refused = store.keep_records(&lane, &Leaving::at(9)).unwrap_err();
    assert!(refused.to_string().contains("fix it"), "{refused}");
    assert!(store.remove_folder(&lane, 9).is_err());
    assert_eq!(read(here, "5e55a0de"), state);
    let moving = ["5e55a0de".to_string()];
    let leaving = Leaving {
        moving: &moving,
        ..Leaving::at(9)
    };
    store.keep_records(&lane, &leaving).unwrap();
    assert_eq!(read(&store.main_dir, "5e55a0de"), state);
}

fn other_volume(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(ErrorKind::CrossesDevices.into())
}

#[test]
fn a_record_on_another_volume_is_copied_whole_before_the_source_goes() {
    let tmp = TempDir::new("records-volume");
    let state = json!({"state": "stopped", "sessionId": FIRST});
    job(&tmp.path("a"), "5e55a0de", &state);
    tmp.write("a/jobs/5e55a0de/deep/er/note.txt", "kept");
    tmp.write("b/jobs/.5e55a0de.part/left.txt", "from a copy cut short");
    let (from, to) = (tmp.path("a/jobs/5e55a0de"), tmp.path("b/jobs/5e55a0de"));
    carry_with(&other_volume, &from, &to).unwrap();
    assert!(!from.exists());
    assert_eq!(read(&tmp.path("b"), "5e55a0de"), state);
    let deep = fs::read_to_string(to.join("deep/er/note.txt")).unwrap();
    assert_eq!(deep, "kept");
    assert!(!to.join("left.txt").exists());
    assert!(!tmp.path("b/jobs/.5e55a0de.part").exists());
}

#[test]
fn a_copy_that_fails_leaves_the_source() {
    let tmp = TempDir::new("records-volume-stuck");
    job(&tmp.path("a"), "5e55a0de", &json!({"state": "stopped"}));
    tmp.write("b/jobs", "a file in the way");
    let from = tmp.path("a/jobs/5e55a0de");
    assert!(carry_with(&other_volume, &from, &tmp.path("b/jobs/5e55a0de")).is_err());
    assert!(from.join("timeline.jsonl").is_file());
    assert!(from.join("state.json").is_file());
}

#[test]
fn a_job_that_went_on_to_a_new_conversation_replaces_its_older_copy() {
    let first = json!({"state": "stopped", "sessionId": FIRST, "updatedAt": EARLY});
    let mut second = first.clone();
    second["resumeSessionId"] = json!(SECOND);
    second["updatedAt"] = json!(LATE);
    for (tag, theirs, mine) in [
        ("records-went-further", &first, &second),
        ("records-stayed-behind", &second, &first),
    ] {
        let (_tmp, store, lane) = rig(tag);
        job(&store.main_dir, "5e55a0de", theirs);
        job(Path::new(&lane.path), "5e55a0de", mine);
        store.remove_folder(&lane, 9).unwrap();
        assert_eq!(read(&store.main_dir, "5e55a0de"), second, "{tag}");
        let aside = store.kept_dir().join("work-9");
        assert_eq!(read(&aside, "5e55a0de"), first, "{tag}");
    }
}

#[test]
fn another_conversation_under_the_same_job_name_is_set_aside() {
    let (_tmp, store, lane) = rig("records-aside");
    let theirs = json!({"state": "stopped", "sessionId": FIRST, "updatedAt": EARLY});
    let mine = json!({"state": "stopped", "sessionId": SECOND, "updatedAt": LATE});
    job(&store.main_dir, "5e55a0de", &theirs);
    job(Path::new(&lane.path), "5e55a0de", &mine);
    store.remove_folder(&lane, 9).unwrap();
    assert_eq!(read(&store.main_dir, "5e55a0de"), theirs);
    assert_eq!(read(&store.kept_dir().join("work-9"), "5e55a0de"), mine);
}

#[test]
fn a_copy_cut_short_in_the_main_login_does_not_count_as_the_record() {
    let (_tmp, store, lane) = rig("records-cut-short");
    let state = json!({"state": "stopped", "sessionId": FIRST, "updatedAt": LATE});
    job(&store.main_dir, ".5e55a0de.part", &state);
    job(Path::new(&lane.path), "5e55a0de", &state);
    store.remove_folder(&lane, 9).unwrap();
    assert_eq!(read(&store.main_dir, "5e55a0de"), state);
    assert!(!store.kept_dir().exists());
}

#[test]
fn a_job_being_moved_holds_the_lane_only_while_it_runs_there_itself() {
    let state = json!({"state": "stopped", "name": "fix it", "sessionId": FIRST});
    let pid = std::process::id();
    let moving = ["5e55a0de".to_string()];
    let leaving = Leaving {
        moving: &moving,
        terminals_stay: true,
        ..Leaving::at(9)
    };
    for (tag, key, holds) in [
        ("records-again", "jobId", true),
        ("records-parked", "parkedJobId", false),
    ] {
        let (tmp, store, lane) = rig(tag);
        job(Path::new(&lane.path), "5e55a0de", &state);
        tmp.write(
            &format!("home/.claude-lanes/work/sessions/{pid}.json"),
            &json!({"pid": pid, "sessionId": FIRST, key: "5e55a0de"}).to_string(),
        );
        let done = store.keep_records(&lane, &leaving);
        let refused = done.err().map(|e| e.to_string()).unwrap_or_default();
        assert_eq!(refused.contains("fix it"), holds, "{tag}: {refused}");
        let moved = store.main_dir.join("jobs/5e55a0de").exists();
        assert_eq!(moved, !holds, "{tag}");
    }
}

#[cfg(unix)]
#[test]
fn the_older_record_comes_back_when_the_newer_one_cannot_take_its_place() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, store, lane) = rig("records-put-back");
    let jobs = Path::new(&lane.path).join("jobs");
    let old = json!({"state": "stopped", "sessionId": FIRST, "updatedAt": EARLY});
    let new = json!({"state": "stopped", "sessionId": FIRST, "updatedAt": LATE});
    job(&store.main_dir, "5e55a0de", &old);
    job(Path::new(&lane.path), "5e55a0de", &new);
    let mode = |mode| fs::set_permissions(&jobs, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o500);
    if fs::write(jobs.join("probe"), "").is_ok() {
        return;
    }
    let refused = store.keep_records(&lane, &Leaving::at(9));
    mode(0o700);
    assert!(refused.is_err());
    assert_eq!(read(&store.main_dir, "5e55a0de"), old);
    assert_eq!(read(Path::new(&lane.path), "5e55a0de"), new);
}

#[test]
fn a_job_that_went_on_leaves_no_second_record() {
    let (_tmp, store, lane) = rig("records-went-on");
    let here = Path::new(&lane.path);
    job(
        here,
        "5e55a0de",
        &json!({"state": "stopped", "sessionId": FIRST}),
    );
    let went_on = ["5e55a0de".to_string()];
    let leaving = Leaving {
        went_on: &went_on,
        ..Leaving::at(9)
    };
    store.remove_folder_after(&lane, &leaving).unwrap();
    assert!(!here.exists());
    assert!(!store.main_dir.join("jobs").exists());
}

#[cfg(unix)]
#[test]
fn a_record_that_cannot_move_keeps_the_lane_folder() {
    let (tmp, store, lane) = rig("records-stuck");
    let here = Path::new(&lane.path);
    job(
        here,
        "5e55a0de",
        &json!({"state": "stopped", "sessionId": FIRST}),
    );
    fs::create_dir_all(&store.main_dir).unwrap();
    tmp.write("home/.claude/jobs", "a file in the way");
    assert!(store.remove_folder(&lane, 9).is_err());
    assert_eq!(read(here, "5e55a0de")["sessionId"], FIRST);
}
