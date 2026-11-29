use super::*;
use notchling_engine::bots::review_state::ReviewRow;
use notchling_engine::bots::BotStore;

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

#[test]
fn the_digest_notice_can_be_closed_with_done() {
    let digest = Digest {
        id: format!("{DIGEST_PREFIX}p1:1"),
        project: "p1".into(),
        summary: Summary::default(),
        at_ms: 5,
    };
    let item = digest_item(&digest);
    let actions: Vec<_> = item.actions.iter().map(|a| a.id).collect();
    assert_eq!(actions, vec![ActionId::Done]);
}
