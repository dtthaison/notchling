use crate::cluster_inbox_testkit::{cluster, node, Fabric, Spec};
use crate::inbox_mirrors::{localize, Mirrors};
use crate::inbox_ops_tests::{app, caller, item};
use crate::op_group::OpGroup;
use notchling_engine::cluster::wire::{Origin, OriginTier};
use notchling_engine::inbox::{ActionId, Change, Item, Kind, State};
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
    worker.outbox.push(vec![
        Change::Raised(card("ask:8")),
        Change::Updated(card("ask:8")),
        Change::Removed("ask:8".to_string()),
    ]);
    worker.outbox.flush();
    assert!(fabric
        .sent_to(&node(5))
        .iter()
        .all(|(_, _, args)| !args.to_string().contains("ask:8")));
}
