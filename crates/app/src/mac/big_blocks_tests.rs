use std::alloc::{GlobalAlloc, Layout};

use super::{BigBlocks, BIG};

fn from_malloc(at: *mut u8) -> bool {
    // SAFETY: malloc_size answers 0 for an address no malloc zone owns.
    unsafe { libc::malloc_size(at.cast()) > 0 }
}

#[test]
fn a_big_block_is_zeroed_usable_and_not_held_by_malloc() {
    let layout = Layout::from_size_align(BIG + 5, 16).unwrap();
    // SAFETY: the block is used within its size and freed once with its own layout.
    unsafe {
        let at = BigBlocks.alloc_zeroed(layout);
        assert_eq!((*at, *at.add(BIG + 4)), (0, 0));
        at.write_bytes(7, layout.size());
        assert_eq!(*at.add(BIG + 4), 7);
        assert!(!from_malloc(at));
        BigBlocks.dealloc(at, layout);
        let small = Layout::from_size_align(BIG - 1, 16).unwrap();
        let at = BigBlocks.alloc(small);
        assert!(from_malloc(at));
        BigBlocks.dealloc(at, small);
    }
}

#[test]
fn a_block_keeps_its_content_across_the_limit_in_both_directions() {
    let sizes = [64, BIG - 1, BIG, 3 * BIG, 3 * BIG - 1, BIG + 1, 100, 200];
    let layout = |size| Layout::from_size_align(size, 8).unwrap();
    // SAFETY: every call passes the layout the block was last given, and every access stays
    // within the smaller of the two sizes.
    unsafe {
        let mut at = BigBlocks.alloc(layout(sizes[0]));
        for i in 0..64 {
            at.add(i).write(i as u8);
        }
        for pair in sizes.windows(2) {
            let last = pair[0].min(pair[1]) - 1;
            at.add(last).write(last as u8);
            at = BigBlocks.realloc(at, layout(pair[0]), pair[1]);
            assert!(!at.is_null());
            assert_eq!(*at.add(last), last as u8, "{pair:?}");
            assert!((0..64).all(|i| *at.add(i) == i as u8), "{pair:?}");
        }
        BigBlocks.dealloc(at, layout(sizes[sizes.len() - 1]));
    }
}

#[test]
fn a_big_block_with_a_wide_alignment_gets_it() {
    let layout = Layout::from_size_align(BIG, 1 << 20).unwrap();
    // SAFETY: the block is freed once with its own layout.
    unsafe {
        let at = BigBlocks.alloc(layout);
        assert!(!at.is_null());
        assert_eq!(at as usize % (1 << 20), 0);
        BigBlocks.dealloc(at, layout);
    }
}
