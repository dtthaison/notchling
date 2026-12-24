use super::*;
use notchling_work::bots::review_state::ReviewRow;
use notchling_work::bots::BotStore;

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
        model: None,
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
        posted: 0,
        review_url: None,
    };
    let item = digest_item(&digest);
    let actions: Vec<_> = item.actions.iter().map(|a| a.id).collect();
    assert_eq!(actions, vec![ActionId::Done]);
}

fn posted(store: &BotStore, head: &str, url: Option<&str>) {
    let record = notchling_work::bots::review_post::PostRecord {
        state: "posted".into(),
        review_url: url.map(str::to_string),
        ..Default::default()
    };
    store
        .put_review_post("p1", "o/r", 1, head, &record)
        .unwrap();
}

#[test]
fn the_digest_counts_posted_reviews_and_links_the_newest() {
    let store = BotStore::in_memory_for_tests();
    let rows = vec![row("a", 1, 10), row("b", 1, 30), row("c", 1, 20)];
    posted(
        &store,
        "a",
        Some("https://github.com/o/r/pull/1#pullrequestreview-1"),
    );
    posted(
        &store,
        "b",
        Some("https://github.com/o/r/pull/1#pullrequestreview-2"),
    );
    posted(&store, "c", Some("https://evil.example/x"));
    let (count, url) = posted_of(&store, &rows);
    assert_eq!(count, 3);
    assert_eq!(
        url.as_deref(),
        Some("https://github.com/o/r/pull/1#pullrequestreview-2")
    );
    let item = digest_item(&Digest {
        id: format!("{DIGEST_PREFIX}p1:1"),
        project: "p1".into(),
        summary: Summary::default(),
        at_ms: 5,
        posted: count,
        review_url: url.clone(),
    });
    assert_eq!(item.open, Some(serde_json::json!({"url": url})));
    assert!(item.detail.contains('3'));
}

#[test]
fn a_digest_with_nothing_posted_has_no_link() {
    let store = BotStore::in_memory_for_tests();
    assert_eq!(posted_of(&store, &[row("a", 1, 10)]), (0, None));
    let item = digest_item(&Digest {
        id: format!("{DIGEST_PREFIX}p1:1"),
        project: "p1".into(),
        summary: Summary::default(),
        at_ms: 5,
        posted: 0,
        review_url: None,
    });
    assert_eq!(item.open, None);
}
