use crate::acting_ops_tests::FakeRoom;
use crate::cluster_inbox::Outbox;
use crate::cluster_inbox_testkit::{cluster, node, Fabric, Spec, Wire};
use crate::inbox_mirrors::{localize, Mirrors};
use crate::inbox_ops::{InboxOps, NO_SUCH_ITEM};
use crate::inbox_ops_tests::{app, caller, item, rig, NOW};
use crate::op_group::OpGroup;
use notchling_engine::cluster::wire::{Origin, OriginTier};
use notchling_engine::inbox::{self, ActionId, Change, Item, Kind, State};
use notchling_local_api::{ops, ClientKind, Tier};
use serde_json::json;
use std::sync::Arc;

fn pair() -> Arc<Fabric> {
    cluster(
        &[
            Spec {
                n: 5,
                client: true,
                keeps: true,
            },
            Spec {
                n: 9,
                client: false,
                keeps: false,
            },
        ],
        5,
    )
}

fn card(id: &str) -> Item {
    let mut made = item(id);
    made.kind = Kind::Question;
    made.source.session = Some("notchling:s1".to_string());
    made
}

fn state_of(fabric: &Fabric, id: &str) -> State {
    fabric
        .machine(&node(9))
        .rig
        .ops
        .items()
        .into_iter()
        .find(|i| i.id == id)
        .map(|i| i.state)
        .expect("the card")
}

#[test]
fn a_phone_cannot_answer_a_card_by_its_qualified_id() {
    let fabric = pair();
    let worker = fabric.machine(&node(9));
    worker.rig.ops.raise(card("ask:1"), None);
    let qualified = format!("{}/ask:1", node(9));
    let err = worker
        .rig
        .ops
        .decide_for_phone(&qualified, ActionId::Allow, "phone")
        .unwrap_err();
    assert_eq!(err.message, crate::inbox_ops::NO_SUCH_ITEM);
    assert_eq!(state_of(&fabric, "ask:1"), State::Open);
}

#[test]
fn a_node_cannot_answer_a_card_that_stays_on_this_mac() {
    let fabric = pair();
    let worker = fabric.machine(&node(9));
    worker.rig.ops.raise(card("ask:2"), None);
    let as_node = caller(Tier::App, ClientKind::Node);
    for id in ["ask:2".to_string(), format!("{}/ask:2", node(9))] {
        let err = worker
            .rig
            .ops
            .call(
                &as_node,
                ops::INBOX_ANSWER,
                &json!({"id": id, "action": "allow"}),
            )
            .unwrap_err();
        assert_eq!(err.message, crate::inbox_ops::NO_SUCH_ITEM);
    }
    assert_eq!(state_of(&fabric, "ask:2"), State::Open);
    let by_hand = worker
        .rig
        .ops
        .call(
            &app(),
            ops::INBOX_ANSWER,
            &json!({"id": "ask:2", "action": "allow"}),
        )
        .unwrap();
    assert_eq!(by_hand["answered"], json!(true));
}

#[test]
fn a_mirror_drops_a_card_that_stays_on_its_node() {
    let owner = node(9);
    let mut mirrors = Mirrors::default();
    let changes = mirrors.changed(&owner, card("ask:3")).unwrap();
    assert!(changes.is_empty());
    let changes = mirrors
        .sync(&owner, vec![card("ask:4"), item("plain")])
        .unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(mirrors.items().len(), 1);
    assert!(mirrors.items().iter().all(|i| !i.stays_on_node()));
}

#[test]
fn localize_drops_a_card_that_stays_on_its_node() {
    let (me, home) = (node(5), node(9));
    let kept = localize(&me, &home, vec![card("ask:5"), item("plain")]);
    assert_eq!(kept.len(), 1);
    assert!(kept.iter().all(|i| !i.stays_on_node()));
}

#[test]
fn a_node_event_with_a_card_leaves_the_home_inbox_empty() {
    let fabric = pair();
    let home = fabric.machine(&node(5));
    let origin = Origin {
        node: node(9),
        tier: OriginTier::Node,
    };
    let calls = &home.calls;
    use crate::cluster_node::LocalCalls;
    calls
        .call(
            "node.inbox",
            &json!({"event": "changed", "item": card("ask:6")}),
            &origin,
        )
        .unwrap();
    calls
        .call(
            "node.inbox",
            &json!({"event": "sync", "items": [card("ask:7")]}),
            &origin,
        )
        .unwrap();
    assert!(home.ids().is_empty());
}

#[test]
fn the_removal_of_a_card_that_stays_on_this_mac_keeps_off_the_wire() {
    let fabric = pair();
    let worker = fabric.machine(&node(9));
    worker.outbox.flush();
    worker.rig.ops.raise(card("ask:8"), None);
    worker.rig.ops.remove("ask:8");
    worker.outbox.flush();
    assert!(no_word_of(&fabric, "ask:8"));
}

fn no_word_of(fabric: &Fabric, id: &str) -> bool {
    fabric
        .sent_to(&node(5))
        .iter()
        .all(|(_, _, args)| !args.to_string().contains(id))
}

fn three() -> Arc<Fabric> {
    let spec = |n, client, keeps| Spec { n, client, keeps };
    cluster(
        &[
            spec(5, true, true),
            spec(2, true, false),
            spec(9, false, false),
        ],
        5,
    )
}

