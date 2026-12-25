#![allow(dead_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::backtrace::Backtrace;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

const SAMPLE_BYTES: usize = 128 * 1024;

const FRAMES: usize = 4;

pub struct Counting;

static LIVE: AtomicIsize = AtomicIsize::new(0);
static PEAK: AtomicIsize = AtomicIsize::new(0);
static SINCE: AtomicUsize = AtomicUsize::new(0);
static SAMPLING: AtomicBool = AtomicBool::new(false);
static SAMPLES: Mutex<Option<HashMap<usize, (usize, Backtrace)>>> = Mutex::new(None);

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

fn grew(by: isize) {
    let now = LIVE.fetch_add(by, Ordering::Relaxed) + by;
    if by > 0 {
        PEAK.fetch_max(now, Ordering::Relaxed);
    }
}

fn unwatched(run: impl FnOnce()) {
    let entered = INSIDE.try_with(|inside| !inside.replace(true));
    if entered == Ok(true) {
        run();
        let _ = INSIDE.try_with(|inside| inside.set(false));
    }
}

fn born(at: *mut u8, size: usize) {
    if !SAMPLING.load(Ordering::Relaxed) || at.is_null() {
        return;
    }
    let seen = SINCE.fetch_add(size, Ordering::Relaxed) + size;
    if seen < SAMPLE_BYTES {
        return;
    }
    unwatched(|| {
        SINCE.store(0, Ordering::Relaxed);
        let trace = Backtrace::force_capture();
        let mut samples = SAMPLES.lock().unwrap_or_else(PoisonError::into_inner);
        samples
            .get_or_insert_with(HashMap::new)
            .insert(at as usize, (seen, trace));
    });
}

fn died(at: *mut u8) {
    if !SAMPLING.load(Ordering::Relaxed) {
        return;
    }
    unwatched(|| {
        let mut samples = SAMPLES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(samples) = samples.as_mut() {
            samples.remove(&(at as usize));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grew(layout.size() as isize);
        let at = System.alloc(layout);
        born(at, layout.size());
        at
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        grew(-(layout.size() as isize));
        died(at);
        System.dealloc(at, layout);
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        grew(size as isize - layout.size() as isize);
        died(at);
        let to = System.realloc(at, layout, size);
        born(to, size);
        to
    }
}

pub fn live_mb() -> f64 {
    LIVE.load(Ordering::Relaxed) as f64 / 1e6
}

pub fn peak_mb() -> f64 {
    PEAK.load(Ordering::Relaxed) as f64 / 1e6
}

#[cfg(target_os = "macos")]
pub fn footprint_mb() -> (f64, f64) {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let at = &mut info as *mut libc::rusage_info_v4 as *mut libc::rusage_info_t;
    let read = unsafe { libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V4, at) };
    assert_eq!(read, 0, "this process's own numbers");
    (
        info.ri_phys_footprint as f64 / 1e6,
        info.ri_lifetime_max_phys_footprint as f64 / 1e6,
    )
}

#[cfg(not(target_os = "macos"))]
pub fn footprint_mb() -> (f64, f64) {
    (0.0, 0.0)
}

pub fn sample(on: bool) {
    SAMPLING.store(on, Ordering::Relaxed);
}

fn site(trace: &Backtrace) -> String {
    let text = trace.to_string();
    let mut names: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().split_once(": ").map(|(_, name)| name))
        .filter(|name| !name.contains("::heap::") && !name.contains("__rust"))
        .filter(|name| name.contains("notchling") || name.contains("rusqlite"))
        .collect();
    names.dedup();
    names.truncate(FRAMES);
    match names.is_empty() {
        true => text.lines().skip(8).take(8).collect::<Vec<_>>().join(" | "),
        false => names.join(" < "),
    }
}

pub fn holders(top: usize) -> Vec<(f64, String)> {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    unwatched(|| {
        let samples = SAMPLES.lock().unwrap_or_else(PoisonError::into_inner);
        for (bytes, trace) in samples.iter().flat_map(|samples| samples.values()) {
            *found.entry(site(trace)).or_default() += bytes;
        }
    });
    let mut found: Vec<(f64, String)> = found
        .into_iter()
        .map(|(site, bytes)| (bytes as f64 / 1e6, site))
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.truncate(top);
    found
}
