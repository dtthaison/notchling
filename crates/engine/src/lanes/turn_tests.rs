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