#[test]
fn a_phone_sends_no_answer_for_a_card_on_another_mac() {
    let fabric = pair();
    let (home, worker) = (fabric.machine(&node(5)), fabric.machine(&node(9)));
    worker.rig.ops.raise(card("ask:12"), None);
    worker.outbox.flush();
    let qualified = format!("{}/ask:12", node(9));
    let err = home
        .rig
        .ops
        .decide_for_phone(&qualified, ActionId::Allow, "phone")
        .unwrap_err();
    assert_eq!(err.message, NO_SUCH_ITEM);
    assert!(fabric
        .sent_to(&node(9))
        .iter()
        .all(|(_, op, _)| op != ops::INBOX_ANSWER));
    assert_eq!(state_of(&fabric, "ask:12"), State::Open);
}

#[test]
fn a_node_sends_no_answer_for_a_card_on_a_third_mac() {
    let fabric = three();
    let (home, worker) = (fabric.machine(&node(5)), fabric.machine(&node(9)));
    worker.rig.ops.raise(card("ask:14"), None);
    worker.outbox.flush();
    let err = home
        .rig
        .ops
        .call(
            &caller(Tier::App, ClientKind::Node),
            ops::INBOX_ANSWER,
            &json!({"id": format!("{}/ask:14", node(9)), "action": "allow"}),
        )
        .unwrap_err();
    assert_eq!(err.message, NO_SUCH_ITEM);
    assert!(fabric
        .sent_to(&node(9))
        .iter()
        .all(|(_, op, _)| op != ops::INBOX_ANSWER));
}

#[test]
fn a_phone_still_answers_items_mirrored_or_listed_from_other_macs() {
    let fabric = three();
    let (home, client, worker) = (
        fabric.machine(&node(5)),
        fabric.machine(&node(2)),
        fabric.machine(&node(9)),
    );
    worker.raise("w1");
    worker.raise("w2");
    worker.outbox.flush();
    home.raise("h1");
    let mirrored = home
        .rig
        .ops
        .decide_for_phone(&format!("{}/w1", node(9)), ActionId::Allow, "phone")
        .unwrap();
    assert!(mirrored.answered);
    let listed: Vec<String> = client
        .rig
        .ops
        .phone_items()
        .into_iter()
        .map(|i| i.id)
        .collect();
    assert!(listed.contains(&format!("{}/h1", node(5))));
    for id in [format!("{}/h1", node(5)), format!("{}/w2", node(9))] {
        let out = client
            .rig
            .ops
            .decide_for_phone(&id, ActionId::Allow, "phone")
            .unwrap();
        assert!(out.answered, "{id}");
    }
}

fn open_question(id: &str) -> Item {
    let mut made = item(id);
    made.kind = Kind::Question;
    made
}

#[test]
fn a_mirror_drops_an_item_that_becomes_a_card_that_stays_on_its_node() {
    let owner = node(9);
    let mut mirrors = Mirrors::default();
    mirrors.changed(&owner, open_question("ask:13")).unwrap();
    assert_eq!(mirrors.items().len(), 1);
    let changes = mirrors.changed(&owner, card("ask:13")).unwrap();
    let gone = format!("{owner}/ask:13");
    assert!(matches!(changes.as_slice(), [Change::Removed(id)] if *id == gone));
    assert!(mirrors.items().is_empty());
}

#[test]
fn a_sync_drops_a_closed_mirror_of_a_card_that_stays_on_its_node() {
    let owner = node(9);
    let mut mirrors = Mirrors::default();
    let mut closed = open_question("ask:15");
    closed.state = State::Answered;
    closed.closed_ms = Some(NOW);
    mirrors.changed(&owner, closed).unwrap();
    assert_eq!(mirrors.items().len(), 1);
    let changes = mirrors.sync(&owner, vec![card("ask:15")]).unwrap();
    let gone = format!("{owner}/ask:15");
    assert!(matches!(changes.as_slice(), [Change::Removed(id)] if *id == gone));
    assert!(mirrors.items().is_empty());
}

#[test]
fn a_card_loaded_after_a_restart_keeps_its_removal_off_the_wire() {
    let fabric = pair();
    let worker = fabric.machine(&node(9));
    worker.rig.ops.raise(card("ask:11"), None);
    worker.rig.ops.flush();
    let later = NOW + 5_000;
    let reopened = InboxOps::with_clock(
        worker.rig.dir.clone(),
        Arc::new(FakeRoom::default()),
        Arc::new(move || later),
    );
    reopened.load();
    let wire = Arc::new(Wire {
        me: node(9),
        fabric: Arc::downgrade(&fabric),
    });
    let outbox = Outbox::new(wire, reopened.clone(), Arc::new(move || later));
    reopened.set_tap(outbox.tap());
    outbox.flush();
    reopened.tick(later + inbox::DONE_KEEP_MS + 1);
    assert!(reopened.items().is_empty());
    outbox.flush();
    assert!(no_word_of(&fabric, "ask:11"));
    reopened.close();
}

#[test]
fn the_inbox_tracks_only_the_cards_its_book_still_holds() {
    let r = rig();
    for n in 0..3 {
        r.ops.raise(card(&format!("ask:b{n}")), None);
    }
    r.ops.raise(item("plain"), None);
    assert_eq!(r.ops.kept_home(), 3);
    r.ops.remove("ask:b0");
    assert_eq!(r.ops.kept_home(), 2);
    r.ops.flush();
    let later = NOW + 5_000;
    let reopened = InboxOps::with_clock(
        r.dir.clone(),
        Arc::new(FakeRoom::default()),
        Arc::new(move || later),
    );
    reopened.load();
    assert_eq!(reopened.kept_home(), 2);
    reopened.tick(later + inbox::DONE_KEEP_MS + 1);
    assert_eq!(reopened.kept_home(), 0);
    reopened.close();
}
