use super::settings::{change, Field, Unit};
use super::settings_disk::rows;
use super::settings_pages::about;
use serde_json::json;

#[test]
fn the_disk_rows_step_in_gigabytes_from_the_defaults() {
    let shown = rows(&|_| None);
    let keys: Vec<&str> = shown.iter().map(|r| r.key).collect();
    assert_eq!(
        keys,
        ["diskMinFreeForWriteGb", "diskWarnFreeGb", "diskPauseFreeGb"]
    );
    let titles: Vec<&str> = shown.iter().map(|r| r.title).collect();
    assert_eq!(
        titles,
        [
            "Free Space for Editing Jobs",
            "Warn When Free Space Is Under",
            "Pause Jobs When Free Space Is Under"
        ]
    );
    assert_eq!(
        shown[0].field,
        Field::Stepper {
            value: 40,
            min: 1,
            max: 1000,
            step: 5,
            unit: Unit::Gigabytes
        }
    );
    assert!(matches!(shown[1].field, Field::Stepper { value: 30, .. }));
    assert!(matches!(shown[2].field, Field::Stepper { value: 10, .. }));
    assert!(shown.iter().all(|r| about(r).is_some()));
}

#[test]
fn a_disk_row_shows_and_changes_the_saved_value() {
    let saved = |k: &str| (k == "diskWarnFreeGb").then_some(json!(50));
    let shown = rows(&saved);
    assert!(matches!(shown[1].field, Field::Stepper { value: 50, .. }));
    assert_eq!(change(&shown[1], "+1"), Some(("diskWarnFreeGb", json!(55))));
    assert_eq!(change(&shown[1], "-1"), Some(("diskWarnFreeGb", json!(45))));
}
