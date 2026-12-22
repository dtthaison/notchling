use super::super::fixtures_data::sessions;
use super::{Phone, Run};
use serde_json::json;

pub(super) fn sessions_list(run: &mut Run, phone: &Phone) {
    let reply = "use SQLite".to_string();
    phone.rig.backend.with(|s| {
        let asking = &mut s.sessions[2];
        asking.pending = None;
        asking.suggested_reply = Some(reply);
    });
    let at = Some("SessionsListResponse.suggested-reply");
    run.round_trip(phone, "SessionsListRequest", json!({}), at);
    let fresh = sessions();
    phone.rig.backend.with(|s| s.sessions[2] = fresh[2].clone());
}
