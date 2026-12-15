use super::super::fixtures_data::sessions;
use super::super::model::SessionState;
use super::{Phone, Run};
use serde_json::json;

pub(super) fn sessions_list(run: &mut Run, phone: &Phone) {
    let reply = "send me the steps to create the app".to_string();
    phone.rig.backend.with(|s| {
        let idle = &mut s.sessions[2];
        idle.state = SessionState::Done;
        idle.pending = None;
        idle.suggested_reply = Some(reply);
    });
    let at = Some("SessionsListResponse.suggested-reply");
    run.round_trip(phone, "SessionsListRequest", json!({}), at);
    let fresh = sessions();
    phone.rig.backend.with(|s| s.sessions[2] = fresh[2].clone());
}
