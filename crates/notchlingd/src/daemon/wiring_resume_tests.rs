use super::*;
use crate::acting_ops_tests::FakeRoom;
use notchling_local_api::{ops, ClientKind};
use serde_json::json;

const ID: &str = "6f1c2a9e-3b7d-4e21-9a0c-5d8e7f6a1b2c";

#[test]
fn session_resume_is_offered_for_a_job_that_has_ended_and_not_for_one_that_runs() {
    let root = std::env::temp_dir().join(format!("nl-wiring-resume-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    assert!(layout.fixture);
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(&layout, sessions, Arc::new(FakeRoom::default()), (0, 0));
    let claude = layout.roots().main_dir;
    let job = claude.join("jobs/abcd1234");
    std::fs::create_dir_all(&job).unwrap();
    let cwd = root.join("work").to_string_lossy().into_owned();
    let state = |word: &str| {
        std::fs::write(
            job.join("state.json"),
            json!({"state": word, "sessionId": ID, "cwd": cwd}).to_string(),
        )
        .unwrap();
    };
    let row = json!([{
        "id": ID, "name": "n", "project": "p", "cwd": cwd, "group": "completed", "label": "",
        "detail": null, "sinceMs": 0, "target": {"job": "abcd1234"}, "suggestedReply": null,
        "transcriptPath": null, "host": "Background", "headless": false, "configDir": null,
        "command": null, "resumeSessionId": null
    }]);
    let listed = Arc::new(Mutex::new(row));
    let served = wired.ops(&layout, listed.clone(), FirstScan::open(), Duration::ZERO);
    wired.acting.acting_switch().set(true);
    let app = Caller {
        tier: Tier::App,
        client: ClientKind::App,
        peer: None,
        pid: None,
    };
    let ask = || {
        let args = json!({"id": ID, "dryRun": true});
        served
            .call(&app, ops::SESSION_RESUME, &args)
            .map(|reply| reply["would"].clone())
            .map_err(|e| e.message)
    };
    for word in ["stopped", "done"] {
        state(word);
        assert_eq!(ask(), Ok(json!("apply")), "{word}");
    }
    state("working");
    let unsure = "Notchling can't tell whether this session is still running.";
    assert_eq!(ask(), Err(unsure.to_string()));
    let running = claude.join("sessions");
    std::fs::create_dir_all(&running).unwrap();
    let pid = std::process::id();
    let file = running.join(format!("{pid}.json"));
    state("done");
    for open in [
        json!({"pid": pid, "jobId": "abcd1234", "sessionId": "x"}),
        json!({"pid": pid, "parkedJobId": "abcd1234", "sessionId": "x"}),
        json!({"pid": pid, "sessionId": ID}),
    ] {
        std::fs::write(&file, open.to_string()).unwrap();
        let still = "That session is still running.".to_string();
        assert_eq!(ask(), Err(still), "{open}");
    }
    std::fs::write(&file, "{ half a wri").unwrap();
    assert_eq!(ask(), Err(unsure.to_string()));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(ask(), Ok(json!("apply")));
    listed.lock().unwrap()[0]["command"] = json!("npm test");
    let shell = "Only an ended Claude Code session can be resumed.".to_string();
    assert_eq!(ask(), Err(shell));
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}
