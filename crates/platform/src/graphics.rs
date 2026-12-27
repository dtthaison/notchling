#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub gpu: u64,
    pub surfaces: u64,
}

#[cfg(target_os = "macos")]
pub fn usage() -> Option<Usage> {
    const TASK_VM_INFO: libc::c_uint = 22;
    const PURGEABLE_NONVOLATILE: usize = 22;
    const GRAPHICS_FOOTPRINT: usize = 34;
    const WORDS: usize = 42;
    extern "C" {
        static mach_task_self_: libc::c_uint;
        fn task_info(
            task: libc::c_uint,
            flavor: libc::c_uint,
            info: *mut u64,
            count: *mut libc::c_uint,
        ) -> libc::c_int;
    }
    let mut words = [0u64; WORDS];
    let mut count = 2 * WORDS as libc::c_uint;
    // SAFETY: `count` is the size of `words` in 32-bit units and the kernel writes at most that;
    // the first fields of `task_vm_info` are 64-bit but for one pair of 32-bit ones, so each
    // index counts 8 bytes.
    let read = unsafe {
        task_info(
            mach_task_self_,
            TASK_VM_INFO,
            words.as_mut_ptr(),
            &mut count,
        )
    };
    let resident_and_compressed = |at: usize| words[at].saturating_add(words[at + 1]);
    (read == 0 && count as usize >= 2 * (GRAPHICS_FOOTPRINT + 2)).then(|| Usage {
        gpu: resident_and_compressed(GRAPHICS_FOOTPRINT),
        surfaces: resident_and_compressed(PURGEABLE_NONVOLATILE),
    })
}

#[cfg(not(target_os = "macos"))]
pub fn usage() -> Option<Usage> {
    None
}
