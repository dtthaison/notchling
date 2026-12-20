use crate::common;

use common::*;
use notchling_engine::transcript::locate::{
    find_transcript_at, folder_walks_on_this_thread, WALK_MISS_TTL,
};
use std::time::{Duration, Instant};

#[test]
fn a_missing_transcript_walks_the_folder_once_per_miss_ttl() {
    let scratch = Scratch::new("locate-miss");
    for n in 0..30 {
        scratch.write(&format!("projects/-other-{n}/x.jsonl"), "{}\n");
    }
    let projects = s(&scratch.path("projects"));
    let start = Instant::now();
    let before = folder_walks_on_this_thread();
    for tick in 0..4 {
        let now = start + Duration::from_secs(2 * tick);
        assert_eq!(
            find_transcript_at(&projects, "gone", "/work/app", now),
            None
        );
    }
    assert_eq!(
        folder_walks_on_this_thread() - before,
        1,
        "four ticks inside the miss time walk once"
    );

    let late = scratch.write("projects/-other-4/gone.jsonl", "{}\n");
    let after = start + WALK_MISS_TTL + Duration::from_secs(1);
    assert_eq!(
        find_transcript_at(&projects, "gone", "/work/app", after),
        Some(s(&late)),
        "a file that turns up is found once the miss time is over"
    );
    assert_eq!(folder_walks_on_this_thread() - before, 2);
    assert_eq!(
        find_transcript_at(&projects, "gone", "/work/app", after),
        Some(s(&late))
    );
    assert_eq!(folder_walks_on_this_thread() - before, 2);
}
