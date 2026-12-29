use crate::acting_ops_tests::FakeRoom;
use crate::control_stops::{with_stopper, StopBy};
use crate::layout::Layout;
use crate::session_asks::{Directory, TargetState};
use crate::session_children::Children;
use notchling_engine::outbox::OutboxStore;
use notchling_local_api::{ops, Caller, ClientKind, Handler, Tier};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn temp_root(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nl-who-stopped-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn app_caller() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::App,
        peer: None,
        pid: None,
    }
}

fn cli_caller() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

fn seeded_codex(root: &std::path::Path, id: &str) {
    let dir = root.join(".codex/sessions/2026/12/29");
    std::fs::create_dir_all(&dir).unwrap();
    let cwd = root.join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let line = json!({
        "timestamp": "2026-12-29T01:00:00.000Z",
        "type": "session_meta",
        "payload": {"id": id, "cwd": cwd}
    });
    std::fs::write(
        dir.join(format!("rollout-2026-12-29T01-00-00-{id}.jsonl")),
        format!("{line}\n"),
    )
    .unwrap();
}

fn seeded_agy(root: &std::path::Path, id: &str) {
    let dir = root.join(".gemini/antigravity-cli/brain").join(id);
    std::fs::create_dir_all(dir.join(".system_generated/logs")).unwrap();
    std::fs::write(dir.join(".system_generated/logs/transcript.jsonl"), "").unwrap();
    let cwd = root.join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let db_path = root.join(".gemini/antigravity-cli/brain");
    let _ = db_path;
}

