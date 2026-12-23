use super::*;

fn space(free_gb: u64) -> Space {
    Space {
        free: free_gb * GB,
        total: 500 * GB,
    }
}

fn reserve() -> (tempfile::TempDir, Reserve) {
    let dir = tempfile::tempdir().unwrap();
    let reserve = Reserve::sized(dir.path(), 3 * CHUNK as u64 + 5);
    (dir, reserve)
}

#[test]
fn the_reserve_is_made_above_forty_gb_at_its_full_size() {
    let (_dir, reserve) = reserve();
    assert_eq!(
        reserve.step(space(41), Thresholds::default()),
        Moved::Created
    );
    assert_eq!(
        std::fs::metadata(reserve.path()).unwrap().len(),
        3 * CHUNK as u64 + 5
    );
    assert_eq!(reserve.step(space(41), Thresholds::default()), Moved::Kept);
}

#[test]
fn no_reserve_is_made_at_or_under_forty_gb() {
    let (_dir, reserve) = reserve();
    assert_eq!(reserve.step(space(40), Thresholds::default()), Moved::Kept);
    assert_eq!(reserve.step(space(25), Thresholds::default()), Moved::Kept);
    assert!(!reserve.present());
}

#[test]
fn the_reserve_goes_under_ten_gb() {
    let (_dir, reserve) = reserve();
    reserve.step(space(80), Thresholds::default());
    assert_eq!(reserve.step(space(10), Thresholds::default()), Moved::Kept);
    assert!(reserve.present());
    assert_eq!(
        reserve.step(space(9), Thresholds::default()),
        Moved::Released
    );
    assert!(!reserve.present());
    assert_eq!(reserve.step(space(9), Thresholds::default()), Moved::Kept);
}

#[test]
fn the_reserve_comes_back_only_above_forty_gb() {
    let (_dir, reserve) = reserve();
    reserve.step(space(80), Thresholds::default());
    reserve.step(space(5), Thresholds::default());
    assert_eq!(reserve.step(space(30), Thresholds::default()), Moved::Kept);
    assert!(!reserve.present());
    assert_eq!(
        reserve.step(space(60), Thresholds::default()),
        Moved::Created
    );
    assert!(reserve.present());
}

#[test]
fn no_reserve_is_made_unless_the_disk_stays_over_forty_gb_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let reserve = Reserve::new(dir.path());
    assert_eq!(reserve.step(space(41), Thresholds::default()), Moved::Kept);
    assert_eq!(reserve.step(space(42), Thresholds::default()), Moved::Kept);
    assert!(!reserve.present());
}

#[test]
fn a_failed_write_leaves_no_half_file() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("file");
    std::fs::write(&blocked, b"x").unwrap();
    let reserve = Reserve::sized(&blocked, CHUNK as u64);
    assert_eq!(reserve.step(space(80), Thresholds::default()), Moved::Kept);
    assert!(!reserve.present());
}
