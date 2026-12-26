#[cfg(target_os = "macos")]
pub fn give_back_freed_memory() {
    extern "C" {
        fn malloc_zone_pressure_relief(zone: *mut libc::c_void, goal: libc::size_t)
            -> libc::size_t;
    }
    unsafe {
        malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
}

#[cfg(not(target_os = "macos"))]
pub fn give_back_freed_memory() {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub used: u64,
    pub allocated: u64,
}

#[cfg(target_os = "macos")]
pub fn usage() -> Option<Usage> {
    #[repr(C)]
    #[derive(Default)]
    struct Statistics {
        blocks_in_use: libc::c_uint,
        size_in_use: libc::size_t,
        max_size_in_use: libc::size_t,
        size_allocated: libc::size_t,
    }
    extern "C" {
        fn malloc_zone_statistics(zone: *mut libc::c_void, statistics: *mut Statistics);
    }
    let mut statistics = Statistics::default();
    // SAFETY: a null zone asks for the sum over all zones, and `Statistics` has the layout of
    // `malloc_statistics_t`.
    unsafe {
        malloc_zone_statistics(std::ptr::null_mut(), &mut statistics);
    }
    Some(Usage {
        used: statistics.size_in_use as u64,
        allocated: statistics.size_allocated as u64,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn usage() -> Option<Usage> {
    None
}

#[cfg(all(test, target_os = "macos"))]
#[path = "heap_tests.rs"]
mod tests;
