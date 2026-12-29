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
    for (id, expect_saved) in [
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
        assert_eq!(directory.keeps_stops(&target), !expect_saved, "{id}");
        if expect_saved {
            assert!(
                matches!(directory.saved_stop(&target), Some(Ok(Some(_)))),
                "{id}"
            );
        } else {
            assert!(directory.saved_stop(&target).is_none(), "{id}");
            assert!(directory.stop_of(&target).is_some(), "{id}");
        }
    }
    let hosted_found = directory.find(&hosted_row).unwrap();
    assert_eq!(hosted_found.state, TargetState::Stopped);
    assert!(matches!(
        directory.saved_stop(&hosted_found),
        Some(Ok(Some(_)))
    ));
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
        if id == claude_id {
            assert!(dir2.stop_of(&target).is_some(), "after restart: {id}");
        } else {
            assert!(
                matches!(dir2.saved_stop(&target), Some(Ok(Some(_)))),
                "after restart: {id}"
            );
        }
    }
    wired2.outbox.store().clear_stop(&hosted_row).unwrap();
    let hosted_after = dir2.find(&hosted_row).unwrap();
    assert_eq!(hosted_after.state, TargetState::Ended);
    assert!(matches!(dir2.saved_stop(&hosted_after), Some(Ok(None))));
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

