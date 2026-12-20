use super::disk_line;
use serde_json::json;

#[test]
fn a_clean_line_names_the_folder_its_size_and_why_it_can_go() {
    let merged = disk_line(
        "disk-clean-line",
        &json!({"size": "3.4", "folder": "/tmp/nl-target-delegate/a-1", "why": "merged", "branch": "agent/x"}),
    )
    .unwrap();
    assert!(merged.contains("3.4 GB"), "{merged}");
    assert!(merged.contains("/tmp/nl-target-delegate/a-1"), "{merged}");
    assert!(merged.contains("agent/x is merged"), "{merged}");
    let gone = disk_line(
        "disk-clean-line",
        &json!({"size": "0.5", "folder": "/tmp/t", "why": "gone"}),
    )
    .unwrap();
    assert!(gone.contains("its worktree is gone"), "{gone}");
}

#[test]
fn another_line_or_a_missing_value_shows_nothing() {
    assert!(disk_line("consent-outbox-hold", &json!({})).is_none());
    assert!(disk_line("disk-clean-line", &json!({"size": "1.0"})).is_none());
}
