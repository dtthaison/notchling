use super::rig::*;
use super::*;

fn lines(row: &Consent) -> Vec<String> {
    row.facts
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["line"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn switching_main_to_a_lanes_account_is_one_card_that_names_the_lane_move() {
    let r = rig("swap-card");
    let id = r.card("switch", json!({"account": r.acct(A3)}));
    let row = r.row(&id);
    assert_eq!(row.target, format!("switch:{}", r.acct(A3)));
    assert_eq!(row.change["before"], r.acct(A1));
    assert_eq!(
        row.change["laneMove"],
        json!({"lane": r.lane("cat"), "from": r.acct(A3), "to": r.acct(A1)})
    );
    assert_eq!(
        row.change["apply"],
        json!({"op": ops::ACCOUNTS_SWITCH,
            "args": {"id": r.acct(A3), "laneTo": r.acct(A1),
                "lane": r.lane("cat"), "before": r.acct(A1)}})
    );
    assert_eq!(
        lines(&row),
        [
            "consent-account",
            "consent-account-switch",
            "consent-lane-name",
            "consent-lane-switch",
            "consent-lane-sessions"
        ]
    );
    assert_eq!(row.facts[2]["args"], json!({"lane": "cat"}));
    assert_eq!(
        row.facts[3]["args"]["before"],
        row.facts[0]["args"]["account"]
    );
    assert_eq!(row.facts[4]["args"]["count"], 1);

    r.apply(
        &id,
        json!({"active": A3, "laneMoved": {"lane": "cat", "from": A3, "to": A1}}),
    )
    .unwrap();

    assert_eq!(
        r.ran()[0].1,
        json!({"id": A3, "laneTo": A1, "lane": "cat", "before": A1})
    );
    assert_eq!(
        r.row(&id).result,
        Some(
            json!({"action": "switch", "done": true, "account": r.acct(A3),
            "laneMove": {"lane": r.lane("cat"), "from": r.acct(A3), "to": r.acct(A1)}})
        )
    );
}

#[test]
fn a_switch_that_moves_no_lane_stays_as_it_was() {
    let r = rig("swap-none");
    let id = r.card("switch", json!({"account": r.acct(A2)}));
    let row = r.row(&id);
    assert!(row.change["laneMove"].is_null());
    assert_eq!(
        row.change["apply"],
        json!({"op": ops::ACCOUNTS_SWITCH, "args": {"id": r.acct(A2), "plain": true}})
    );
    assert_eq!(lines(&row), ["consent-account", "consent-account-switch"]);
    r.apply(&id, json!({"active": A2})).unwrap();
    assert_eq!(r.ran()[0].1, json!({"id": A2, "plain": true}));
    assert_eq!(
        r.row(&id).result,
        Some(json!({"action": "switch", "done": true, "account": r.acct(A2)}))
    );
}

#[test]
fn with_no_main_login_the_lane_goes_to_a_free_account_of_the_same_organization() {
    let r = rig("swap-fallback");
    r.book.with(|w| {
        w.snap.active = None;
        w.snap.accounts[0].needs_login = true;
    });
    let id = r.card("switch", json!({"account": r.acct(A3)}));
    let row = r.row(&id);
    assert_eq!(row.change["before"], Value::Null);
    assert_eq!(row.change["laneMove"]["to"], r.acct(A2));
    assert_eq!(
        row.change["apply"]["args"],
        json!({"id": r.acct(A3), "laneTo": r.acct(A2),
            "lane": r.lane("cat"), "before": Value::Null})
    );
    assert_eq!(lines(&row)[1], "consent-account-switch-first");
}

#[test]
fn with_nothing_to_hand_over_the_card_says_why_and_is_refused() {
    let r = rig("swap-nothing");
    r.book.with(|w| {
        w.snap.active = None;
        w.snap.accounts.retain(|a| a.id == A3 || a.id == A4);
    });
    let e = r.ask("switch", json!({"account": r.acct(A3)})).unwrap_err();
    assert_eq!(reason(&e), "in_lane");
    assert!(
        e.message.contains("no other signed-in account is free"),
        "{}",
        e.message
    );
    assert_eq!(r.open_count(), 0);
}

#[test]
fn the_lane_never_moves_to_an_account_of_another_organization() {
    let r = rig("swap-owner");
    r.book.with(|w| {
        w.snap.active = None;
        w.snap
            .accounts
            .retain(|a| a.id == A3 || a.id == A4 || a.id == A6);
    });
    let e = r.ask("switch", json!({"account": r.acct(A3)})).unwrap_err();
    assert_eq!(reason(&e), "in_lane");
}

#[test]
fn a_main_login_of_another_organization_is_never_swapped() {
    let r = rig("swap-never");
    r.book.with(|w| {
        w.listing[0].1[0].1 = Some(OTHER.to_string());
    });
    let e = r.ask("switch", json!({"account": r.acct(A3)})).unwrap_err();
    assert_eq!(reason(&e), "never");
}

#[test]
fn a_card_goes_stale_when_the_lane_would_move_somewhere_else() {
    let r = rig("swap-stale");
    let id = r.card("switch", json!({"account": r.acct(A3)}));
    r.book.with(|w| {
        w.snap.active = Some(A2.to_string());
    });
    let e = r.apply(&id, json!({})).unwrap_err();
    assert_eq!(reason(&e), "stale");
    assert!(r.ran().is_empty());
}

#[test]
fn a_swap_that_ran_without_moving_the_lane_does_not_claim_it_did() {
    let r = rig("swap-unmoved");
    let id = r.card("switch", json!({"account": r.acct(A3)}));
    r.apply(&id, json!({"active": A3})).unwrap();
    assert_eq!(
        r.row(&id).result,
        Some(json!({"action": "switch", "done": true, "account": r.acct(A3)}))
    );
}

#[test]
fn the_apply_carries_the_lane_and_the_main_login_the_card_was_for() {
    let r = rig("swap-expect");
    r.book.with(|w| {
        w.snap.active = None;
        w.snap.accounts[0].needs_login = true;
    });
    let id = r.card("switch", json!({"account": r.acct(A3)}));
    r.apply(&id, json!({"active": A3})).unwrap();
    assert_eq!(
        r.ran()[0].1,
        json!({"id": A3, "laneTo": A2, "lane": "cat", "before": Value::Null})
    );
}
