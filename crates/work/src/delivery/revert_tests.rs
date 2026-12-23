use super::revert::{arm, armed, ready, Revert};
use super::shadow::DAY;
use super::train::history::{Event, Kind};
use notchling_engine::sessions::testutil::TempDir;

const NOW: u64 = 10_000_000;

fn job(sha: &str, base: &str, prs: &[u64], at: u64) -> Revert {
    let members: Vec<(u64, String)> = prs.iter().map(|n| (*n, format!("h{n}"))).collect();
    Revert::new("octo/hello", sha, base, &members, at)
}

fn landed(at: u64, sha: &str) -> Event {
    Event {
        at,
        project: "octo/hello".into(),
        kind: Kind::Landed,
        prs: vec![1],
        sha: Some(sha.into()),
        reason: None,
        waited: Vec::new(),
        lines: 0,
        unattended: true,
    }
}

#[test]
fn an_unreadable_revert_doc_is_refused_not_reset() {
    let dir = TempDir::new("revert-unreadable");
    notchling_engine::store::update_doc(dir.root(), super::revert::DOC, |_| {
        Ok(Some("not json".into()))
    })
    .unwrap();
    assert!(ready(dir.root(), "octo/hello").is_err());
    assert!(arm(dir.root(), job("abc", "base", &[1], NOW)).is_err());
    assert!(!armed(
        dir.root(),
        "octo/hello",
        &[landed(NOW - 10, "abc")],
        NOW
    ));
}

#[test]
fn a_revert_job_is_kept_ready_for_a_merge_once() {
    let dir = TempDir::new("revert-ready");
    arm(dir.root(), job("abc", "base", &[1, 2], NOW)).unwrap();
    arm(dir.root(), job("abc", "base", &[1, 2], NOW + 5)).unwrap();
    let kept = ready(dir.root(), "octo/hello").unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].sha, "abc");
    assert_eq!(kept[0].base, "base");
    assert_eq!(kept[0].prs, vec![1, 2]);
    assert!(ready(dir.root(), "octo/other").unwrap().is_empty());
}

#[test]
fn auto_revert_is_armed_while_every_recent_merge_has_its_revert_job() {
    let dir = TempDir::new("revert-armed");
    assert!(armed(dir.root(), "octo/hello", &[], NOW));
    let events = vec![landed(NOW - 10, "abc"), landed(NOW - 20, "def")];
    arm(dir.root(), job("abc", "b", &[1], NOW - 10)).unwrap();
    assert!(!armed(dir.root(), "octo/hello", &events, NOW));
    arm(dir.root(), job("def", "b", &[1], NOW - 20)).unwrap();
    assert!(armed(dir.root(), "octo/hello", &events, NOW));
}

#[test]
fn a_merge_older_than_a_week_without_a_job_does_not_disarm() {
    let dir = TempDir::new("revert-old");
    let events = vec![landed(NOW - 8 * DAY, "old")];
    assert!(armed(dir.root(), "octo/hello", &events, NOW));
}

#[test]
fn a_merge_a_person_approved_needs_no_revert_job() {
    let dir = TempDir::new("revert-person");
    let mut event = landed(NOW - 10, "abc");
    event.unattended = false;
    assert!(armed(dir.root(), "octo/hello", &[event], NOW));
}

#[test]
fn a_record_of_an_older_version_reads_and_names_no_member_to_act_on() {
    let dir = TempDir::new("revert-older");
    notchling_engine::store::update_doc(dir.root(), super::revert::DOC, |_| {
        Ok(Some(
            r#"{"version":1,"ready":[{"project":"octo/hello","sha":"abc","base":"b","prs":[1],"at":5}]}"#
                .into(),
        ))
    })
    .unwrap();
    let kept = ready(dir.root(), "octo/hello").unwrap();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].members().is_empty());
}

#[test]
fn a_change_to_a_landing_that_is_no_longer_kept_is_an_error() {
    let dir = TempDir::new("revert-change");
    arm(dir.root(), job("abc", "b", &[1], NOW)).unwrap();
    super::revert::change(dir.root(), "octo/hello", "abc", |r| r.work.dropped = true).unwrap();
    assert!(ready(dir.root(), "octo/hello").unwrap()[0].work.dropped);
    assert!(super::revert::change(dir.root(), "octo/hello", "gone", |_| {}).is_err());
}

#[test]
fn the_runner_needs_the_delivery_app_and_phase_3() {
    let mut config = super::config::Config::defaults();
    config.phase = 3;
    assert!(!super::revert::runs(&config));
    config.delivery_app_id = Some("12".into());
    config.delivery_app_key = Some("key".into());
    assert!(super::revert::runs(&config));
    config.phase = 2;
    assert!(!super::revert::runs(&config));
}
