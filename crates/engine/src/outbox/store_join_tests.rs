use super::*;
use serde_json::json;

fn new(session: &str, text: &str) -> New {
    New {
        session: session.to_string(),
        tool: Tool::Claude,
        text: text.to_string(),
        options: None,
        via: Via::Chat,
        clear_box: false,
    }
}

fn head_of(store: &OutboxStore, rows: &[&str]) -> Vec<Row> {
    let made: Vec<Row> = rows
        .iter()
        .enumerate()
        .map(|(i, text)| store.insert(&new("s", text), 10 + i as i64).unwrap())
        .collect();
    store.take(&made[0].id, 100).unwrap().expect("taken");
    made
}

#[test]
fn the_rows_right_behind_the_head_go_with_it_in_order_after_a_blank_line() {
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one", "two", "three"]);
    let gone = store.join_behind(&made[0].id, 100).unwrap();
    assert_eq!(
        gone.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["two", "three"]
    );
    let head = store.get(&made[0].id).unwrap().unwrap();
    assert_eq!(head.text, "one\n\ntwo\n\nthree");
    assert_eq!(head.joined, 3);
    assert_eq!(head.state, State::Sending);
    assert_eq!(head.queued_ms, 10, "it keeps its place and its time");
    assert_eq!(store.list(Some("s")).unwrap().len(), 1);
}

#[test]
fn a_later_try_adds_to_the_messages_an_earlier_one_put_together() {
    for &tool in Tool::ALL {
        let store = OutboxStore::in_memory_for_tests();
        let add = |text: &str, at: i64| {
            let row = New {
                tool,
                ..new("s", text)
            };
            store.insert(&row, at).unwrap()
        };
        let head = add("one", 10);
        add("two", 11);
        add("three", 12);
        let mut whole = 1;
        for at in [100, 200] {
            store.take(&head.id, at).unwrap().expect("taken");
            whole += store.join_behind(&head.id, at).unwrap().len();
            let joined = store.get(&head.id).unwrap().unwrap().joined;
            assert_eq!(joined as usize, whole, "{tool:?} at {at}");
            let (from, why) = ([State::Sending], Some(Why::Retry));
            store
                .set_state(&head.id, &from, State::Waiting, why, None, at)
                .unwrap();
            add("four", at);
        }
    }
}

#[test]
fn a_head_with_nothing_behind_it_stays_one_message() {
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one"]);
    assert!(store.join_behind(&made[0].id, 100).unwrap().is_empty());
    let head = store.get(&made[0].id).unwrap().unwrap();
    assert_eq!(head.text, "one");
    assert_eq!(head.joined, 0);
}

#[test]
fn waiting_rows_for_a_queue_a_turn_or_a_dialog_are_joined() {
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one", "two", "three", "four"]);
    for (row, why) in [
        (&made[1], Why::Queue),
        (&made[2], Why::Turn),
        (&made[3], Why::Dialog),
    ] {
        store
            .set_state(
                &row.id,
                &[State::Queued],
                State::Waiting,
                Some(why),
                None,
                50,
            )
            .unwrap();
    }
    let gone = store.join_behind(&made[0].id, 100).unwrap();
    assert_eq!(gone.len(), 3);
    assert_eq!(
        store.get(&made[0].id).unwrap().unwrap().text,
        "one\n\ntwo\n\nthree\n\nfour"
    );
}

#[test]
fn the_join_stops_at_a_row_that_is_not_untouched() {
    for stop in ["retry", "unsure", "box", "stopped", "in_queue", "sending"] {
        let store = OutboxStore::in_memory_for_tests();
        let made = head_of(&store, &["one", "two", "three"]);
        let sql = match stop {
            "retry" => format!(
                "UPDATE outbox SET state = 'waiting', why = 'retry', tries = 1, next_ms = 999999 WHERE id = '{}'",
                made[1].id
            ),
            other => format!("UPDATE outbox SET state = '{other}' WHERE id = '{}'", made[1].id),
        };
        store.run_sql_for_tests(&sql);
        assert!(
            store.join_behind(&made[0].id, 100).unwrap().is_empty(),
            "{stop}"
        );
        assert_eq!(
            store.get(&made[2].id).unwrap().unwrap().text,
            "three",
            "{stop}"
        );
    }
}

