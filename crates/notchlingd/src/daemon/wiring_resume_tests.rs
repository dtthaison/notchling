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
    listed.lock().unwrap()[0]["command"] = Value::Null;
    let next = claude.join("jobs/next0001");
    std::fs::create_dir_all(&next).unwrap();
    let went_on = json!({
        "state": "done", "sessionId": "next", "name": "lane copy", "movedFromSessionId": ID
    });
    std::fs::write(next.join("state.json"), went_on.to_string()).unwrap();
    let named = "This conversation continued in lane copy.".to_string();
    assert_eq!(ask(), Err(named));
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_directory_tells_one_stop_of_a_job_from_the_next() {
    use crate::session_asks::{Directory, TargetState};

    let root = std::env::temp_dir().join(format!("nl-wiring-stops-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let listed = Arc::new(Mutex::new(json!([{
        "id": ID, "name": "n", "project": "p", "cwd": "/w", "group": "completed", "label": "",
        "detail": null, "sinceMs": 0, "target": {"job": "abcd1234"}, "suggestedReply": null,
        "transcriptPath": null, "host": "Background", "headless": false, "configDir": null,
        "command": null, "resumeSessionId": null
    }])));
    let room = Arc::new(FakeRoom::default());
    let wired = Wired::build(&layout, listed.clone(), room, (0, 0));
    let reads = crate::daemon_wiring_setup::reads(&wired, &layout, &listed);
    let directory = crate::daemon_wiring_setup::directory(&wired, &layout, &listed, reads);
    let job = layout.roots().main_dir.join("jobs/abcd1234");
    std::fs::create_dir_all(&job).unwrap();
    let stop = |state: &str, at: Option<&str>| {
        let record = json!({"state": state, "sessionId": ID, "updatedAt": at});
        std::fs::write(job.join("state.json"), record.to_string()).unwrap();
        let target = directory.find(ID).unwrap();
        (target.state, directory.stop_of(&target))
    };
    let first = stop("stopped", Some("2026-12-27T05:00:00.000Z"));
    assert_eq!(first.0, TargetState::Stopped);
    let target = directory.find(ID).unwrap();
    assert!(directory.keeps_stops(&target));
    assert_eq!(directory.stop_made(&target), first.1);
    let second = stop("stopped", Some("2026-12-27T05:00:01.000Z"));
    assert!(first.1.is_some() && second.1.is_some() && first.1 != second.1);
    assert!(stop("stopped", None).1.is_some(), "the file itself");
    assert_eq!(stop("working", None).1, None);
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn the_directory_says_a_job_is_starting_right_after_its_restart() {
    use crate::session_asks::Directory;
    use std::os::unix::fs::PermissionsExt;

    let root = std::env::temp_dir().join(format!("nl-wiring-starting-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    assert!(layout.fixture);
    let home = notchling_engine::control::session::home_of(&layout.roots());
    let claude = std::path::Path::new(&home).join(".local/bin/claude");
    assert!(claude.starts_with(&root), "{}", claude.display());
    std::fs::create_dir_all(claude.parent().unwrap()).unwrap();
    std::fs::write(&claude, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let listed = Arc::new(Mutex::new(json!([{
        "id": ID, "name": "n", "project": "p", "cwd": root, "group": "completed", "label": "",
        "detail": null, "sinceMs": 0, "target": {"job": "abcd1234"}, "suggestedReply": null,
        "transcriptPath": null, "host": "Background", "headless": false, "configDir": null,
        "command": null, "resumeSessionId": null
    }])));
    let room = Arc::new(FakeRoom::default());
    let wired = Wired::build(&layout, listed.clone(), room, (0, 0));
    wired.acting.acting_switch().set(true);
    let reads = crate::daemon_wiring_setup::reads(&wired, &layout, &listed);
    let directory = crate::daemon_wiring_setup::directory(&wired, &layout, &listed, reads);
    let job = layout.roots().main_dir.join("jobs/abcd1234");
    std::fs::create_dir_all(&job).unwrap();
    let stopped = |at: &str| {
        let record = json!({"state": "stopped", "sessionId": ID, "updatedAt": at});
        std::fs::write(job.join("state.json"), record.to_string()).unwrap();
        directory.starting(&directory.find(ID).unwrap())
    };
    assert!(!stopped("2026-12-27T05:00:00.000Z"));
    let resumed = wired.acting.resume_session(&json!({"id": ID}));
    assert_eq!(
        resumed.map_err(|e| e.message),
        Ok(json!({"jobId": "abcd1234"}))
    );
    assert!(stopped("2026-12-27T05:00:00.000Z"), "nothing written yet");
    assert!(!stopped("2026-12-27T05:00:01.000Z"), "a later stop");
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}
