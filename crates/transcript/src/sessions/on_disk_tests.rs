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

fn state(word: &str, at: &str) -> String {
    json!({"state": word, "sessionId": ID, "cwd": "/tmp/demo", "updatedAt": at}).to_string()
}

fn going(roots: &Roots, lane: &str, alive: bool) -> Vec<String> {
    lane_jobs(lane, std::slice::from_ref(&roots.main_dir), &|_| alive)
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
    tmp.write(&format!("lane-b/projects/-tmp-demo/{ID}.jsonl"), "{}\n");
    let probes = Probes {
        is_alive: &|_| false,
        host_app: &|_| None,
    };
    let rows = agents_on_disk(&roots, &probes);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].config_dir.as_deref(), Some(lane.as_str()));
    assert_eq!(rows[0].group, AgentGroup::Working);
    let found = rows[0].transcript_path.as_deref().unwrap();
    assert!(found.ends_with(&format!("{ID}.jsonl")), "{found}");
}

#[test]
fn only_an_ended_job_with_no_process_is_not_going() {
    let (tmp, roots, lane) = rig("ondisk-going");
    for word in ["stopped", "done", "failed", "error", "exited"] {
        tmp.write(
            &format!("lane-b/jobs/{word}/state.json"),
            &state(word, "2026-12-24T14:36:20Z"),
        );
    }
    std::fs::create_dir_all(tmp.path("lane-b/jobs/empty")).unwrap();
    assert!(going(&roots, &lane, false).is_empty());
    for (id, text) in [
        ("blocked", state("blocked", "2026-12-24T14:36:20Z")),
        ("half", "not json yet".to_string()),
        ("idle", state("", "2020-01-01T00:00:00Z")),
    ] {
        tmp.write(&format!("lane-b/jobs/{id}/state.json"), &text);
    }
    assert_eq!(going(&roots, &lane, false), ["blocked", "half", "idle"]);
    for (pid, job) in [(77, "done"), (78, "unwritten")] {
        tmp.write(
            &format!("lane-b/sessions/{pid}.json"),
            &json!({"pid": pid, "sessionId": "s", "jobId": job}).to_string(),
        );
    }
    assert_eq!(
        going(&roots, &lane, true),
        ["blocked", "done", "half", "idle", "unwritten"]
    );
}

#[test]
fn a_copy_that_went_on_elsewhere_is_not_going() {
    let (tmp, roots, lane) = rig("ondisk-elsewhere");
    tmp.write(
        "lane-b/jobs/5e55a0de/state.json",
        &state("working", "2026-12-24T14:36:20Z"),
    );
    tmp.write(
        "home/.claude/jobs/5e55a0de/state.json",
        &state("working", "2026-12-24T15:00:00Z"),
    );
    assert!(going(&roots, &lane, false).is_empty());
}

#[test]
fn a_lane_with_no_jobs_folder_holds_nothing() {
    let (_tmp, _, lane) = rig("ondisk-none");
    assert_eq!(lane_jobs(&lane, &[], &|_| true).unwrap(), []);
}