#[test]
fn a_command_a_shell_line_other_options_and_clear_box_stop_the_join() {
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one", "two"]);
    store.run_sql_for_tests(&format!(
        "UPDATE outbox SET kind = 'command', text = '/compact' WHERE id = '{}'",
        made[1].id
    ));
    assert!(store.join_behind(&made[0].id, 100).unwrap().is_empty());

    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one", "two"]);
    store.run_sql_for_tests(&format!(
        "UPDATE outbox SET options = '{}' WHERE id = '{}'",
        json!({"model": "opus"}),
        made[1].id
    ));
    assert!(store.join_behind(&made[0].id, 100).unwrap().is_empty());

    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one", "two"]);
    store.run_sql_for_tests(&format!(
        "UPDATE outbox SET clear_box = 1 WHERE id = '{}'",
        made[1].id
    ));
    assert!(store.join_behind(&made[0].id, 100).unwrap().is_empty());
}

#[test]
fn a_head_that_is_a_command_or_clears_the_box_takes_nothing_with_it() {
    let store = OutboxStore::in_memory_for_tests();
    let command = store.insert(&new("s", "/compact"), 1).unwrap();
    store.insert(&new("s", "after"), 2).unwrap();
    store.take(&command.id, 100).unwrap().unwrap();
    assert!(store.join_behind(&command.id, 100).unwrap().is_empty());

    let mut clearing = new("t", "one");
    clearing.clear_box = true;
    let head = store.insert(&clearing, 1).unwrap();
    store.insert(&new("t", "two"), 2).unwrap();
    store.take(&head.id, 100).unwrap().unwrap();
    assert!(store.join_behind(&head.id, 100).unwrap().is_empty());
}

#[test]
fn a_row_of_another_session_or_tool_is_not_joined() {
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one"]);
    store
        .insert(&new("elsewhere", "other session"), 20)
        .unwrap();
    let mut codex = new("s", "other tool");
    codex.tool = Tool::Codex;
    store.insert(&codex, 21).unwrap();
    assert!(store.join_behind(&made[0].id, 100).unwrap().is_empty());
}

#[test]
fn the_join_stops_before_the_size_limit() {
    let store = OutboxStore::in_memory_for_tests();
    let big = "x".repeat(MAX_TEXT - 3);
    let made = head_of(&store, &[big.as_str(), "ab", "cd"]);
    let gone = store.join_behind(&made[0].id, 100).unwrap();
    assert!(gone.is_empty(), "{}", gone.len());
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &[big.as_str(), "a", "cd"]);
    let gone = store.join_behind(&made[0].id, 100).unwrap();
    assert_eq!(gone.len(), 1);
    assert_eq!(store.get(&made[2].id).unwrap().unwrap().text, "cd");
}

#[test]
fn a_held_row_is_not_joined_until_its_lease_ends() {
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one", "two"]);
    store.hold(&made[1].id, Some(500), 100).unwrap();
    assert!(store.join_behind(&made[0].id, 100).unwrap().is_empty());
    assert_eq!(store.join_behind(&made[0].id, 500).unwrap().len(), 1);
}

#[test]
fn only_a_sending_head_joins_rows() {
    let store = OutboxStore::in_memory_for_tests();
    let first = store.insert(&new("s", "one"), 1).unwrap();
    store.insert(&new("s", "two"), 2).unwrap();
    assert!(store.join_behind(&first.id, 100).unwrap().is_empty());
}

#[test]
fn a_hold_is_a_lease_edit_and_requeue_end_and_take_respects() {
    let store = OutboxStore::in_memory_for_tests();
    let row = store.insert(&new("s", "one"), 1).unwrap();
    assert_eq!(store.hold(&row.id, Some(900), 10), Ok(Change::Done));
    assert_eq!(store.get(&row.id).unwrap().unwrap().hold_ms, Some(900));
    assert_eq!(store.take(&row.id, 500), Ok(None), "held");
    assert!(store.take(&row.id, 900).unwrap().is_some(), "lease over");
    store
        .requeue(&row.id, &[State::Sending], false, 950)
        .unwrap();
    assert_eq!(store.get(&row.id).unwrap().unwrap().hold_ms, None);

    assert_eq!(store.hold(&row.id, Some(2_000), 1_000), Ok(Change::Done));
    assert_eq!(store.edit(&row.id, "one, better", 1_100), Ok(Change::Done));
    assert_eq!(store.get(&row.id).unwrap().unwrap().hold_ms, None);

    assert_eq!(store.hold(&row.id, Some(2_000), 1_200), Ok(Change::Done));
    assert_eq!(store.hold(&row.id, None, 1_300), Ok(Change::Done));
    assert_eq!(store.get(&row.id).unwrap().unwrap().hold_ms, None);
    assert_eq!(store.hold("missing", Some(1), 1), Ok(Change::Missing));
}

