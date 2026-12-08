use serde_json::json;

use super::model::{Change, DeliveryModel, Preview};
use super::tiering::{parse, Tiering};
use super::wire;
use notchling_local_api::ops;
use notchling_locale as t;

fn reply() -> serde_json::Value {
    json!({
        "count": 3,
        "complete": false,
        "before": {"T0": 1, "T1": 1, "T2": 1},
        "after": {"T0": 0, "T1": 2, "T2": 1},
        "moved": [
            {"number": 7, "title": "Docs fix", "from": "T0", "to": "T1", "lines": 5, "files": 1},
            {"title": "no number"}
        ],
    })
}

fn edited() -> DeliveryModel {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    m.finish(
        m.load_id(),
        Ok(json!({"state": "valid", "config": {
            "tiers": {"t2": ["**"], "t0": [], "t0NewOnly": []},
            "approvers": ["a"],
        }})),
    );
    assert!(m.add_path("tiers.t0", "docs/**"));
    m
}

#[test]
fn the_reply_is_read_into_counts_and_moved_pull_requests() {
    let found = parse(&reply());
    assert_eq!(found.count, 3);
    assert_eq!(found.before, [1, 1, 1]);
    assert_eq!(found.after, [0, 2, 1]);
    assert!(!found.complete);
    assert_eq!(found.moved.len(), 1);
    assert_eq!(found.moved[0].number, 7);
    assert_eq!(found.moved[0].to, "T1");
}

#[test]
fn a_reply_without_the_fields_is_zero_and_complete() {
    let found = parse(&json!({}));
    assert_eq!(
        (found.count, found.before, found.after),
        (0, [0; 3], [0; 3])
    );
    assert!(found.complete);
}

#[test]
fn tiering_is_asked_only_while_the_preview_is_being_checked() {
    let mut m = edited();
    assert!(m.begin_tiering().is_none());
    let job = m.begin_preview().expect("preview job");
    let tier_job = m.begin_tiering().expect("tiering job");
    assert_eq!(tier_job.id, job.id);
    assert_eq!(tier_job.project, "octo/hello");
    assert!(!tier_job.changes.is_empty());
    assert!(m.tiering().is_none());
}

#[test]
fn tiering_shows_once_the_preview_is_ready_and_never_for_an_older_change() {
    let mut m = edited();
    let job = m.begin_preview().expect("job");
    let tier_job = m.begin_tiering().expect("tier job");
    m.finish_preview(job.id, Ok(json!({"changes": []})));
    assert_eq!(m.tiering(), Some(&Tiering::Checking));
    m.finish_tiering(tier_job.id, Ok(reply()));
    assert!(matches!(m.tiering(), Some(Tiering::Ready(_))));
    let newer = m.begin_preview().expect("newer");
    assert!(matches!(m.preview, Preview::Checking));
    assert!(m.tiering().is_none());
    m.finish_tiering(tier_job.id, Err("late".into()));
    assert!(m.tiering().is_none());
    m.finish_preview(newer.id, Ok(json!({"changes": []})));
    assert!(m.tiering().is_none());
}

#[test]
fn a_failed_tiering_keeps_the_reason() {
    let mut m = edited();
    let job = m.begin_preview().expect("job");
    let tier_job = m.begin_tiering().expect("tier job");
    m.finish_preview(job.id, Ok(json!({"changes": []})));
    m.finish_tiering(tier_job.id, Err("GitHub refused".into()));
    assert_eq!(m.tiering(), Some(&Tiering::Failed("GitHub refused".into())));
}

#[test]
fn the_tiering_request_goes_to_the_preview_op_with_the_same_changes() {
    let changes = vec![Change {
        key: "tiers.t0".into(),
        value: json!(["docs/**"]),
    }];
    let request = wire::tiering("octo/hello", &changes);
    assert_eq!(request.op, ops::DELIVERY_CONFIG_PREVIEW);
    assert_eq!(request.args, wire::propose("octo/hello", &changes).args);
}

#[test]
fn the_tier_words_read_plainly() {
    assert_eq!(
        t::settings::delivery_tiering_heading(1),
        "The last merged pull request, tiered"
    );
    assert_eq!(
        t::settings::delivery_tiering_heading(20),
        "The last 20 merged pull requests, tiered"
    );
    assert_eq!(
        t::settings::delivery_tiering_counts("Now", 1, 2, 3),
        "Now: T0 1, T1 2, T2 3"
    );
    assert_eq!(
        t::settings::delivery_tiering_moved("7", "T0", "T1", "Docs fix"),
        "#7 T0 → T1  Docs fix"
    );
}
