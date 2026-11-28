use super::*;
use notchling_engine::bots::review_state::ReviewRow;

fn row(head: &str, total: u32, created_ms: i64) -> ReviewRow {
    ReviewRow {
        project: "p1".into(),
        repo: "o/r".into(),
        pull: 1,
        head_sha: head.into(),
        run: "r".into(),
        output: "o".into(),
        verdict: "v".into(),
        total,
        high: 0,
        medium: 0,
        low: 0,
        too_large: false,
        created_ms,
    }
}

fn item_of(id: &str) -> Item {
    Item {
        id: id.to_string(),
        ..Default::default()
    }
}

#[test]
fn feedback_after_a_restart_is_rebuilt_from_the_digested_rows() {
    let store = Arc::new(BotStore::in_memory_for_tests());
    store.add_review(&row("a", 3, 10)).unwrap();
    store.add_review(&row("b", 2, 20)).unwrap();
    let at = 3 * DAY_MS + 5;
    store.mark_digested_through("p1", at, 20).unwrap();
    let id = digest_id("p1", at);
    let restored = RestoredAnswers::new(store.clone());
    assert!(restored.answered(&item_of(&id), USEFUL));
    assert_eq!(store.precision("p1").unwrap().useful, 5);
    assert!(!restored.answered(&item_of(&id), NOT_USEFUL));
    assert!(!restored.answered(&item_of("bot-digest:nonsense"), USEFUL));
}

#[test]
fn a_row_saved_after_the_read_is_not_marked_digested() {
    let store = Arc::new(BotStore::in_memory_for_tests());
    store.add_review(&row("a", 1, 10)).unwrap();
    store.add_review(&row("b", 1, 30)).unwrap();
    assert_eq!(store.mark_digested_through("p1", 99, 10).unwrap(), 1);
    let left = store.undigested_reviews("p1").unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].head_sha, "b");
}
