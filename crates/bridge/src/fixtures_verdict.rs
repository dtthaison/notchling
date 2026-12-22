use super::{inbox_item, Phone, Run};
use notchling_engine::inbox::{Action, ActionId, Kind};
use serde_json::json;

pub(super) fn inbox_list(run: &mut Run, phone: &Phone) {
    let mut card = inbox_item("verify-post:octo/hello#5:1793541465000", Kind::Consent);
    card.title = "Post the verdict on octo/hello #5?".into();
    card.detail = "Reproduced on `bbbbbbb` with `repro_issue_5`.\n\nMoves it to Todo".into();
    card.actions = vec![
        Action {
            id: ActionId::Send,
            label: "Send".into(),
            primary: true,
        },
        Action {
            id: ActionId::Discard,
            label: "Skip".into(),
            primary: false,
        },
    ];
    card.open = Some(json!({
        "url": "https://github.com/octo/hello/issues/5",
        "edit": {"op": "bots.verdict.edit", "repo": "octo/hello", "number": 5},
        "verdict": {
            "repo": "octo/hello",
            "number": 5,
            "url": "https://github.com/octo/hello/issues/5",
            "outcome": "reproduced",
            "trust": "collaborator",
            "confidence": "high",
            "comment": "Reproduced on `bbbbbbb` with `repro_issue_5`.",
            "slot": "repro_issue_5",
            "status": "Todo",
            "label": "notchling:queued",
            "closes": false,
            "editable": true,
        },
    }));
    phone.rig.backend.with(|s| s.inbox = vec![card]);
    run.round_trip(
        phone,
        "InboxListRequest",
        json!({}),
        Some("InboxListResponse.verdict"),
    );
}
