use super::*;

const ID: &str = "5a1b0460-0000-4000-8000-000000000460";

#[test]
fn this_process_has_a_start_time_that_stays_the_same() {
    let pid = std::process::id();
    let first = shared::start_of(pid);
    assert!(first.is_some_and(|start| start > 0));
    assert_eq!(first, shared::start_of(pid));
}

#[test]
fn the_real_lease_can_be_taken_and_taken_again_after_it_is_dropped() {
    let home = std::env::temp_dir().join(format!("nl-lease-460-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let lease = Lease::acquire(&home, ID);
    assert!(lease.is_some());
    assert!(Lease::acquire(&home, ID).is_none());
    drop(lease);
    assert!(Lease::acquire(&home, ID).is_some());
    let _ = std::fs::remove_dir_all(&home);
}
