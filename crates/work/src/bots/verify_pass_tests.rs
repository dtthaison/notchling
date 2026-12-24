use super::{changes_a_test, HeadPass};
use crate::bots::BotStore;
use crate::delivery::tier::Rules;

fn file(path: &str, mode: &str) -> String {
    format!("diff --git a/{path} b/{path}\n{mode}--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n+x\n")
}

#[test]
fn a_test_file_counts_only_when_it_gets_a_new_line() {
    let rules = Rules::from_text(None);
    let code = file("crates/a/src/lib.rs", "");
    let test = file("crates/a/src/lib_tests.rs", "");
    let added = file("crates/a/tests/new.rs", "new file mode 100644\n");
    let names = "diff --git a/crates/a/src/lib_tests.rs b/crates/a/src/lib_tests.rs\n";
    let deleted =
        format!("{names}deleted file mode 100644\n--- a/x\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n");
    let renamed = "diff --git a/crates/a/src/old.rs b/crates/a/src/lib_tests.rs\nsimilarity index 100%\nrename from crates/a/src/old.rs\nrename to crates/a/src/lib_tests.rs\n";
    assert!(changes_a_test(&format!("{code}{test}"), &rules));
    assert!(changes_a_test(&format!("{added}{code}"), &rules));
    assert!(!changes_a_test(&code, &rules));
    assert!(!changes_a_test(&format!("{code}{deleted}"), &rules));
    assert!(!changes_a_test(&format!("{deleted}{code}"), &rules));
    assert!(!changes_a_test(&format!("{code}{renamed}"), &rules));
    assert!(!changes_a_test(&format!("{renamed}{code}"), &rules));
    assert!(!changes_a_test("", &rules));
}

#[test]
fn a_pass_is_kept_for_the_exact_head() {
    let store = BotStore::in_memory_for_tests();
    let row = HeadPass {
        repo: "Octo/Hello".into(),
        pull: 7,
        head: "a".repeat(40),
        passed: true,
        reason: "no bug linked".into(),
        links: vec![12, 13],
        bugs: vec![13],
        body: "hash".into(),
        created_ms: 5,
    };
    store.put_head_pass(&row).unwrap();
    let kept = store
        .head_pass("octo/hello", 7, &row.head)
        .unwrap()
        .unwrap();
    assert_eq!(
        kept,
        HeadPass {
            repo: "octo/hello".into(),
            ..row.clone()
        }
    );
    assert!(kept.covers(&[12], &[]) && kept.covers(&[13, 12], &[13]));
    assert!(!kept.covers(&[14], &[]) && !kept.covers(&[12], &[12]));
    assert_eq!(
        store.head_pass("octo/hello", 7, &"b".repeat(40)).unwrap(),
        None
    );
    assert_eq!(store.head_pass("octo/hello", 8, &row.head).unwrap(), None);
    let failed = HeadPass {
        passed: false,
        ..row.clone()
    };
    store.put_head_pass(&failed).unwrap();
    let kept = store.head_pass("octo/hello", 7, &row.head).unwrap();
    assert!(!kept.unwrap().covers(&[12], &[]));
}

#[test]
fn only_the_newest_heads_of_a_pull_are_kept() {
    let store = BotStore::in_memory_for_tests();
    let row = |pull: u64, n: u64| HeadPass {
        repo: "Octo/Hello".into(),
        pull,
        head: format!("{n:040}"),
        passed: true,
        reason: "no bug linked".into(),
        links: Vec::new(),
        bugs: Vec::new(),
        body: "hash".into(),
        created_ms: n as i64,
    };
    store.put_head_pass(&row(8, 0)).unwrap();
    for n in 1..=8 {
        store.put_head_pass(&row(7, n)).unwrap();
    }
    let kept = |pull: u64, n: u64| {
        store
            .head_pass("octo/hello", pull, &format!("{n:040}"))
            .unwrap()
            .is_some()
    };
    let heads: Vec<u64> = (1..=8).filter(|n| kept(7, *n)).collect();
    assert_eq!(heads, [4, 5, 6, 7, 8]);
    assert!(kept(8, 0));
}
