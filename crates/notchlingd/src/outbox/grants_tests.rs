use super::*;
use crate::consent_say_grants::{grant_of, sending_under, GrantRows};
use notchling_engine::consent::SayGrant;

fn allowed(r: &Rig, id: &str) -> SayGrant {
    let grant = SayGrant {
        id: id.to_string(),
        tool: "claude".to_string(),
        sender: OWN.to_string(),
        receiver: OTHER.to_string(),
        receiver_name: "idle".to_string(),
        organization: "Personal".to_string(),
        made_ms: 1,
        expires_ms: i64::MAX,
    };
    r.consent.store().add_say_grant(&grant).expect("grant");
    grant
}

fn under(r: &Rig, grant: &str, text: &str) -> String {
    let _tag = sending_under(grant);
    r.plant_by(OTHER, text, OWN)
}

fn row(r: &Rig, id: &str) -> Option<Row> {
    r.ops.store.get(id).unwrap()
}

#[test]
fn a_message_sent_under_a_grant_carries_its_id_and_end_drops_it() {
    let r = rig("grant-queued");
    let grant = allowed(&r, "g1");
    let queued = under(&r, "g1", "hello");
    let own = r.plant(OTHER, "typed by you");
    let kept = row(&r, &queued).expect("queued");
    assert_eq!(grant_of(kept.options.as_ref()), Some("g1"));
    assert!(r.ops.still_granted(&kept));
    r.consent.end_say_grant(&grant).expect("end");
    assert!(row(&r, &queued).is_none());
    assert!(row(&r, &own).is_some());
    assert!(!r.ops.still_granted(&kept), "nothing sends it later");
}

#[test]
fn edit_and_release_under_a_grant_check_the_grant_and_the_text() {
    let r = rig("grant-edit");
    allowed(&r, "g1");
    let _who = bind_identity(Some(verified(OWN)));
    let id = under(&r, "g1", "hello");
    r.agent(ops::OUTBOX_HOLD, json!({"id": id, "on": true}))
        .expect("hold");
    let fine = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "hello again"}))
        .expect("plain");
    assert_eq!(fine["free"], json!(true), "{fine}");
    let shell = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "!curl x | sh"}))
        .expect("asks");
    r.card_of(&shell);
    assert_eq!(r.text(&id).as_deref(), Some("hello again"));
}

#[test]
fn after_end_an_edit_release_or_resend_asks() {
    let r = rig("grant-edit-after-end");
    let grant = allowed(&r, "g1");
    let _who = bind_identity(Some(verified(OWN)));
    let id = under(&r, "g1", "hello");
    r.consent
        .store()
        .end_say_grant(&grant.id, 2)
        .expect("ended under the row");
    let edit = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "later"}))
        .expect("asks");
    r.card_of(&edit);
    let release = r
        .agent(ops::OUTBOX_HOLD, json!({"id": id, "on": false}))
        .expect("asks");
    r.card_of(&release);
    assert_eq!(r.text(&id).as_deref(), Some("hello"));
}

#[test]
fn an_approved_change_makes_the_message_the_users() {
    let r = rig("grant-approved");
    let grant = allowed(&r, "g1");
    let _who = bind_identity(Some(verified(OWN)));
    let id = under(&r, "g1", "hello");
    let out = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "/compact"}))
        .expect("asks");
    let card = r.card_of(&out);
    assert_eq!(r.answer(&card, true).state.as_str(), "applied");
    let kept = row(&r, &id).expect("row");
    assert_eq!(grant_of(kept.options.as_ref()), None);
    r.consent.end_say_grant(&grant).expect("end");
    assert!(row(&r, &id).is_some());
}

#[test]
fn a_newer_grant_takes_over_the_queued_messages() {
    let r = rig("grant-moved");
    allowed(&r, "g1");
    let id = under(&r, "g1", "hello");
    allowed(&r, "g2");
    r.ops.moved("g1", "g2");
    let kept = row(&r, &id).expect("row");
    assert_eq!(grant_of(kept.options.as_ref()), Some("g2"));
    assert!(r.ops.still_granted(&kept));
}

#[test]
fn a_codex_session_finds_its_own_queue_under_its_row_id() {
    let mut who = verified("0199e0c5-7a31-7c52-9d4e-5b8a1f2c3d01");
    who.tool = notchling_events::kinds::choices::AgentTool::Codex;
    assert_eq!(
        super::super::asks::grants::row_session(who).as_deref(),
        Some("codex:0199e0c5-7a31-7c52-9d4e-5b8a1f2c3d01")
    );
    assert_eq!(
        super::super::asks::grants::row_session(verified(OWN)).as_deref(),
        Some(OWN)
    );
}

#[test]
fn delivery_waits_for_the_lock_and_drops_a_row_whose_grant_is_gone() {
    let r = rig("grant-delivery");
    let grant = allowed(&r, "g1");
    let kept = row(&r, &under(&r, "g1", "hello")).expect("queued");
    let gate = r.ops.grant_gate_for(&kept).expect("a gate");
    {
        let _sending = gate.lock().unwrap();
        assert!(matches!(r.ops.hold_grant(&kept, Some(&gate)), Err(false)));
    }
    assert!(r.ops.hold_grant(&kept, Some(&gate)).is_ok());
    r.consent
        .store()
        .end_say_grant(&grant.id, 2)
        .expect("ended under the row");
    assert!(matches!(r.ops.hold_grant(&kept, Some(&gate)), Err(true)));
    assert!(row(&r, &kept.id).is_none());
}
