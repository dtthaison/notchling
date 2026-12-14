use super::*;
use crate::bots_reach::tests::{dir, link, maker, FleetReach};
use std::sync::atomic::Ordering as AtomicOrdering;

fn pinned_rig(
    tag: &str,
) -> (
    crate::bots_reach::tests::Dir,
    Arc<PersonalOps>,
    Arc<crate::bots_reach::tests::LinkFleet>,
    crate::setup_testkit::Cards,
) {
    let d = dir();
    let (spawn, _) = held();
    let ops = installed(&d.0, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    let cards = personal_cards(tag);
    ops.bind_consent(cards.consent.clone());
    let fleet = link(&d.0, maker());
    ops.bind_reach(Arc::new(FleetReach(fleet.clone(), d.0.clone())));
    (d, ops, fleet, cards)
}

#[test]
fn an_agent_pin_asks_on_a_card_and_only_a_marked_member_can_take_the_bot() {
    let (_d, ops, _fleet, cards) = pinned_rig("machine-pin");
    let unknown = ops
        .call(
            &agent(),
            ops::BOTS_PIN,
            &json!({"bot": "assistant", "node": "far"}),
        )
        .expect_err("not in org");
    assert_eq!(reason(&unknown), Some("no_machine"));
    let here = ops
        .call(
            &agent(),
            ops::BOTS_PIN,
            &json!({"bot": "assistant", "node": "mac"}),
        )
        .expect_err("this mac");
    assert_eq!(reason(&here), Some("this_mac"));
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_PIN,
            &json!({"bot": "assistant", "node": "m1"}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    let before = ops
        .call(&agent(), ops::BOTS_MACHINE, &json!({"bot": "assistant"}))
        .expect("where");
    assert_eq!(before["place"]["pinned"], Value::Null);
    allow(&ops, &cards.consent, &opened["card"]).expect("applied");
    let after = ops
        .call(&agent(), ops::BOTS_MACHINE, &json!({"bot": "assistant"}))
        .expect("where");
    assert_eq!(after["place"]["node"], "m1");
    let unpinned = ops
        .call(
            &agent(),
            ops::BOTS_PIN,
            &json!({"bot": "assistant", "node": null}),
        )
        .expect("unpin is narrower");
    assert_eq!(unpinned["pinned"], Value::Null);
}

#[test]
fn a_pinned_bot_runs_on_its_member_and_its_outputs_come_home() {
    let (d, ops, fleet, _cards) = pinned_rig("machine-run");
    ops.call(
        &app(),
        ops::BOTS_PIN,
        &json!({"bot": "assistant", "node": "m1"}),
    )
    .expect("pin");
    let said = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "hello", "wait": true}),
        )
        .expect("say");
    assert_eq!(said["turn"]["reply"], "ran: hello", "{said}");
    let media = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("media");
    assert_eq!(media["items"].as_array().map(Vec::len), Some(1), "{media}");
    let left = fleet
        .member
        .call(
            crate::bots_reach::NODE_BOT_OUTBOX,
            &json!({"run": "personal.assistant"}),
        )
        .expect("outbox");
    assert_eq!(left["files"], json!([]));
    assert!(d
        .0
        .join("member")
        .join("homes")
        .read_dir()
        .map(|mut r| r.next().is_none())
        .unwrap_or(true));
}

#[test]
fn an_offline_member_falls_back_to_this_mac_and_the_row_says_so() {
    let (_d, ops, fleet, _cards) = pinned_rig("machine-off");
    ops.call(
        &app(),
        ops::BOTS_PIN,
        &json!({"bot": "assistant", "node": "m1"}),
    )
    .expect("pin");
    fleet.down.store(true, AtomicOrdering::SeqCst);
    let listed = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    let place = &listed["bots"][0]["place"];
    assert_eq!(place["pinned"], "m1");
    assert_eq!(place["node"], Value::Null);
    assert_eq!(place["fallback"], "offline");
    let calls = fleet.calls.load(AtomicOrdering::SeqCst);
    let said = ops
        .call(
            &app(),
            ops::BOTS_SAY,
            &json!({"bot": "assistant", "text": "hi", "wait": true}),
        )
        .expect("say here");
    assert!(said["turn"].is_object());
    assert_eq!(
        fleet.calls.load(AtomicOrdering::SeqCst),
        calls,
        "no call goes to the member"
    );
}
