use notchling_local_api::footprint::{self, AppReport};
use serde_json::Value;
use std::path::Path;

#[cfg(test)]
#[path = "app_footprint_tests.rs"]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub footprint: u64,
    pub resident: u64,
    pub peak_footprint: u64,
}

pub fn with_app(mut status: Value, app_dir: &Path) -> Value {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let report = footprint::read(app_dir, now_ms).and_then(|r| live(r, memory_of));
    let value = report.and_then(|r| serde_json::to_value(r).ok());
    if let (Some(value), Some(map)) = (value, status.as_object_mut()) {
        map.insert("app".into(), value);
    }
    status
}

pub fn live(mut report: AppReport, read: impl Fn(u32) -> Option<Memory>) -> Option<AppReport> {
    let stale = report.age_secs.unwrap_or(0) > 3 * footprint::EVERY_SECS;
    let memory = read(report.pid).filter(|_| !stale)?;
    report.footprint_bytes = Some(memory.footprint);
    report.resident_bytes = Some(memory.resident);
    report.peak_footprint_bytes = Some(memory.peak_footprint);
    Some(report)
}

#[cfg(target_os = "macos")]
pub fn memory_of(pid: u32) -> Option<Memory> {
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let ptr = &mut info as *mut libc::rusage_info_v4 as *mut libc::rusage_info_t;
    let rc = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, ptr) };
    (rc == 0).then_some(Memory {
        footprint: info.ri_phys_footprint,
        resident: info.ri_resident_size,
        peak_footprint: info.ri_lifetime_max_phys_footprint,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn memory_of(_pid: u32) -> Option<Memory> {
    None
}
