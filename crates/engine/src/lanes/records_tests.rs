use super::*;
use crate::sessions::testutil::TempDir;
use serde_json::json;

const FIRST: &str = "5e55a0de-1111-4222-8333-444455556666";
const SECOND: &str = "07e50000-1111-4222-8333-444455556666";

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
fn a_session_the_main_login_already_has_is_not_written_over() {
    let (_tmp, store, lane) = rig("records-known");
    let here = Path::new(&lane.path);
    let old = json!({"state": "stopped", "sessionId": FIRST, "n": "main"});
    job(&store.main_dir, "5e55a0de", &old);
    job(
        here,
        "5e55a0de",
        &json!({"state": "stopped", "sessionId": FIRST, "n": "lane"}),
    );
    store.remove_folder(&lane, 9).unwrap();
    assert_eq!(read(&store.main_dir, "5e55a0de"), old);
    assert!(!store.kept_dir().exists());
}

#[test]
fn another_conversation_under_the_same_job_name_is_set_aside() {
    let (_tmp, store, lane) = rig("records-aside");
    let here = Path::new(&lane.path);
    let old = json!({"state": "stopped", "sessionId": FIRST});
    job(&store.main_dir, "5e55a0de", &old);
    let newer = json!({"state": "stopped", "sessionId": FIRST, "resumeSessionId": SECOND});
    job(here, "5e55a0de", &newer);
    store.remove_folder(&lane, 9).unwrap();
    assert_eq!(read(&store.main_dir, "5e55a0de"), old);
    assert_eq!(read(&store.kept_dir().join("work-9"), "5e55a0de"), newer);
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
    store
        .remove_folder_after(&lane, &["5e55a0de".to_string()], 9)
        .unwrap();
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
