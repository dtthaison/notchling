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
fn a_key_that_is_unavailable_twice_is_waited_for_and_the_third_time_blocks_as_credentials() {
    let w = work("ws-key-unavailable");
    pending(&w, 3);
    w.fail_key(Some(Failure::Failed("key_unavailable")));
    for minute in [0, 5] {
        assert_eq!(w.tick_at(minute).moved, []);
        assert_eq!(w.held(), None);
    }
    assert_eq!(w.notices(NOTICE_PREFIX), 0);
    assert_eq!(w.tick_at(10).moved, []);
    assert_eq!(w.held(), Some("credentials"));
    assert_eq!(w.notices(&credentials_prefix()), 1);
    assert_eq!(w.key_asked(), 3);
    for minute in (15..=75).step_by(5) {
        assert_eq!(w.tick_at(minute).moved, []);
    }
    assert_eq!(w.key_asked(), 3);
    assert_eq!(w.writes(), 0);
    assert!(w.watch().fails.is_empty());
    assert_eq!(w.notice_ids(NOTICE_PREFIX).len(), 1);
    w.fail_key(None);
    assert_eq!(w.tick_at(369).moved, []);
    assert_eq!(w.tick_at(370).moved.len(), 3);
    assert_eq!(w.held(), None);
}

#[test]
fn a_key_that_works_in_between_resets_the_count_of_unavailable_answers() {
    let w = work("ws-key-unavailable-reset");
    pending(&w, 1);
    w.fail_key(Some(Failure::Failed("key_unavailable")));
    w.tick_at(0);
    w.tick_at(5);
    assert_eq!(w.watch().unavailable, 2);
    w.fail_key(None);
    assert_eq!(w.tick_at(10).moved, [(REPO.to_string(), 1, "In progress")]);
    assert_eq!(w.watch().unavailable, 0);
    assert_eq!(w.held(), None);
}

