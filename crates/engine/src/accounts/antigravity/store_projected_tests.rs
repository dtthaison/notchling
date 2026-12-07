use super::login::fake_login;
use super::store_tests::Rig;
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::delegate::options::Tool;
use crate::delegate::quota;
use crate::providers::AccountProvider;

const LISTEN: &str = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nagy 777 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:55483 (LISTEN)\n";

const RESETS_AT_200: &str = r#"{"response":{"groups":[{"displayName":"G","buckets":[
    {"window":"5h","remainingFraction":0.09,"resetTime":"1970-01-01T00:03:20Z"},
    {"window":"weekly","remainingFraction":0.5,"resetTime":"2099-01-01T00:00:00Z"}]}]}}"#;

const HALF: &str = r#"{"response":{"groups":[{"displayName":"G","buckets":[{"window":"weekly","remainingFraction":0.5,"resetTime":"2099-01-01T00:00:00Z"}]}]}}"#;

const LOW: &str = r#"{"response":{"groups":[{"displayName":"G","buckets":[{"window":"weekly","remainingFraction":0.2,"resetTime":"2099-01-01T00:00:00Z"}]}]}}"#;

fn status(email: &str) -> String {
    format!(r#"{{"userStatus":{{"email":"{email}"}}}}"#)
}

fn serving(tag: &str) -> Rig {
    Rig::with_procs(
        tag,
        FakeProcs::new()
            .answer("/usr/bin/pgrep -x agy", "777\n")
            .answer("/usr/sbin/lsof -nP -a -p 777 -iTCP -sTCP:LISTEN", LISTEN),
        FakeApps::new(),
    )
}

fn answer(rig: &Rig, email: &str, body: &str) {
    rig.http.ok(200, &status(email));
    rig.http.ok(200, body);
}

fn saved_quota(rig: &Rig) -> Option<quota::Quota> {
    quota::load(&rig.root.join("state"), Tool::Agy)
}

fn two_accounts(tag: &str) -> Rig {
    let rig = serving(tag);
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.save("2", &fake_login("2", "b@example.com", "tb"));
    answer(&rig, "a@example.com", HALF);
    rig.store.sync(false);
    rig
}

#[test]
fn a_window_before_its_reset_stays_as_measured() {
    let rig = serving("proj-before");
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    answer(&rig, "a@example.com", RESETS_AT_200);
    rig.store.sync(false);
    let report = rig.store.usage_report("1").unwrap();
    let bars = report.bars();
    assert_eq!(bars.len(), 2);
    assert!(bars.iter().all(|b| !b.projected));
    assert_eq!(bars[0].percent.round(), 91.0);
    assert_eq!(bars[0].resets_at, Some(200.0));
    assert!(!report.to_json().to_string().contains("projected"));
}

#[test]
fn a_window_whose_reset_has_passed_counts_as_unused_and_is_marked_projected() {
    let rig = serving("proj-after");
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    answer(&rig, "a@example.com", RESETS_AT_200);
    rig.store.sync(false);
    rig.at(300.0);
    let report = rig.store.usage_report("1").unwrap();
    let bars = report.bars();
    assert_eq!(bars[0].label, "5h");
    assert_eq!(bars[0].percent, 0.0);
    assert!(bars[0].projected);
    assert_eq!(bars[0].resets_at, None);
    assert_eq!(bars[1].label, "Week");
    assert!(!bars[1].projected);
    assert_eq!(bars[1].percent, 50.0);
    assert_eq!(report.fetched, 100.0);
    let json = report.to_json();
    assert_eq!(json["groups"][0]["bars"][0]["projected"], true);
    assert!(json["groups"][0]["bars"][1].get("projected").is_none());
}

#[test]
fn the_quota_file_carries_the_projected_window() {
    let rig = serving("proj-quota");
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    answer(&rig, "a@example.com", RESETS_AT_200);
    rig.store.sync(false);
    rig.at(300.0);
    rig.store.sync(false);
    let q = saved_quota(&rig).unwrap();
    let windows = &q.pools[0].windows;
    assert_eq!(windows.len(), 2);
    assert!(windows[0].projected);
    assert_eq!(windows[0].percent, 0.0);
    assert!(!windows[1].projected);
    assert_eq!(q.fetched, 100.0);
}

#[test]
fn the_cache_on_disk_keeps_the_measured_numbers_not_the_projection() {
    let rig = serving("proj-disk");
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    answer(&rig, "a@example.com", RESETS_AT_200);
    rig.store.sync(false);
    rig.at(300.0);
    rig.store.sync(false);
    let kept = crate::store::doc(&rig.root, super::store::USAGE_DOC)
        .unwrap()
        .unwrap();
    assert!(kept.contains("200"));
    assert!(!kept.contains("projected"));
}

#[test]
fn the_account_is_read_once_more_before_a_switch_leaves_it() {
    let rig = two_accounts("proj-leave");
    assert_eq!(rig.store.usage_report("1").unwrap().fetched, 100.0);
    rig.at(500.0);
    answer(&rig, "a@example.com", LOW);
    rig.store.switch_to("2").unwrap();
    let report = rig.store.usage_report("1").unwrap();
    assert_eq!(report.fetched, 500.0);
    assert_eq!(report.bars()[0].percent.round(), 80.0);
    assert_eq!(rig.store.state().active_id.as_deref(), Some("2"));
}

#[test]
fn an_automatic_switch_reads_the_leaving_account_too() {
    let rig = two_accounts("proj-leave-auto");
    rig.at(500.0);
    answer(&rig, "a@example.com", LOW);
    rig.store.switch_in_background("2").unwrap();
    assert_eq!(rig.store.usage_report("1").unwrap().fetched, 500.0);
    assert_eq!(rig.store.state().active_id.as_deref(), Some("2"));
}

#[test]
fn a_failed_read_before_leaving_does_not_block_the_switch() {
    let rig = two_accounts("proj-leave-fail");
    rig.at(500.0);
    rig.store.switch_to("2").unwrap();
    assert_eq!(rig.store.state().active_id.as_deref(), Some("2"));
    assert_eq!(rig.store.usage_report("1").unwrap().fetched, 100.0);
}

#[test]
fn an_answer_from_another_account_before_leaving_keeps_the_cache() {
    let rig = two_accounts("proj-leave-foreign");
    rig.at(500.0);
    answer(&rig, "someone@example.com", LOW);
    rig.store.switch_to("2").unwrap();
    assert_eq!(rig.store.state().active_id.as_deref(), Some("2"));
    let report = rig.store.usage_report("1").unwrap();
    assert_eq!(report.fetched, 100.0);
    assert_eq!(report.bars()[0].percent, 50.0);
}
