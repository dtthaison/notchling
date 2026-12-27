use super::*;
use crate::sessions::testutil::TempDir;
use std::time::Instant;

#[test]
fn a_turn_is_one_at_a_time_for_the_same_lanes_and_gives_up_in_time() {
    let tmp = TempDir::new("turn-one");
    let (mine, other) = (tmp.path("a/lanes.json"), tmp.path("b/lanes.json"));
    let held = take_turn(&mine, Duration::ZERO).unwrap();
    let began = Instant::now();
    assert!(take_turn(&mine, Duration::from_millis(60)).is_none());
    assert!(began.elapsed() >= Duration::from_millis(60));
    assert!(take_turn(&other, Duration::ZERO).is_some());
    drop(held);
    assert!(take_turn(&mine, Duration::ZERO).is_some());
}

#[test]
fn a_waiting_turn_starts_when_the_one_before_it_ends() {
    let tmp = TempDir::new("turn-wait");
    let file = tmp.path("lanes.json");
    let held = take_turn(&file, Duration::ZERO).unwrap();
    std::thread::scope(|scope| {
        let next = scope.spawn(|| take_turn(&file, Duration::from_secs(20)).is_some());
        std::thread::sleep(Duration::from_millis(30));
        drop(held);
        assert!(next.join().unwrap());
    });
}

#[test]
fn a_claim_outlives_its_turn_and_ends_when_it_is_dropped_also_by_a_panic() {
    let tmp = TempDir::new("turn-claim");
    let (mine, other) = (tmp.path("a/lanes.json"), tmp.path("b/lanes.json"));
    let turn = take_turn(&mine, Duration::ZERO).unwrap();
    let claim = turn.claim("job-1", Some("/lanes/b")).unwrap();
    assert!(turn.claim("job-1", None).is_none(), "one at a time");
    drop(turn);
    let turn = take_turn(&mine, Duration::ZERO).unwrap();
    assert!(turn.claimed("job-1") && turn.claimed_in("/lanes/b"));
    assert!(!turn.claimed("job-2") && !turn.claimed_in("/lanes/c"));
    let theirs = take_turn(&other, Duration::ZERO).unwrap();
    assert!(!theirs.claimed("job-1"), "another Notchling folder");
    drop(claim);
    assert!(!turn.claimed("job-1"));
    let broken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _claim = turn.claim("job-1", None).unwrap();
        panic!("the restart broke");
    }));
    assert!(broken.is_err() && !turn.claimed("job-1"));
}