#[test]
fn a_vault_that_is_unavailable_three_times_blocks_without_counting_against_items() {
    let w = work("ws-vault-unavailable");
    pending(&w, 2);
    w.fail_key(Some(Failure::Refused("vault_unavailable")));
    for minute in (0..=75).step_by(5) {
        assert_eq!(w.tick_at(minute).moved, []);
    }
    assert!(w.watch().fails.is_empty());
    assert_eq!(w.held(), Some("credentials"));
    assert_eq!(w.notice_ids(NOTICE_PREFIX).len(), 1);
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

#[test]
fn a_422_from_the_token_call_blocks_the_repo_and_calls_nothing_for_an_hour() {
    let w = work("ws-token-422");
    pending(&w, 2);
    w.write.fail_next("POST", "access_tokens", 422);
    assert_eq!(w.tick_at(0).moved, []);
    assert_eq!(w.held(), Some("permission"));
    let permission = format!("{NOTICE_PREFIX}{}:permission", REPO.to_ascii_lowercase());
    assert_eq!(w.notices(&permission), 1);
    let calls = w.write.calls().len();
    let asked = w.key_asked();
    let reads = w.reads();
    for minute in 1..60 {
        assert_eq!(w.tick_at(minute).moved, []);
    }
    assert_eq!(w.write.calls().len(), calls);
    assert_eq!(w.key_asked(), asked);
    assert_eq!(w.reads(), reads);
    assert_eq!(w.notice_ids(NOTICE_PREFIX).len(), 1);
    assert!(w.watch().fails.is_empty());
}

#[test]
fn a_token_answer_nobody_knows_holds_for_five_minutes_with_one_notice() {
    let w = work("ws-token-odd");
    pending(&w, 1);
    w.write.fail_next("POST", "access_tokens", 418);
    assert_eq!(w.tick_at(0).moved, []);
    assert_eq!(w.held(), None);
    let asked = w.key_asked();
    for minute in 1..5 {
        w.tick_at(minute);
    }
    assert_eq!(w.key_asked(), asked);
    let token = format!("{NOTICE_PREFIX}{}:token", REPO.to_ascii_lowercase());
    assert_eq!(w.notice_ids(&token).len(), 1);
    assert!(w.watch().fails.is_empty());
    assert_eq!(w.tick_at(5).moved, [(REPO.to_string(), 1, "In progress")]);
}

#[test]
fn a_token_call_that_times_out_or_fails_on_the_server_is_tried_again_after_a_minute() {
    let w = work("ws-token-500");
    pending(&w, 1);
    w.write.fail_next("POST", "access_tokens", 502);
    assert_eq!(w.tick_at(0).moved, []);
    assert_eq!(w.notices(NOTICE_PREFIX), 0);
    assert_eq!(w.tick_at(1).moved, [(REPO.to_string(), 1, "In progress")]);
}

#[test]
fn a_list_that_fails_in_odd_ways_backs_off_and_raises_one_notice_after_five() {
    let w = work("ws-list-backoff");
    pending(&w, 1);
    *lock(&w.board.list_status) = Some(418);
    let unreadable = format!("{NOTICE_PREFIX}{}:unreadable", REPO.to_ascii_lowercase());
    let schedule = [0, 1, 3, 7, 15, 31, 63];
    for (round, pair) in schedule.windows(2).enumerate() {
        let before = w.reads();
        w.tick_at(pair[0]);
        assert!(w.reads() > before, "minute {}", pair[0]);
        assert_eq!(
            w.notice_ids(&unreadable).len(),
            usize::from(round >= 4),
            "round {round}"
        );
        let waiting = w.reads();
        w.tick_at(pair[1] - 1);
        assert_eq!(w.reads(), waiting, "before minute {}", pair[1]);
    }
    assert_eq!(w.watch().list_fails, 6);
    *lock(&w.board.list_status) = None;
    assert_eq!(w.tick_at(63).moved, [(REPO.to_string(), 1, "In progress")]);
    assert_eq!(w.watch().list_fails, 0);
}

#[test]
fn gh_signed_out_for_three_hours_costs_few_calls_and_raises_one_notice() {
    let w = work("ws-gh-out");
    pending(&w, 1);
    w.board.get_down.store(true, Ordering::SeqCst);
    w.board.graphql_down.store(true, Ordering::SeqCst);
    let unreadable = format!("{NOTICE_PREFIX}{}:unreadable", REPO.to_ascii_lowercase());
    let before = w.reads();
    for minute in 0..180 {
        w.tick_at(minute);
    }
    let calls = w.reads() - before;
    assert!(calls <= 10, "{calls} calls");
    assert_eq!(w.notice_ids(NOTICE_PREFIX).len(), 1);
    assert_eq!(w.notice_ids(&unreadable).len(), 1);
}

#[test]
fn one_blip_from_gh_recovers_within_a_minute() {
    let w = work("ws-gh-blip");
    pending(&w, 1);
    w.board.get_down.store(true, Ordering::SeqCst);
    assert_eq!(w.tick_at(0).moved, []);
    w.board.get_down.store(false, Ordering::SeqCst);
    assert_eq!(w.tick_at(1).moved, [(REPO.to_string(), 1, "In progress")]);
    assert_eq!(w.watch().list_fails, 0);
}

#[test]
fn per_item_reads_that_keep_failing_back_off_and_raise_one_notice() {
    let w = work("ws-item-out");
    pending(&w, 1);
    w.board.graphql_down.store(true, Ordering::SeqCst);
    let unreadable = format!("{NOTICE_PREFIX}{}:unreadable", REPO.to_ascii_lowercase());
    let before = w.reads();
    for minute in 0..180 {
        w.tick_at(minute);
    }
    let calls = w.reads() - before;
    assert!(calls <= 24, "{calls} calls");
    assert_eq!(w.notice_ids(&unreadable).len(), 1);
    assert_eq!(w.watch().list_fails, 0);
    assert!(w.watch().step_fails >= 5);
    w.board.graphql_down.store(false, Ordering::SeqCst);
    w.tick_at(240);
    assert_eq!(w.watch().step_fails, 0);
}

#[test]
fn a_token_call_that_keeps_failing_on_the_server_backs_off_and_raises_one_notice() {
    let w = work("ws-token-out");
    pending(&w, 1);
    let token = format!("{NOTICE_PREFIX}{}:token", REPO.to_ascii_lowercase());
    for minute in 0..180 {
        w.write.fail_next("POST", "access_tokens", 502);
        w.tick_at(minute);
    }
    assert!(w.watch().step_fails >= 5);
    assert_eq!(w.notice_ids(&token).len(), 1);
    assert!(w.reads() < 60);
}

#[test]
fn a_good_branch_read_clears_the_list_count_even_when_the_tick_then_fails() {
    let w = work("ws-list-reset");
    pending(&w, 1);
    *lock(&w.board.list_status) = Some(418);
    w.tick_at(0);
    w.tick_at(1);
    assert_eq!(w.watch().list_fails, 2);
    *lock(&w.board.list_status) = None;
    w.board.graphql_down.store(true, Ordering::SeqCst);
    w.tick_at(3);
    assert_eq!(w.watch().list_fails, 0);
    assert_eq!(w.watch().step_fails, 1);
}

#[test]
fn a_good_read_that_ends_in_a_retry_clears_the_failed_read_count() {
    let w = work("ws-retry-reset");
    pending(&w, PER_TICK as u64 + 1);
    w.board.graphql_down.store(true, Ordering::SeqCst);
    for minute in [0, 60, 120] {
        w.tick_at(minute);
    }
    assert_eq!(w.watch().step_fails, 3);
    w.board.graphql_down.store(false, Ordering::SeqCst);
    w.tick_at(240);
    assert_eq!(w.watch().step_fails, 0);
}
