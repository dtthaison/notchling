use super::super::testutil::TempDir;
use super::super::AgentGroup;
use super::*;
use serde_json::json;

const ID: &str = "5e55a0de-1111-4222-8333-444455556666";

fn rig(tag: &str) -> (TempDir, Roots, String) {
    let tmp = TempDir::new(tag);
    let lane = tmp.path("lane-b").to_string_lossy().into_owned();
    let lanes = json!([{"name": "b", "path": lane, "accountID": "acct-b", "email": "b@x.com"}]);
    tmp.write("data/lanes.json", &lanes.to_string());
    let roots = Roots::new(&tmp.path("home"), &tmp.path("data"));
    (tmp, roots, lane)
}

const RUNS: Process = Process::Ours {
    started_ms: None,
    ticks: None,
};

fn state(word: &str, at: &str) -> String {
    json!({"state": word, "sessionId": ID, "cwd": "demo", "updatedAt": at}).to_string()
}

fn talked(tmp: &TempDir) {
    tmp.write(&format!("lane-b/projects/-tmp-demo/{ID}.jsonl"), "{}\n");
}

fn going(roots: &Roots, lane: &str, process: Process) -> Vec<String> {
    lane_jobs(lane, std::slice::from_ref(&roots.main_dir), &|_| process)
        .unwrap()
        .into_iter()
        .filter(|job| job.going)
        .map(|job| job.id)
        .collect()
}

#[test]
fn a_job_with_no_transcript_link_yet_still_finds_its_conversation() {
    let (tmp, roots, lane) = rig("ondisk-link");
    tmp.write(
        "home/.claude/jobs/5e55a0de/state.json",
        &state("stopped", "2026-12-24T14:36:19Z"),
    );
    tmp.write(
        "lane-b/jobs/5e55a0de/state.json",
        &state("working", "2020-01-01T00:00:00Z"),
    );
    talked(&tmp);
    let rows = agents_on_disk(&roots, &|_| Process::Gone);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].config_dir.as_deref(), Some(lane.as_str()));
    assert_eq!(rows[0].group, AgentGroup::Working);
    let found = rows[0].transcript_path.as_deref().unwrap();
    assert!(found.ends_with(&format!("{ID}.jsonl")), "{found}");
}

#[test]
fn with_no_process_only_a_job_in_the_middle_of_a_conversation_is_going() {
    let (tmp, roots, lane) = rig("ondisk-going");
    talked(&tmp);
    let at = "2026-12-24T14:36:20Z";
    for word in ["stopped", "done", "failed", "error", "exited"] {
        tmp.write(&format!("lane-b/jobs/{word}/state.json"), &state(word, at));
    }
    std::fs::create_dir_all(tmp.path("lane-b/jobs/empty")).unwrap();
    let silent = json!({"state": "working", "sessionId": "never", "cwd": "demo"});
    let asked = json!({"state": "working", "sessionId": ID, "needs": "send a prompt to start"});
    let shell = json!({"state": "working", "template": "exec", "intent": "make"});
    for (id, text) in [
        ("blocked", state("blocked", at)),
        ("half", "not json yet".to_string()),
        ("idle", state("", "2020-01-01T00:00:00Z")),
        ("silent", silent.to_string()),
        ("unprompted", asked.to_string()),
        ("shell", shell.to_string()),
        ("working", state("working", at)),
    ] {
        tmp.write(&format!("lane-b/jobs/{id}/state.json"), &text);
    }
    let middle = ["blocked", "shell", "working"];
    assert_eq!(going(&roots, &lane, Process::Gone), middle);
    for (pid, job) in [
        (77, "done"),
        (78, "unwritten"),
        (79, "half"),
        (80, "silent"),
    ] {
        tmp.write(
            &format!("lane-b/sessions/{pid}.json"),
            &json!({"pid": pid, "sessionId": "s", "jobId": job}).to_string(),
        );
    }
    assert_eq!(going(&roots, &lane, Process::Gone), middle);
    assert_eq!(
        going(&roots, &lane, RUNS),
        [
            "blocked",
            "done",
            "half",
            "shell",
            "silent",
            "unwritten",
            "working"
        ]
    );
}

