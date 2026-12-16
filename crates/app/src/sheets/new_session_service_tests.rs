use super::new_session::{accounts, NewSession, Stage};
use crate::acting::ops;
use notchling_locale as t;
use serde_json::json;

fn sheet() -> NewSession {
    NewSession::new(
        accounts(&[], &[], &[]),
        vec!["/h/work/api".to_owned()],
        "/h",
    )
}

#[test]
fn a_lost_lane_service_offers_a_restart_and_asks_once_before_sending_it() {
    let mut sheet = sheet();
    assert!(sheet.start().is_some());
    sheet.service_lost("work".to_owned());
    assert!(sheet.restart_pending());
    assert_eq!(sheet.footer(), t::chat::lane_service_lost());
    assert!(sheet.restart_step().is_none());
    assert_eq!(sheet.footer(), t::chat::lane_service_restart_note());
    let request = sheet.restart_step().expect("the restart");
    assert_eq!(request.op, ops::LANES_RESTART_SERVICE);
    assert_eq!(request.args, json!({"name": "work"}));
    assert_eq!(sheet.stage, Stage::Restarting);
    assert!(!sheet.restart_pending());
    assert_eq!(sheet.footer(), t::chat::lane_service_restarting());
}

#[test]
fn a_finished_restart_starts_the_session_again_and_a_failed_one_says_why() {
    let mut sheet = sheet();
    sheet.service_lost("work".to_owned());
    sheet.restart_step();
    sheet.restart_step();
    let again = sheet.restarted(Ok(())).expect("a new start");
    assert_eq!(again.op, ops::SESSION_NEW);
    assert_eq!(sheet.stage, Stage::Starting);

    let mut failed = self::sheet();
    failed.service_lost("work".to_owned());
    failed.restart_step();
    failed.restart_step();
    assert!(failed.restarted(Err("No.".to_owned())).is_none());
    assert_eq!(failed.stage, Stage::Failed("No.".to_owned()));
}

#[test]
fn nothing_is_sent_when_no_restart_is_pending() {
    let mut sheet = sheet();
    assert!(!sheet.restart_pending());
    assert!(sheet.restart_step().is_none());
    assert_eq!(sheet.stage, Stage::Choosing);
}
