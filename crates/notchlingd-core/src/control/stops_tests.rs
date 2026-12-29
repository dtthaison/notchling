use super::*;
use crate::acting_ops::{ActingOps, NoTerminal};
use crate::acting_ops_tests::FakeRoom;
use notchling_engine::outbox::OutboxStore;
use notchling_engine::sessions::Roots;
use notchling_local_api::{ApiError, ErrorCode};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn test_outbox() -> Arc<OutboxOps> {
    let store = Arc::new(OutboxStore::in_memory_for_tests());
    let roots = Roots {
        main_dir: PathBuf::from("test-main"),
        lanes_file: PathBuf::from("test-lanes"),
    };
    let acting = Arc::new(crate::acting::Acting::in_memory(true));
    Arc::new(OutboxOps::new(
        store,
        Arc::new(Mutex::new(serde_json::json!([]))),
        roots,
        acting,
        Arc::new(FakeRoom::default()),
        None,
    ))
}

fn test_acting(outbox: Arc<OutboxOps>) -> ActingOps {
    let roots = Roots {
        main_dir: PathBuf::from("test-main"),
        lanes_file: PathBuf::from("test-lanes"),
    };
    let acting = ActingOps::new(
        Arc::new(crate::acting::Acting::in_memory(true)),
        Arc::new(Mutex::new(serde_json::json!([]))),
        roots,
        Arc::new(FakeRoom::default()),
        Box::new(NoTerminal),
    );
    acting.attach_outbox(outbox);
    acting
}

#[test]
fn record_stop_with_gives_new_seq_on_repeat_stop_and_blocks_agent_overwrite() {
    let outbox = test_outbox();
    let user = StopBy::User {
        via: Some("app".into()),
    };
    record_stop_with(Some(&outbox), "codex:1", user.clone(), || Ok(())).unwrap();
    let first = outbox.store().stop_record("codex:1").unwrap().unwrap();
    let before = stop_before_in(Some(&outbox), "codex:1");
    record_stop_with(Some(&outbox), "codex:1", user.clone(), || Ok(())).unwrap();
    let second = outbox.store().stop_record("codex:1").unwrap().unwrap();
    assert_eq!(second.by, first.by);
    assert!(second.seq > first.seq, "{first:?} vs {second:?}");
    with_stopper(user.clone(), || {
        clear_stop_after_in(Some(&outbox), "codex:1", before)
    });
    assert_eq!(
        outbox.store().stop_record("codex:1").unwrap(),
        Some(second.clone())
    );
    record_stop_with(
        Some(&outbox),
        "codex:1",
        StopBy::Agent {
            session: Some("parent".into()),
        },
        || Ok(()),
    )
    .unwrap();
    let third = outbox.store().stop_record("codex:1").unwrap().unwrap();
    assert_eq!(third, second);
}

#[test]
fn record_stop_with_undo_checks_own_seq_and_keeps_unknown_outcomes() {
    let outbox = test_outbox();
    let prev = outbox
        .store()
        .record_stop(
            "codex:1",
            10,
            StopBy::Agent {
                session: Some("parent".into()),
            },
        )
        .unwrap();
    let err = record_stop_with::<()>(
        Some(&outbox),
        "codex:1",
        StopBy::User {
            via: Some("app".into()),
        },
        || Err(ApiError::bad_request("not running")),
    );
    assert!(err.is_err());
    assert_eq!(
        outbox.store().stop_record("codex:1").unwrap(),
        Some(prev.clone())
    );

    let newer = StopBy::User {
        via: Some("phone".into()),
    };
    let err = record_stop_with::<()>(
        Some(&outbox),
        "codex:1",
        StopBy::User {
            via: Some("app".into()),
        },
        || {
            outbox
                .store()
                .record_stop("codex:1", 20, newer.clone())
                .unwrap();
            Err(ApiError::bad_request("not running"))
        },
    );
    assert!(err.is_err());
    assert_eq!(
        outbox.store().stop_record("codex:1").unwrap().unwrap().by,
        newer
    );

    let err = record_stop_with::<()>(
        Some(&outbox),
        "codex:2",
        StopBy::User {
            via: Some("app".into()),
        },
        || Err(ApiError::new(ErrorCode::Failed, "unknown outcome")),
    );
    assert!(err.is_err());
    assert_eq!(
        outbox.store().stop_record("codex:2").unwrap().unwrap().by,
        StopBy::User {
            via: Some("app".into()),
        }
    );
}

