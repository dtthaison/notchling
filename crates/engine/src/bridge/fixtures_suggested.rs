use super::{Phone, Run};
use serde_json::json;

pub(super) fn sessions_list(run: &mut Run, phone: &Phone) {
    let reply = "send me the steps to create the app".to_string();
    phone
        .rig
        .backend
        .with(|s| s.sessions[1].suggested_reply = Some(reply));
    let at = Some("SessionsListResponse.suggested-reply");
    run.round_trip(phone, "SessionsListRequest", json!({}), at);
    phone
        .rig
        .backend
        .with(|s| s.sessions[1].suggested_reply = None);
}
