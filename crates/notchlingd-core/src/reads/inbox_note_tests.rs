use super::tests::{read, rig, who};
use super::*;
use crate::inbox_ops_tests::item;
use notchling_local_api::bind_identity;

#[cfg(unix)]
#[test]
fn a_refused_press_is_read_with_its_card_also_when_no_session_raised_it() {
    let rig = rig("inbox-note");
    for (id, folder, title, note) in [
        (
            "near",
            format!("{}/x", rig.work_dir),
            "NEAR-TITLE",
            "NEAR-WHY",
        ),
        (
            "away",
            format!("{}/y", rig.other_dir),
            "AWAY-TITLE",
            "AWAY-WHY",
        ),
    ] {
        let mut card = item(id);
        card.title = title.into();
        card.open = Some(json!({"folder": folder}));
        rig.ops.inbox.raise(card, None);
        rig.ops.inbox.note_item(id, note);
    }
    rig.ops.inbox.note_item("own", "OWN-WHY");
    rig.ops.inbox.note_item("mate", "MATE-WHY-SECRET");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::INBOX_MINE, json!({}));
    assert_eq!(reply["own"][0]["note"], json!("OWN-WHY"));
    let near = reply["organization"]
        .as_array()
        .unwrap()
        .iter()
        .find(|shown| shown["title"] == json!("NEAR-TITLE"))
        .unwrap();
    assert_eq!(near["note"], json!("NEAR-WHY"));
    let text = reply.to_string();
    assert!(!text.contains("MATE-WHY"));
    assert!(!text.contains("AWAY-"));
    assert_eq!(reply["otherOrganizations"], json!(2));
}
