use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};

pub const OVER: i32 = 3;

static LIMIT: AtomicUsize = AtomicUsize::new(0);

static USED: AtomicIsize = AtomicIsize::new(0);

pub struct Capped<A>(pub A);

pub fn set(limit: usize) {
    USED.store(0, Ordering::Relaxed);
    LIMIT.store(limit, Ordering::Relaxed);
}

fn count(before: usize, after: usize) {
    let limit = LIMIT.load(Ordering::Relaxed);
    if limit == 0 {
        return;
    }
    let change = after as isize - before as isize;
    let used = USED
        .fetch_add(change, Ordering::Relaxed)
        .saturating_add(change);
    if change > 0 && used > 0 && used as usize > limit {
        unsafe { libc::_exit(OVER) }
    }
}

unsafe impl<A: GlobalAlloc> GlobalAlloc for Capped<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(0, layout.size());
        self.0.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(0, layout.size());
        self.0.alloc_zeroed(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(layout.size(), 0);
        self.0.dealloc(at, layout);
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(layout.size(), size);
        self.0.realloc(at, layout, size)
    }
}
