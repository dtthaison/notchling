use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr::{copy_nonoverlapping, null_mut};

const BIG: usize = 4 * 1024 * 1024;

const PAGE: usize = 4096;

pub struct BigBlocks;

fn mapped(layout: Layout) -> bool {
    layout.size() >= BIG && layout.align() <= PAGE
}

fn map(size: usize) -> *mut u8 {
    let access = libc::PROT_READ | libc::PROT_WRITE;
    let kind = libc::MAP_ANON | libc::MAP_PRIVATE;
    let at = unsafe { libc::mmap(null_mut(), size, access, kind, -1, 0) };
    match at == libc::MAP_FAILED {
        true => null_mut(),
        false => at.cast(),
    }
}

unsafe impl GlobalAlloc for BigBlocks {
    #[inline(never)]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        match mapped(layout) {
            true => map(layout.size()),
            false => System.alloc(layout),
        }
    }

    #[inline(never)]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        match mapped(layout) {
            true => map(layout.size()),
            false => System.alloc_zeroed(layout),
        }
    }

    #[inline(never)]
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if mapped(layout) {
            libc::munmap(at.cast(), layout.size());
        } else {
            System.dealloc(at, layout);
        }
    }

    #[inline(never)]
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let wanted = Layout::from_size_align_unchecked(size, layout.align());
        match (mapped(layout), mapped(wanted)) {
            (false, false) => return System.realloc(at, layout, size),
            (true, true) if layout.size().div_ceil(PAGE) == size.div_ceil(PAGE) => return at,
            _ => {}
        }
        let to = self.alloc(wanted);
        if !to.is_null() {
            copy_nonoverlapping(at, to, layout.size().min(size));
            self.dealloc(at, layout);
        }
        to
    }
}

#[cfg(test)]
#[path = "big_blocks_tests.rs"]
mod tests;
