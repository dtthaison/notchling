use super::*;
use crate::consent_say_grants::sending_under;
use notchling_engine::consent::SayGrant;
use std::time::Instant;

fn under(r: &Rig, text: &str) -> String {
    let _tag = sending_under("g1");
    r.plant(OTHER, text)
}

#[test]
fn end_drops_only_what_waits_under_the_grant_and_can_still_be_recalled() {
    let r = rig("grant-queued");
    let grant = SayGrant {
        id: "g1".to_string(),
        tool: "claude".to_string(),
        sender: OWN.to_string(),
        receiver: OTHER.to_string(),
        receiver_name: "idle".to_string(),
        organization: "Personal".to_string(),
        made_ms: 1,
        expires_ms: i64::MAX,
    };
    r.consent.store().add_say_grant(&grant).expect("grant");
    let typed = r.plant(OTHER, "typed by you");
    let in_tool = under(&r, "already in its own queue");
    let handed = under(&r, "tried once");
    let queued = under(&r, "hello");
    for (id, to) in [(&in_tool, State::InQueue), (&handed, State::Unsure)] {
        r.ops.store.take(id, now_ms()).unwrap().expect("taken");
        let from = [State::Sending];
        let moved = r.ops.store.set_state(id, &from, to, None, None, now_ms());
        assert!(moved.unwrap());
    }
    r.consent.end_say_grant(&grant).expect("end");
    let deadline = Instant::now() + Duration::from_secs(5);
    while r.text(&queued).is_some() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let left: Vec<String> = r.rows(OTHER).into_iter().map(|row| row.id).collect();
    assert_eq!(left, [typed, in_tool]);
}
