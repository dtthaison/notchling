use super::landed::{mark, pending, take};
use notchling_engine::sessions::testutil::TempDir;
use notchling_engine::store;

#[test]
fn a_landed_batch_is_kept_and_taken_once_whatever_the_case() {
    let dir = TempDir::new("landed-take");
    mark(&dir.path("d"), "Octo/Hello", "abc123").unwrap();
    assert_eq!(pending(&dir.path("d")).unwrap().len(), 1);
    assert_eq!(
        take(&dir.path("d"), "octo/hello").unwrap().as_deref(),
        Some("abc123")
    );
    assert_eq!(take(&dir.path("d"), "octo/hello").unwrap(), None);
    assert!(pending(&dir.path("d")).unwrap().is_empty());
}

#[test]
fn a_later_landing_replaces_an_earlier_one_for_the_project() {
    let dir = TempDir::new("landed-replace");
    mark(&dir.path("d"), "octo/hello", "one").unwrap();
    mark(&dir.path("d"), "octo/hello", "two").unwrap();
    mark(&dir.path("d"), "octo/other", "three").unwrap();
    let kept = pending(&dir.path("d")).unwrap();
    assert_eq!(kept["octo/hello"], "two");
    assert_eq!(kept.len(), 2);
}

#[test]
fn taking_from_nothing_writes_nothing_and_a_bad_doc_is_an_error() {
    let dir = TempDir::new("landed-empty");
    assert_eq!(take(&dir.path("d"), "octo/hello").unwrap(), None);
    assert!(store::doc(&dir.path("d"), super::landed::DOC)
        .unwrap()
        .is_none());
    store::put_doc(&dir.path("d"), super::landed::DOC, "not json").unwrap();
    assert!(mark(&dir.path("d"), "octo/hello", "x").is_err());
    assert!(pending(&dir.path("d")).is_err());
}