#[test]
fn only_a_row_that_can_still_be_edited_is_held() {
    let store = OutboxStore::in_memory_for_tests();
    let row = store.insert(&new("s", "one"), 1).unwrap();
    store.take(&row.id, 5).unwrap().unwrap();
    assert_eq!(store.hold(&row.id, Some(900), 10), Ok(Change::Busy));
}

#[test]
fn a_row_somebody_is_waiting_on_is_never_joined_and_never_carries_one() {
    let store = OutboxStore::in_memory_for_tests();
    let head = store.insert(&new("s", "one"), 10).unwrap();
    let waited = store.insert_as(&new("s", "two"), true, 11).unwrap();
    let after = store.insert(&new("s", "three"), 12).unwrap();
    assert!(waited.awaited && !head.awaited);
    store.take(&head.id, 100).unwrap().expect("taken");
    assert!(store.join_behind(&head.id, 100).unwrap().is_empty());
    assert_eq!(store.get(&waited.id).unwrap().unwrap().text, "two");
    assert_eq!(store.get(&after.id).unwrap().unwrap().text, "three");
    store.sent(&head.id).unwrap();

    let carrier = store.take(&waited.id, 200).unwrap().expect("taken");
    assert!(carrier.awaited);
    assert!(store.join_behind(&waited.id, 200).unwrap().is_empty());
    assert_eq!(store.get(&waited.id).unwrap().unwrap().text, "two");
    assert_eq!(store.get(&waited.id).unwrap().unwrap().joined, 0);
    assert_eq!(store.get(&after.id).unwrap().unwrap().text, "three");
}

#[test]
fn a_hidden_character_cannot_hide_a_shell_line_or_a_command_from_the_join() {
    for hidden in [
        "\u{200b}!ls",
        "\u{feff} !ls",
        "\u{200b}/compact",
        "\u{2060}/clear",
    ] {
        let store = OutboxStore::in_memory_for_tests();
        let made = head_of(&store, &["one", "two"]);
        store.run_sql_for_tests(&format!(
            "UPDATE outbox SET text = '{hidden}' WHERE id = '{}'",
            made[1].id
        ));
        assert!(
            store.join_behind(&made[0].id, 100).unwrap().is_empty(),
            "{hidden:?} behind"
        );
        let store = OutboxStore::in_memory_for_tests();
        let made = head_of(&store, &["one", "two"]);
        store.run_sql_for_tests(&format!(
            "UPDATE outbox SET text = '{hidden}' WHERE id = '{}'",
            made[0].id
        ));
        assert!(
            store.join_behind(&made[0].id, 100).unwrap().is_empty(),
            "{hidden:?} as the head"
        );
    }
}

#[test]
fn a_head_whose_last_try_was_left_unsent_takes_nothing_with_it() {
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one", "two"]);
    assert!(store.set_unsent(&made[0].id, true).unwrap());
    let retry = Some(Why::Retry);
    store
        .set_state(
            &made[0].id,
            &[State::Sending],
            State::Waiting,
            retry,
            None,
            101,
        )
        .unwrap();
    store.take(&made[0].id, 102).unwrap().expect("taken again");
    assert!(store.join_behind(&made[0].id, 102).unwrap().is_empty());
    assert_eq!(store.get(&made[0].id).unwrap().unwrap().text, "one");
    assert_eq!(store.list(Some("s")).unwrap().len(), 2);
}

fn hosted(text: &str) -> New {
    New {
        tool: Tool::Notchling,
        ..new("s", text)
    }
}

