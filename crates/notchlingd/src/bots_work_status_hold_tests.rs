use super::*;

fn pending(w: &Work, count: u64) {
    for n in 1..=count {
        w.issue(n, true, Some("Todo"));
        w.branch(&format!("agent/{n}-x"));
    }
}

fn credentials_prefix() -> String {
    format!("{NOTICE_PREFIX}{}:credentials", REPO.to_ascii_lowercase())
}

#[test]
fn a_key_that_is_unavailable_for_75_minutes_gives_up_no_item_and_the_moves_follow_when_it_works() {
    let w = work("ws-key-unavailable");
    pending(&w, 3);
    w.fail_key(Some(Failure::Failed("key_unavailable")));
    for minute in (0..=75).step_by(5) {
        assert_eq!(w.tick_at(minute).moved, []);
    }
    assert_eq!(w.writes(), 0);
    assert!(w.notice_ids(NOTICE_PREFIX).len() <= 1);
    assert_eq!(w.notices(NOTICE_PREFIX), 0);
    assert!(w.watch().fails.is_empty());
    assert_eq!(w.held(), None);
    w.fail_key(None);
    assert_eq!(w.tick_at(80).moved.len(), 3);
    assert_eq!(w.writes(), 3);
    assert!(w.watch().fails.is_empty());
}

#[test]
fn a_vault_that_is_unavailable_is_waited_for_without_counting_against_items() {
    let w = work("ws-vault-unavailable");
    pending(&w, 2);
    w.fail_key(Some(Failure::Refused("vault_unavailable")));
    for minute in (0..=75).step_by(5) {
        assert_eq!(w.tick_at(minute).moved, []);
    }
    assert!(w.watch().fails.is_empty());
    assert_eq!(w.notices(NOTICE_PREFIX), 0);
    w.fail_key(None);
    assert_eq!(w.tick_at(80).moved.len(), 2);
}

#[test]
fn a_key_that_is_refused_blocks_the_repo_with_one_notice_and_no_item_failure() {
    for reason in ["key_denied", "key_not_released", "key_invalid"] {
        let w = work("ws-key-refused");
        pending(&w, 3);
        w.fail_key(Some(Failure::Refused(reason)));
        assert_eq!(w.tick_at(0).moved, []);
        assert_eq!(w.key_asked(), 1);
        for minute in (5..=75).step_by(5) {
            assert_eq!(w.tick_at(minute).moved, []);
        }
        assert_eq!(w.key_asked(), 1);
        assert_eq!(w.notices(&credentials_prefix()), 1);
        assert_eq!(w.notice_ids(NOTICE_PREFIX).len(), 1);
        assert!(w.watch().fails.is_empty());
        assert_eq!(w.held(), Some("credentials"));
        assert_eq!(w.writes(), 0);
    }
}

#[test]
fn a_rejected_installation_token_blocks_the_repo_as_credentials() {
    for status in [401, 403] {
        let w = work("ws-token-refused");
        pending(&w, 2);
        w.write.fail_next("GET", "/installation", status);
        assert_eq!(w.tick_at(0).moved, []);
        for minute in [5, 10, 60] {
            assert_eq!(w.tick_at(minute).moved, []);
        }
        assert_eq!(w.write.mints(), 0);
        assert_eq!(w.notices(&credentials_prefix()), 1);
        assert!(w.watch().fails.is_empty());
        assert_eq!(w.held(), Some("credentials"));
    }
}

#[test]
fn a_credentials_hold_ends_after_six_hours_and_holds_again_when_it_fails_the_same_way() {
    let w = work("ws-credentials-hold");
    pending(&w, 1);
    w.fail_key(Some(Failure::Refused("key_denied")));
    assert_eq!(w.tick_at(0).moved, []);
    assert_eq!(w.key_asked(), 1);
    for minute in [5, 60, 359] {
        w.tick_at(minute);
    }
    assert_eq!(w.key_asked(), 1);
    w.tick_at(360);
    assert_eq!(w.key_asked(), 2);
    assert_eq!(w.held(), Some("credentials"));
    for minute in [365, 600, 719] {
        w.tick_at(minute);
    }
    assert_eq!(w.key_asked(), 2);
    w.tick_at(720);
    assert_eq!(w.key_asked(), 3);
    assert_eq!(w.held(), Some("credentials"));
    w.fail_key(None);
    assert_eq!(
        w.tick_at(1080).moved,
        [(REPO.to_string(), 1, "In progress")]
    );
    assert_eq!(w.held(), None);
    assert!(w.watch().fails.is_empty());
}

#[test]
fn a_no_app_hold_ends_after_six_hours_with_no_change_to_the_app() {
    let w = work("ws-no-app-ends");
    pending(&w, 1);
    lock(&w.app).id = None;
    assert_eq!(w.tick_at(0).moved, []);
    let reads = w.reads();
    for minute in [5, 120, 359] {
        w.tick_at(minute);
    }
    assert_eq!(w.reads(), reads);
    w.tick_at(360);
    assert!(w.reads() > reads);
    assert_eq!(w.held(), Some("no_app"));
    let after = w.reads();
    for minute in [365, 600, 719] {
        w.tick_at(minute);
    }
    assert_eq!(w.reads(), after);
    assert_eq!(w.notice_ids(NOTICE_PREFIX).len(), 1);
}