const IDLE_HOSTED: &str = "5a1b0001-0000-4000-8000-000000000001";
const IDLE_HOSTED_TEXT: &str = include_str!(
    "../../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);

fn seeded_notchling(agent_dir: &std::path::Path, id: &str) {
    let dir = agent_dir.join("sessions/2026/12/05");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.jsonl")), IDLE_HOSTED_TEXT).unwrap();
}

fn seeded_claude_job(
    layout: &Layout,
    id: &str,
    job_id: &str,
    cwd: &std::path::Path,
    state: &str,
) -> Value {
    let job = layout.roots().main_dir.join("jobs").join(job_id);
    std::fs::create_dir_all(&job).unwrap();
    std::fs::write(
        job.join("state.json"),
        json!({
            "state": state,
            "sessionId": id,
            "cwd": cwd,
            "updatedAt": "2026-12-29T01:00:00.000Z"
        })
        .to_string(),
    )
    .unwrap();
    json!([{
        "id": id, "name": "n", "project": "p", "cwd": cwd, "group": "completed", "label": "",
        "detail": null, "sinceMs": 0, "target": {"job": job_id}, "suggestedReply": null,
        "transcriptPath": null, "host": "Background", "headless": false, "configDir": null,
        "command": null, "resumeSessionId": null
    }])
}

#[test]
fn live_directory_reports_stops_across_all_four_tools_and_survives_restart() {
    let root = temp_root("all-four");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    assert!(layout.fixture);
    let cwd = root.join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let claude_id = "6f1c2a9e-3b7d-4e21-9a0c-5d8e7f6a1b2c";
    let codex_bare = "00000000-0000-4000-8000-0000000000c1";
    let codex_row = format!("codex:{codex_bare}");
    let agy_bare = "00000000-0000-4000-8000-0000000000a1";
    let agy_row = format!("agy:{agy_bare}");
    let hosted_bare = IDLE_HOSTED;
    let hosted_row = format!("notchling:{hosted_bare}");
    seeded_codex(&root, codex_bare);
    seeded_agy(&root, agy_bare);
    seeded_notchling(&layout.agent_dir(), hosted_bare);
    let claude_rows = seeded_claude_job(&layout, claude_id, "abcd1234", &cwd, "stopped");
    let listed = Arc::new(Mutex::new(claude_rows));
    let room = Arc::new(FakeRoom::default());
    let wired = crate::daemon_wiring::Wired::build(&layout, listed.clone(), room, (0, 0));
    wired.acting.acting_switch().set(true);
    let store = wired.outbox.store();
    store
        .record_stop(
            &codex_row,
            1_000,
            StopBy::User {
                via: Some("app".into()),
            },
        )
        .unwrap();
    store
        .record_stop(
            &agy_row,
            2_000,
            StopBy::User {
                via: Some("phone".into()),
            },
        )
        .unwrap();
    store
        .record_stop(
            &hosted_row,
            3_000,
            StopBy::User {
                via: Some("cli".into()),
            },
        )
        .unwrap();
    let reads = crate::daemon_wiring_setup::reads(&wired, &layout, &listed);
    let directory = crate::daemon_wiring_setup::directory(&wired, &layout, &listed, reads);
    for (id, expect_restop) in [
        (claude_id, false),
        (&codex_row, true),
        (&agy_row, true),
        (&hosted_row, true),
    ] {
        let target = crate::session_asks::Target {
            id: id.to_string(),
            tool: crate::every_session::tool_of(id).unwrap(),
            folder: cwd.to_string_lossy().into_owned(),
            name: "n".into(),
            remote: false,
            state: TargetState::Ended,
            also: Vec::new(),
        };
        assert!(directory.keeps_stops(&target), "{id}");
        assert!(directory.stop_of(&target).is_some(), "{id}");
        assert_eq!(directory.card_to_restop(&target), expect_restop, "{id}");
    }
    let hosted_found = directory.find(&hosted_row).unwrap();
    assert_eq!(hosted_found.state, TargetState::Stopped);
    assert!(directory.stop_of(&hosted_found).is_some());
    wired.close();
    drop(directory);
    drop(wired);

    let room2 = Arc::new(FakeRoom::default());
    let wired2 = crate::daemon_wiring::Wired::build(&layout, listed.clone(), room2, (0, 0));
    let reads2 = crate::daemon_wiring_setup::reads(&wired2, &layout, &listed);
    let dir2 = crate::daemon_wiring_setup::directory(&wired2, &layout, &listed, reads2);
    for id in [claude_id, &codex_row, &agy_row, &hosted_row] {
        let target = crate::session_asks::Target {
            id: id.to_string(),
            tool: crate::every_session::tool_of(id).unwrap(),
            folder: cwd.to_string_lossy().into_owned(),
            name: "n".into(),
            remote: false,
            state: TargetState::Ended,
            also: Vec::new(),
        };
        assert!(dir2.stop_of(&target).is_some(), "after restart: {id}");
    }
    wired2.outbox.store().clear_stop(&hosted_row).unwrap();
    let hosted_after = dir2.find(&hosted_row).unwrap();
    assert_eq!(hosted_after.state, TargetState::Ended);
    assert_eq!(dir2.stop_of(&hosted_after), None);
    let _ = Children::open(layout.data_dir.join("daemon/session-children.json"));
    let _ = OutboxStore::open(&layout.data_dir).unwrap();
    wired2.close();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn codex_stop_op_records_the_caller_for_app_cli_and_agent_scopes() {
    let root = temp_root("codex-caller");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let codex_bare = "00000000-0000-4000-8000-0000000000c2";
    let codex_row = format!("codex:{codex_bare}");
    seeded_codex(&root, codex_bare);
    let listed = Arc::new(Mutex::new(json!([])));
    let room = Arc::new(FakeRoom::default());
    let wired = crate::daemon_wiring::Wired::build(&layout, listed.clone(), room, (0, 0));
    wired.acting.acting_switch().set(true);
    let served = wired.ops(
        &layout,
        listed,
        crate::daemon::FirstScan::open(),
        Duration::ZERO,
    );
    served
        .call(&app_caller(), ops::CODEX_STOP, &json!({"id": codex_row}))
        .unwrap();
    assert_eq!(
        wired
            .outbox
            .store()
            .stop_record(&codex_row)
            .unwrap()
            .unwrap()
            .by,
        StopBy::User {
            via: Some("app".into())
        }
    );
    served
        .call(&cli_caller(), ops::CODEX_STOP, &json!({"id": codex_row}))
        .unwrap();
    assert_eq!(
        wired
            .outbox
            .store()
            .stop_record(&codex_row)
            .unwrap()
            .unwrap()
            .by,
        StopBy::User {
            via: Some("cli".into())
        }
    );
    with_stopper(
        StopBy::Agent {
            session: Some("parent-1".into()),
        },
        || {
            wired
                .codex
                .call(ops::CODEX_STOP, &json!({"id": codex_row}))
                .unwrap();
        },
    );
    assert_eq!(
        wired
            .outbox
            .store()
            .stop_record(&codex_row)
            .unwrap()
            .unwrap()
            .by,
        StopBy::User {
            via: Some("cli".into())
        },
        "an agent stop must not overwrite the user's stop"
    );
    wired.outbox.store().clear_stop(&codex_row).unwrap();
    with_stopper(
        StopBy::Agent {
            session: Some("parent-1".into()),
        },
        || {
            wired
                .codex
                .call(ops::CODEX_STOP, &json!({"id": codex_row}))
                .unwrap();
        },
    );
    assert_eq!(
        wired
            .outbox
            .store()
            .stop_record(&codex_row)
            .unwrap()
            .unwrap()
            .by,
        StopBy::Agent {
            session: Some("parent-1".into())
        }
    );
    wired.outbox.store().clear_stop(&codex_row).unwrap();
    with_stopper(
        StopBy::Bot {
            name: Some("reviewer".into()),
        },
        || {
            wired
                .codex
                .call(ops::CODEX_STOP, &json!({"id": codex_row}))
                .unwrap();
        },
    );
    assert_eq!(
        wired
            .outbox
            .store()
            .stop_record(&codex_row)
            .unwrap()
            .unwrap()
            .by,
        StopBy::Bot {
            name: Some("reviewer".into())
        }
    );
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}