#[test]
fn second_stop_by_same_stopper_gets_new_seq() {
    let root = temp_root("same-stopper");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let codex_bare = "00000000-0000-4000-8000-0000000000c3";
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
    let first = wired
        .outbox
        .store()
        .stop_record(&codex_row)
        .unwrap()
        .unwrap();
    served
        .call(&app_caller(), ops::CODEX_STOP, &json!({"id": codex_row}))
        .unwrap();
    let second = wired
        .outbox
        .store()
        .stop_record(&codex_row)
        .unwrap()
        .unwrap();
    assert_eq!(second.by, first.by);
    assert!(second.seq > first.seq, "{first:?} vs {second:?}");
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn claude_job_stop_does_not_write_a_session_stop_record() {
    let root = temp_root("claude-no-rec");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let listed = Arc::new(Mutex::new(json!([])));
    let room = Arc::new(FakeRoom::default());
    let wired = crate::daemon_wiring::Wired::build(&layout, listed, room, (0, 0));
    use notchling_engine::control::Launcher;
    let launcher = crate::control_stops::NotingLauncher::new(
        wired.acting.clone(),
        Arc::new(notchling_engine::control::FakeLauncher::default()),
    );
    let _ = launcher.run(
        &notchling_engine::control::Command::new(&["claude", "stop", "job12345"]),
        Duration::from_secs(1),
    );
    assert!(wired
        .outbox
        .store()
        .stop_noted("job12345")
        .unwrap()
        .is_some());
    let noted = wired
        .outbox
        .store()
        .stop_noted("job12345")
        .unwrap()
        .unwrap();
    wired.outbox.store().forget_stop("job12345", noted).unwrap();
    assert_eq!(wired.outbox.store().stop_record("job12345").unwrap(), None);
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn failed_stop_write_is_remembered_and_read_error_becomes_unreadable() {
    let root = temp_root("fail-write");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let codex_bare = "00000000-0000-4000-8000-0000000000c4";
    let codex_row = format!("codex:{codex_bare}");
    seeded_codex(&root, codex_bare);
    let listed = Arc::new(Mutex::new(json!([])));
    let room = Arc::new(FakeRoom::default());
    let wired = crate::daemon_wiring::Wired::build(&layout, listed.clone(), room, (0, 0));
    wired.acting.acting_switch().set(true);
    let store = wired.outbox.store();
    store
        .record_stop(
            &codex_row,
            100,
            StopBy::Agent {
                session: Some("parent".into()),
            },
        )
        .unwrap();
    store.run_sql_for_tests(
        "CREATE TRIGGER block_stop BEFORE INSERT ON meta
         WHEN NEW.key LIKE 'session.stop:%'
         BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    );
    let served = wired.ops(
        &layout,
        listed.clone(),
        crate::daemon::FirstScan::open(),
        Duration::ZERO,
    );
    served
        .call(&app_caller(), ops::CODEX_STOP, &json!({"id": codex_row}))
        .unwrap();
    assert!(
        store.stop_record(&codex_row).is_err(),
        "failed write must be remembered in memory so reads fail and ask"
    );
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn cluster_move_stop_records_notchling_not_user() {
    let root = temp_root("cluster-move-stop");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let codex_bare = "00000000-0000-4000-8000-0000000000c5";
    let codex_row = format!("codex:{codex_bare}");
    seeded_codex(&root, codex_bare);
    let listed = Arc::new(Mutex::new(json!([])));
    let room = Arc::new(FakeRoom::default());
    let wired = crate::daemon_wiring::Wired::build(&layout, listed.clone(), room.clone(), (0, 0));
    wired.acting.acting_switch().set(true);
    let served = wired.ops(
        &layout,
        listed,
        crate::daemon::FirstScan::open(),
        Duration::ZERO,
    );
    let served: Arc<dyn Handler> = Arc::new(served);
    let late = Arc::new(crate::cluster_switches::LateHandler::default());
    late.serve(&served);
    let calls = crate::cluster_callers::DaemonCalls::new(late, room);
    let acts = crate::cluster_move::RealActs {
        daemon: calls,
        me: Arc::new(|| Some(notchling_cluster::NodeId::parse("00000000000000a1").unwrap())),
        launcher: Arc::new(notchling_engine::control::FakeLauncher::default()),
        roots: layout.roots(),
        pause: Arc::new(|_| {}),
    };
    use crate::cluster_move::Acts;
    acts.stop_codex(&codex_row);
    let rec = wired
        .outbox
        .store()
        .stop_record(&codex_row)
        .unwrap()
        .unwrap();
    assert!(
        matches!(rec.by, StopBy::Notchling { .. }),
        "got {:?}",
        rec.by
    );
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn agy_cancel_and_notchling_agent_stop_record_and_undo_through_real_store() {
    let root = temp_root("agy-agent-live");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let agy_bare = "00000000-0000-4000-8000-0000000000a2";
    let agy_row = format!("agy:{agy_bare}");
    seeded_agy(&root, agy_bare);
    let hosted_row = format!("notchling:{IDLE_HOSTED}");
    seeded_notchling(&layout.agent_dir(), IDLE_HOSTED);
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
        .call(&app_caller(), ops::AGY_CANCEL, &json!({"id": agy_row}))
        .unwrap();
    assert_eq!(
        wired
            .outbox
            .store()
            .stop_record(&agy_row)
            .unwrap()
            .unwrap()
            .by,
        StopBy::User {
            via: Some("app".into())
        }
    );
    let prev = wired
        .outbox
        .store()
        .record_stop(
            &hosted_row,
            100,
            StopBy::Agent {
                session: Some("parent".into()),
            },
        )
        .unwrap();
    let err = served.call(&app_caller(), ops::SESSION_STOP, &json!({"id": hosted_row}));
    assert!(err.is_err(), "unhosted session stop must fail");
    assert_eq!(
        wired.outbox.store().stop_record(&hosted_row).unwrap(),
        Some(prev),
        "failed unhosted stop must restore previous stop record"
    );
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn real_store_read_error_makes_live_directory_return_err_and_mark_stopped() {
    let root = temp_root("live-read-err");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let cwd = root.join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let codex_bare = "00000000-0000-4000-8000-0000000000c6";
    let codex_row = format!("codex:{codex_bare}");
    seeded_codex(&root, codex_bare);
    let hosted_row = format!("notchling:{IDLE_HOSTED}");
    seeded_notchling(&layout.agent_dir(), IDLE_HOSTED);
    let listed = Arc::new(Mutex::new(json!([])));
    let room = Arc::new(FakeRoom::default());
    let wired = crate::daemon_wiring::Wired::build(&layout, listed.clone(), room, (0, 0));
    wired.outbox.store().note_failed_stop(&codex_row);
    wired.outbox.store().note_failed_stop(&hosted_row);
    let reads = crate::daemon_wiring_setup::reads(&wired, &layout, &listed);
    let directory = crate::daemon_wiring_setup::directory(&wired, &layout, &listed, reads);
    let found = directory.find(&hosted_row).unwrap();
    assert_eq!(found.state, TargetState::Stopped);
    assert!(matches!(directory.saved_stop(&found), Some(Err(_))));
    let codex_target = crate::session_asks::Target {
        id: codex_row,
        tool: "codex",
        folder: cwd.to_string_lossy().into_owned(),
        name: "n".into(),
        remote: false,
        state: TargetState::Ended,
        also: Vec::new(),
    };
    assert!(matches!(directory.saved_stop(&codex_target), Some(Err(_))));
    wired.close();
    let _ = std::fs::remove_dir_all(&root);
}
