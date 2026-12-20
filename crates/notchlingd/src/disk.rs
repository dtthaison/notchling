use crate::contract::{self, Failure};
use notchling_engine::delegate::options;
use notchling_engine::settings::keys::{DISK_MIN_FREE_FOR_WRITE, DISK_PAUSE_FREE, DISK_WARN_FREE};
use notchling_engine::settings::Settings;
use notchling_locale::disk as words;
use serde_json::{json, Value};
use std::path::Path;

pub const GB: u64 = 1_000_000_000;
pub const DEFAULT_WRITE_GB: u64 = 40;
pub const DEFAULT_WARN_GB: u64 = 30;
pub const DEFAULT_PAUSE_GB: u64 = 10;
pub const RETRY_AFTER_MS: u64 = 600_000;
pub const WATCH_ENV: &str = "NOTCHLING_DISK_WATCH";

pub fn daemon_probe(watch: Option<&std::ffi::OsStr>) -> Option<std::sync::Arc<dyn FreeSpace>> {
    if watch.is_some_and(|value| value == "off") {
        return None;
    }
    Some(std::sync::Arc::new(Statvfs))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

pub trait FreeSpace: Send + Sync {
    fn space(&self, path: &Path) -> Option<Space>;
}

pub struct Statvfs;

impl FreeSpace for Statvfs {
    #[cfg(unix)]
    #[allow(clippy::useless_conversion)]
    fn space(&self, path: &Path) -> Option<Space> {
        use std::os::unix::ffi::OsStrExt;
        let name = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        // SAFETY: statvfs is plain old data, so all zeroes is a valid value.
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: name is a valid C string and stat a valid place to write.
        if unsafe { libc::statvfs(name.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let unit = u64::from(stat.f_frsize);
        Some(Space {
            free: u64::from(stat.f_bavail).saturating_mul(unit),
            total: u64::from(stat.f_blocks).saturating_mul(unit),
        })
    }

    #[cfg(not(unix))]
    fn space(&self, _path: &Path) -> Option<Space> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thresholds {
    pub write_gb: u64,
    pub warn_gb: u64,
    pub pause_gb: u64,
}

impl Default for Thresholds {
    fn default() -> Thresholds {
        Thresholds {
            write_gb: DEFAULT_WRITE_GB,
            warn_gb: DEFAULT_WARN_GB,
            pause_gb: DEFAULT_PAUSE_GB,
        }
    }
}

impl Thresholds {
    pub fn read(settings_file: &Path) -> Thresholds {
        let settings = Settings::open(settings_file).ok();
        let get = |key: &str, fallback: u64| {
            settings
                .as_ref()
                .and_then(|s| s.get_i64(key))
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(fallback)
        };
        Thresholds {
            write_gb: get(DISK_MIN_FREE_FOR_WRITE, DEFAULT_WRITE_GB),
            warn_gb: get(DISK_WARN_FREE, DEFAULT_WARN_GB),
            pause_gb: get(DISK_PAUSE_FREE, DEFAULT_PAUSE_GB),
        }
    }

    pub fn blocks_write(&self, space: Space) -> bool {
        space.free < self.write_gb.saturating_mul(GB)
    }

    pub fn warns(&self, space: Space) -> bool {
        space.free < self.warn_gb.saturating_mul(GB)
    }

    pub fn pauses(&self, space: Space) -> bool {
        space.free < self.pause_gb.saturating_mul(GB)
    }
}

pub fn whole_gb(bytes: u64) -> u64 {
    bytes / GB
}

pub fn status(path: &Path, space: Option<Space>, thresholds: Thresholds) -> Value {
    json!({
        "path": path.to_string_lossy(),
        "free": space.map(|s| s.free),
        "total": space.map(|s| s.total),
        "freeGb": space.map(|s| whole_gb(s.free)),
        "totalGb": space.map(|s| whole_gb(s.total)),
        "writeMinFreeGb": thresholds.write_gb,
        "warnFreeGb": thresholds.warn_gb,
        "pauseFreeGb": thresholds.pause_gb,
        "blocksWrite": space.map(|s| thresholds.blocks_write(s)),
        "warns": space.map(|s| thresholds.warns(s)),
    })
}

pub fn status_lines(status: &Value) -> Vec<String> {
    let number = |key: &str| status[key].as_u64().map(|n| n.to_string());
    let mut lines = Vec::new();
    match (number("freeGb"), number("totalGb")) {
        (Some(free), Some(total)) => lines.push(words::status_free(
            &free,
            &total,
            status["path"].as_str().unwrap_or_default(),
        )),
        _ => lines.push(words::status_unknown().to_string()),
    }
    if let Some(need) = number("writeMinFreeGb") {
        lines.push(words::status_write(&need));
    }
    if let Some(warn) = number("warnFreeGb") {
        lines.push(words::status_warn(&warn));
    }
    if let Some(pause) = number("pauseFreeGb") {
        lines.push(words::status_pause(&pause));
    }
    lines
}

pub fn write_refusal(
    args: &[String],
    cwd: &Path,
    home: &Path,
    settings_file: &Path,
    probe: &dyn FreeSpace,
) -> Option<Failure> {
    let parsed = options::parse(args, cwd, Some(home)).ok()?;
    if !parsed.options.write {
        return None;
    }
    let folder = Path::new(&parsed.options.folder);
    let space = probe.space(folder)?;
    let thresholds = Thresholds::read(settings_file);
    if !thresholds.blocks_write(space) {
        return None;
    }
    let mut failure = Failure::new(contract::BUSY, "busy", words::write_refused());
    failure.retry_after_ms = Some(RETRY_AFTER_MS);
    failure.human = Some(words::write_refused_detail(
        &whole_gb(space.free).to_string(),
        &parsed.options.folder,
        &thresholds.write_gb.to_string(),
    ));
    Some(failure)
}

pub fn note_write_job(args: &[String], cwd: &Path, home: &Path, data_dir: &Path) -> bool {
    let Ok(parsed) = options::parse(args, cwd, Some(home)) else {
        return false;
    };
    if !parsed.options.write {
        return false;
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default();
    folders::note_start(
        data_dir,
        Path::new(&parsed.options.folder),
        now_ms,
        std::process::id(),
        &notchling_engine::delegate::build_target::shared_root(),
        &folders::SystemProcs,
    )
}

#[path = "disk_clean.rs"]
pub mod clean;
#[path = "disk_cli.rs"]
pub mod cli;
#[path = "disk_folders.rs"]
pub mod folders;
#[path = "disk_pause.rs"]
pub(crate) mod pause;
#[path = "disk_ops.rs"]
pub mod serve;
#[path = "disk_watch.rs"]
pub(crate) mod watch;

#[cfg(test)]
#[path = "disk_tests.rs"]
mod tests;

pub(crate) fn cleaner_for(
    data_dir: &Path,
    consent: &std::sync::Arc<crate::consent_ops::ConsentOps>,
) -> std::sync::Arc<clean::Cleaner> {
    let cleaner = clean::Cleaner::for_daemon(data_dir.to_path_buf());
    cleaner.set_consent(consent);
    cleaner
}

pub(crate) fn daemon_options() -> crate::daemon::DaemonOptions {
    crate::daemon::DaemonOptions {
        disk: daemon_probe(std::env::var_os(WATCH_ENV).as_deref()),
        ..crate::daemon::DaemonOptions::default()
    }
}