#[test]
fn a_notchling_head_that_was_tried_before_takes_no_rows_with_it() {
    let store = OutboxStore::in_memory_for_tests();
    let head = store.insert(&hosted("one"), 10).unwrap();
    store.insert(&hosted("two"), 11).unwrap();
    let taken = store.take(&head.id, 100).unwrap().expect("taken");
    let waits = store.set_state_of(
        &taken,
        &[State::Sending],
        State::Waiting,
        Some(Why::Retry),
        Some(200),
        150,
    );
    assert_eq!(waits, Ok(true));
    store.take(&head.id, 300).unwrap().expect("taken again");
    let gone = store.join_behind(&head.id, 300).unwrap();
    assert!(gone.is_empty(), "the host knows this id by its first text");
    assert_eq!(store.get(&head.id).unwrap().unwrap().text, "one");
    assert_eq!(store.list(Some("s")).unwrap().len(), 2);
}

#[test]
fn a_notchling_head_on_its_first_try_still_takes_the_rows_behind_it() {
    let store = OutboxStore::in_memory_for_tests();
    let head = store.insert(&hosted("one"), 10).unwrap();
    store.insert(&hosted("two"), 11).unwrap();
    store.take(&head.id, 100).unwrap().expect("taken");
    assert_eq!(store.join_behind(&head.id, 100).unwrap().len(), 1);
}

#[test]
fn a_joined_message_comes_apart_into_the_rows_it_was_made_of() {
    let store = OutboxStore::in_memory_for_tests();
    let made = head_of(&store, &["one", "two", "three"]);
    store.run_sql_for_tests(&format!(
        "UPDATE outbox SET state = 'waiting', why = 'queue' WHERE id = '{}'",
        made[1].id
    ));
    let before = store.list(Some("s")).unwrap();
    let own = &before[0];
    let others = store.join_behind(&own.id, 100).unwrap();
    let held = (others[1].id.as_str(), 500);
    let early = store.part(own, &others, held, 200);
    assert_eq!(early, Ok(false), "it is on its way");
    store.untake(&own.id, false, 0, 150).unwrap();
    assert_eq!(store.part(own, &others, held, 200), Ok(true));
    let after = store.list(Some("s")).unwrap();
    let last = Row {
        hold_ms: Some(500),
        ..before[2].clone()
    };
    assert_eq!(after[1..], [before[1].clone(), last]);
    let head = &after[0];
    assert_eq!((head.text.as_str(), head.joined, head.n), ("one", 0, own.n));
    assert_eq!((head.state, head.attempt_ms), (State::Queued, None));
    let again = store.part(own, &others, held, 300);
    assert_eq!(again, Ok(false), "it is apart already");
    assert_eq!(store.list(Some("s")).unwrap(), after);
}

#[test]
fn a_removal_by_words_takes_only_a_row_that_says_them_and_is_not_on_its_way() {
    let store = OutboxStore::in_memory_for_tests();
    let row = head_of(&store, &["one"]).remove(0);
    let remove = |words: &str| store.remove_words(&row.id, words).unwrap().0;
    assert_eq!(remove("one"), Change::Busy, "it is on its way");
    assert_eq!(remove("two"), Change::Busy, "whatever it says");
    store.untake(&row.id, false, 0, 150).unwrap();
    assert_eq!(remove("two"), Change::Stale);
    assert!(store.get(&row.id).unwrap().is_some());
    assert_eq!(remove("one"), Change::Done);
    assert_eq!(remove("one"), Change::Missing);
}

#[test]
fn an_agents_words_are_never_joined_with_the_users_but_the_users_own_are() {
    for (first_via, second_via, joined) in [
        (Via::Agent, Via::Chat, 0),
        (Via::Chat, Via::Agent, 0),
        (Via::Phone, Via::Agent, 0),
        (Via::Phone, Via::Chat, 1),
        (Via::Agent, Via::Agent, 1),
    ] {
        let store = OutboxStore::in_memory_for_tests();
        let head = store
            .insert(
                &New {
                    via: first_via,
                    ..new("s", "one")
                },
                10,
            )
            .unwrap();
        store
            .insert(
                &New {
                    via: second_via,
                    ..new("s", "two")
                },
                11,
            )
            .unwrap();
        store.take(&head.id, 100).unwrap().expect("taken");
        assert_eq!(
            store.join_behind(&head.id, 100).unwrap().len(),
            joined,
            "{first_via:?} vs {second_via:?}"
        );
    }
}
