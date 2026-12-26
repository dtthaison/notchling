use super::usage;

#[test]
fn a_held_block_counts_as_in_use_and_allocated() {
    let held = std::hint::black_box(vec![7u8; 8 << 20]);
    let usage = usage().expect("macOS counts its heap");
    assert!(usage.used >= held.len() as u64, "{usage:?}");
    assert!(usage.allocated >= usage.used, "{usage:?}");
}
