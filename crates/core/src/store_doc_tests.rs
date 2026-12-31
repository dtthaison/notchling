use super::*;
use crate::testutil::TempDir;

#[test]
fn putting_a_document_does_not_read_the_one_it_replaces() {
    let tmp = TempDir::new("store-put");
    let dir = tmp.path("data");
    open(&dir)
        .unwrap()
        .execute(
            "INSERT INTO docs (name, value) VALUES ('limits', x'ff00')",
            [],
        )
        .unwrap();
    assert!(doc(&dir, "limits").is_err(), "the old value can't be read");

    put_doc(&dir, "limits", "{}").unwrap();

    assert_eq!(doc(&dir, "limits").unwrap().as_deref(), Some("{}"));
}

#[test]
fn a_refused_put_leaves_the_old_document() {
    let tmp = TempDir::new("store-put-refused");
    let dir = tmp.path("data");
    put_doc(&dir, "limits", "1").unwrap();
    open(&dir)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER no_update BEFORE UPDATE ON docs
             BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .unwrap();

    assert!(put_doc(&dir, "limits", "2").is_err());

    assert_eq!(doc(&dir, "limits").unwrap().as_deref(), Some("1"));
}