#[test]
fn a_pid_given_to_another_process_since_is_not_the_session() {
    let (tmp, roots, lane) = rig("ondisk-reused");
    tmp.write(
        "lane-b/jobs/done/state.json",
        &state("done", "2026-12-24T14:36:20Z"),
    );
    tmp.write(
        "lane-b/sessions/77.json",
        &json!({"pid": 77, "sessionId": ID, "jobId": "done", "status": "idle",
            "startedAt": 1_000_000})
        .to_string(),
    );
    let began = |started_ms| Process::Ours {
        started_ms: Some(started_ms),
        ticks: None,
    };
    assert_eq!(going(&roots, &lane, began(999_000)), ["done"]);
    assert!(going(&roots, &lane, began(9_000_000)).is_empty());
    let at_prompt = |process| agents_on_disk(&roots, &|_| process)[0].at_prompt;
    assert!(at_prompt(began(999_000)));
    assert!(!at_prompt(began(9_000_000)));
}

#[test]
fn a_copy_that_went_on_elsewhere_is_not_going() {
    for elsewhere in ["5e55a0de", "0ther0id"] {
        let (tmp, roots, lane) = rig(&format!("ondisk-elsewhere-{elsewhere}"));
        talked(&tmp);
        tmp.write(
            "lane-b/jobs/5e55a0de/state.json",
            &state("working", "2026-12-24T14:36:20Z"),
        );
        assert_eq!(going(&roots, &lane, Process::Gone), ["5e55a0de"]);
        tmp.write(
            &format!("home/.claude/jobs/{elsewhere}/state.json"),
            &state("working", "2026-12-24T15:00:00Z"),
        );
        assert!(going(&roots, &lane, Process::Gone).is_empty());
    }
}

#[test]
fn a_pid_runs_only_in_the_folder_whose_session_it_is() {
    let (tmp, roots, _) = rig("ondisk-per-folder");
    for (dir, job, conversation, started) in [
        ("home/.claude", "0ther0id", "older", 1_000_000),
        ("lane-b", "5e55a0de", ID, 9_000_000),
    ] {
        let record = json!({"state": "done", "sessionId": conversation, "cwd": "demo",
            "updatedAt": "2026-12-24T14:36:20Z"});
        let record_file = format!("{dir}/jobs/{job}/state.json");
        tmp.write(&record_file, &record.to_string());
        let session = json!({"pid": 77, "sessionId": conversation, "jobId": job,
            "status": "idle", "startedAt": started});
        tmp.write(&format!("{dir}/sessions/77.json"), &session.to_string());
    }
    let began = |_| Process::Ours {
        started_ms: Some(9_000_000),
        ticks: None,
    };
    let rows = agents_on_disk(&roots, &began);
    let at_prompt = |id: &str| rows.iter().find(|row| row.id == id).unwrap().at_prompt;
    assert!(at_prompt(ID));
    assert!(!at_prompt("older"), "its own process ended");
}

#[test]
fn a_job_parked_in_a_terminal_is_live_but_does_not_run_itself() {
    let (tmp, _, lane) = rig("ondisk-parked");
    let here = Path::new(&lane);
    tmp.write(
        "lane-b/jobs/5e55a0de/state.json",
        &state("stopped", "2026-12-24T14:36:20Z"),
    );
    for (key, runs) in [("parkedJobId", false), ("jobId", true)] {
        let session = json!({"pid": 77, "sessionId": "s", key: "5e55a0de"});
        tmp.write("lane-b/sessions/77.json", &session.to_string());
        let jobs = lane_jobs(&lane, &[], &|_| RUNS).unwrap();
        assert_eq!((jobs[0].live, jobs[0].runs), (true, runs), "{key}");
        assert_eq!(terminal_runs(here, &|_| RUNS), !runs, "{key}");
        assert!(!terminal_runs(here, &|_| Process::Gone));
    }
}

#[test]
fn a_lane_with_no_jobs_folder_holds_nothing() {
    let (_tmp, _, lane) = rig("ondisk-none");
    assert_eq!(lane_jobs(&lane, &[], &|_| RUNS).unwrap(), []);
}

#[test]
fn a_lane_without_its_link_finds_the_conversation_in_the_main_login() {
    let (tmp, roots, lane) = rig("on-disk-unlinked");
    tmp.write(
        "lane-b/jobs/job-a/state.json",
        &state("working", "2026-12-24T14:36:20Z"),
    );
    assert!(going(&roots, &lane, Process::Gone).is_empty());
    let folder = roots.main_dir.join("projects").join("-tmp-demo");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{ID}.jsonl"));
    std::fs::write(&file, "{}\n").unwrap();
    assert_eq!(going(&roots, &lane, Process::Gone), ["job-a"]);
    let rows = agents_on_disk(&roots, &|_| Process::Gone);
    let found = rows.iter().find_map(|row| row.transcript_path.as_deref());
    assert_eq!(found, file.to_str());
}
