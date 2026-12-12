use super::{remote_record, tag_machine};
use std::path::Path;

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_remote_run_is_recorded_with_its_machine_and_a_followup_is_not() {
    let args = strings(&["agy", "--folder", "/srv/w", "--", "Look at it"]);
    let record = remote_record(
        "m1",
        &args,
        ("parent", "/here"),
        (Path::new("/here"), None),
        (10.0, 7),
    )
    .expect("record");
    assert_eq!(record.machine.as_deref(), Some("m1"));
    assert_eq!(record.parent_session, "parent");
    assert_eq!(record.tool, "agy");
    assert_eq!(record.pid, 7);
    let followup = strings(&["followup", "job-1", "--", "more"]);
    assert!(remote_record(
        "m1",
        &followup,
        ("parent", "/here"),
        (Path::new("/here"), None),
        (10.0, 7),
    )
    .is_none());
}

#[test]
fn json_output_of_a_remote_run_carries_the_machine() {
    let tagged = tag_machine("{\"reply\":\"ok\"}\n", "m1", true);
    let value: serde_json::Value = serde_json::from_str(&tagged).unwrap();
    assert_eq!(value["machine"], "m1");
    assert_eq!(value["reply"], "ok");
    assert_eq!(tag_machine("plain", "m1", true), "plain");
    assert_eq!(tag_machine("{\"a\":1}", "m1", false), "{\"a\":1}");
}