#[test]
fn a_permission_hold_ends_after_six_hours_with_no_change_to_the_app() {
    let w = work("ws-permission-ends");
    pending(&w, 1);
    w.write.fail_next("POST", "/graphql", 403);
    w.write.fail_next("POST", "/graphql", 403);
    assert_eq!(w.tick_at(0).moved, []);
    assert_eq!(w.writes(), 1);
    for minute in [5, 120, 359] {
        w.tick_at(minute);
    }
    assert_eq!(w.writes(), 1);
    w.tick_at(360);
    assert_eq!(w.writes(), 2);
    assert_eq!(w.held(), Some("permission"));
    for minute in [365, 719] {
        w.tick_at(minute);
    }
    assert_eq!(w.writes(), 2);
    assert_eq!(w.tick_at(720).moved, [(REPO.to_string(), 1, "In progress")]);
    assert_eq!(w.held(), None);
    assert_eq!(w.notice_ids(NOTICE_PREFIX).len(), 1);
}

#[test]
fn bot_status_says_why_work_status_is_held() {
    use crate::consent_testkit::agent_caller;
    use crate::op_group::OpGroup;
    let w = work("ws-held-shown");
    pending(&w, 1);
    w.issue(9, true, Some("Todo"));
    let g = crate::bots_verify_ops::VerifyOps::new(w.r.verifier.clone(), w.r.ops.ops.clone());
    g.bind_poster(w.poster.clone());
    let ask = || {
        g.call(
            &agent_caller(),
            notchling_local_api::ops::BOTS_ISSUE_STATUS_GET,
            &json!({"number": 9}),
        )
        .unwrap()["workStatus"]
            .clone()
    };
    assert_eq!(ask()["held"], Value::Null);
    w.fail_key(Some(Failure::Refused("key_denied")));
    w.tick_at(0);
    assert_eq!(ask()["held"], "credentials");
    assert_eq!(ask()["on"], true);
    w.r.ops.store.put_work_status(PROJECT, false).unwrap();
    assert_eq!(ask()["held"], Value::Null);
}

#[test]
fn a_list_that_is_not_found_halts_for_five_minutes_with_one_notice() {
    for status in [404, 403] {
        let w = work("ws-list-gone");
        pending(&w, 1);
        *lock(&w.board.list_status) = Some(status);
        assert_eq!(w.tick_at(0).moved, []);
        let reads = w.reads();
        for minute in [1, 2, 4] {
            assert_eq!(w.tick_at(minute).moved, []);
        }
        assert_eq!(w.reads(), reads);
        w.tick_at(5);
        assert!(w.reads() > reads);
        let prefix = format!("{NOTICE_PREFIX}{}:unreadable", REPO.to_ascii_lowercase());
        assert_eq!(w.notice_ids(&prefix).len(), 1, "status {status}");
        *lock(&w.board.list_status) = None;
        assert_eq!(w.tick_at(10).moved, [(REPO.to_string(), 1, "In progress")]);
    }
}

#[test]
fn a_list_that_times_out_is_tried_again_after_a_minute_without_a_notice() {
    let w = work("ws-list-server");
    pending(&w, 1);
    *lock(&w.board.list_status) = Some(500);
    assert_eq!(w.tick_at(0).moved, []);
    let reads = w.reads();
    w.tick_at(1);
    assert!(w.reads() > reads);
    assert_eq!(w.notices(NOTICE_PREFIX), 0);
}

#[test]
fn a_rate_limited_graphql_reply_holds_the_repo() {
    let w = work("ws-graphql-rate");
    pending(&w, 1);
    lock(&w.board.limited_reply).replace(true);
    assert_eq!(w.tick_at(0).moved, []);
    let reads = w.reads();
    for minute in [5, 10, 14] {
        w.tick_at(minute);
    }
    assert_eq!(w.reads(), reads);
    assert!(w.watch().fails.is_empty());
    lock(&w.board.limited_reply).take();
    assert_eq!(w.tick_at(15).moved, [(REPO.to_string(), 1, "In progress")]);
}

#[test]
fn a_board_whose_status_is_named_in_progress_settles_a_left_over_intent() {
    let w = work("ws-title-case");
    *lock(&w.board.progress) = Some("In Progress".to_string());
    let repo = notchling_engine::github::Repo::parse(REPO).unwrap();
    let key = notchling_engine::bots::work_status::ledger_key(&repo, 142, "In Progress");
    let item = format!("{}#142", REPO.to_ascii_lowercase());
    let intended =
        w.r.ops
            .store
            .work_intent(notchling_engine::bots::publish_ledger::Intent {
                key: &key,
                scope: notchling_engine::bots::publish_ledger::Scope {
                    organization: "o",
                    project: PROJECT,
                    item: &item,
                    state: "work_status",
                    attempt: 0,
                    step: "set_status",
                    index: None,
                    run: None,
                },
                action: "set_status",
                target: "In Progress",
                sha: None,
                now: NOW_MS - 1,
            })
            .unwrap();
    assert_eq!(intended.row.state, "intent");
    w.issue(142, true, Some("In Progress"));
    w.branch("agent/142-x");
    assert_eq!(w.tick_at(0).moved, []);
    assert!(w.moves().is_empty());
    let done = w.r.ops.store.work_moves(PROJECT, 0, 10).unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].state, "done");
}