#[test]
fn clear_stop_after_in_keeps_user_stop_on_agent_send_and_on_concurrent_stop() {
    let outbox = test_outbox();
    let user = StopBy::User {
        via: Some("app".into()),
    };
    let saved = outbox
        .store()
        .record_stop("codex:1", 10, user.clone())
        .unwrap();
    let before = stop_before_in(Some(&outbox), "codex:1");
    with_stopper(
        StopBy::Agent {
            session: Some("parent".into()),
        },
        || clear_stop_after_in(Some(&outbox), "codex:1", before),
    );
    assert_eq!(outbox.store().stop_record("codex:1").unwrap(), Some(saved));

    let newer = outbox
        .store()
        .record_stop(
            "codex:1",
            20,
            StopBy::User {
                via: Some("phone".into()),
            },
        )
        .unwrap();
    with_stopper(user.clone(), || {
        clear_stop_after_in(Some(&outbox), "codex:1", before)
    });
    assert_eq!(outbox.store().stop_record("codex:1").unwrap(), Some(newer));

    let after = stop_before_in(Some(&outbox), "codex:1");
    with_stopper(user, || {
        clear_stop_after_in(Some(&outbox), "codex:1", after)
    });
    assert_eq!(outbox.store().stop_record("codex:1").unwrap(), None);
}

#[test]
fn forget_stop_never_deletes_a_newer_outbox_stopped_key() {
    let outbox = test_outbox();
    let acting = test_acting(outbox.clone());
    outbox.store().note_stop("job-1", 1_000).unwrap();
    outbox.store().note_stop("job-1", 2_000).unwrap();
    acting.forget_stop("job-1", Some(1_000));
    assert_eq!(outbox.store().stop_noted("job-1").unwrap(), Some(2_000));
}

#[test]
fn save_stop_does_not_write_a_session_stop_row_for_claude_jobs() {
    let outbox = test_outbox();
    let acting = test_acting(outbox.clone());
    let at = acting.save_stop("job-9");
    assert_eq!(outbox.store().stop_noted("job-9").unwrap(), Some(at));
    outbox.store().forget_stop("job-9", at).unwrap();
    assert_eq!(outbox.store().stop_record("job-9").unwrap(), None);
}

#[test]
fn failed_stop_is_retried_by_next_user_stop_and_cleared_by_user_message() {
    let outbox = test_outbox();
    let store = outbox.store();
    let user = StopBy::User {
        via: Some("app".into()),
    };
    store.run_sql_for_tests(
        "CREATE TRIGGER block_stop BEFORE INSERT ON meta
         WHEN NEW.key LIKE 'session.stop:%'
         BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    );
    record_stop_with(Some(&outbox), "codex:retry", user.clone(), || Ok(())).unwrap();
    assert!(store.stop_record("codex:retry").is_err());
    store.run_sql_for_tests("DROP TRIGGER block_stop;");
    record_stop_with(
        Some(&outbox),
        "codex:retry",
        StopBy::Agent {
            session: Some("parent".into()),
        },
        || Ok(()),
    )
    .unwrap();
    assert!(
        store.stop_record("codex:retry").is_err(),
        "an agent stop must not retry over a failed user stop"
    );
    record_stop_with(Some(&outbox), "codex:retry", user.clone(), || Ok(())).unwrap();
    let saved = store.stop_record("codex:retry").unwrap().unwrap();
    assert_eq!(saved.by, user);

    store
        .record_stop(
            "codex:msg",
            50,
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
    record_stop_with(Some(&outbox), "codex:msg", user.clone(), || Ok(())).unwrap();
    assert!(store.stop_record("codex:msg").is_err());
    store.run_sql_for_tests("DROP TRIGGER block_stop;");
    let before = stop_before_in(Some(&outbox), "codex:msg");
    with_stopper(user, || {
        clear_stop_after_in(Some(&outbox), "codex:msg", before)
    });
    assert_eq!(store.stop_record("codex:msg").unwrap(), None);
}
