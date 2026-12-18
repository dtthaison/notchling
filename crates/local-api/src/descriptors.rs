use crate::wire::OpenFiles;

pub const WANTED: u64 = 4096;
pub const WARN_PERCENT: u64 = 80;

pub fn open_files() -> Option<OpenFiles> {
    Some(OpenFiles {
        open: open_count()?,
        limit: soft_limit()?,
    })
}

pub fn open_count() -> Option<u64> {
    let listed = std::fs::read_dir(fd_dir()).ok()?.count();
    u64::try_from(listed.saturating_sub(1)).ok()
}

fn fd_dir() -> &'static str {
    if cfg!(target_os = "linux") {
        "/proc/self/fd"
    } else {
        "/dev/fd"
    }
}

pub fn raised(current: u64, hard: u64, wanted: u64) -> u64 {
    if current >= wanted {
        return current;
    }
    wanted.min(hard).max(current)
}

pub fn past_warning(files: &OpenFiles) -> bool {
    files.limit > 0 && files.open.saturating_mul(100) >= files.limit.saturating_mul(WARN_PERCENT)
}

#[cfg(unix)]
fn wide<T: Into<u128>>(value: T) -> u64 {
    u64::try_from(value.into()).unwrap_or(u64::MAX)
}

#[cfg(unix)]
fn read_limit() -> Option<libc::rlimit> {
    let mut now = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    (unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut now) } == 0).then_some(now)
}

#[cfg(unix)]
pub fn soft_limit() -> Option<u64> {
    read_limit().map(|now| wide(now.rlim_cur))
}

#[cfg(unix)]
pub fn raise_soft_limit(wanted: u64) -> Option<(u64, u64)> {
    let now = read_limit()?;
    let before = wide(now.rlim_cur);
    let target = raised(before, wide(now.rlim_max), wanted);
    if target == before {
        return Some((before, before));
    }
    let next = libc::rlimit {
        rlim_cur: target as libc::rlim_t,
        rlim_max: now.rlim_max,
    };
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &next) } != 0 {
        return Some((before, before));
    }
    Some((before, soft_limit().unwrap_or(before)))
}

#[cfg(unix)]
pub fn set_soft_limit(limit: u64) -> bool {
    let Some(now) = read_limit() else {
        return false;
    };
    let next = libc::rlimit {
        rlim_cur: (limit as libc::rlim_t).min(now.rlim_max),
        rlim_max: now.rlim_max,
    };
    unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &next) == 0 }
}

#[cfg(not(unix))]
pub fn soft_limit() -> Option<u64> {
    None
}

#[cfg(not(unix))]
pub fn raise_soft_limit(_wanted: u64) -> Option<(u64, u64)> {
    None
}

#[cfg(not(unix))]
pub fn set_soft_limit(_limit: u64) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_rises_to_the_wanted_count_but_never_past_the_hard_limit_or_down() {
        assert_eq!(raised(256, u64::MAX, 4096), 4096);
        assert_eq!(raised(256, 1024, 4096), 1024);
        assert_eq!(raised(8192, u64::MAX, 4096), 8192);
        assert_eq!(raised(256, 100, 4096), 256);
    }

    #[test]
    fn the_warning_starts_at_four_fifths_of_the_limit() {
        let at = |open, limit| past_warning(&OpenFiles { open, limit });
        assert!(!at(204, 256));
        assert!(at(205, 256));
        assert!(at(245, 256));
        assert!(!at(3000, 4096));
        assert!(at(3277, 4096));
        assert!(!at(10, 0));
    }

    #[cfg(unix)]
    #[test]
    fn the_open_count_sees_a_new_file() {
        use std::os::fd::AsRawFd;
        let held: Vec<_> = (0..8)
            .map(|_| std::fs::File::open("/dev/null").unwrap())
            .collect();
        assert!(open_count().unwrap() >= 8);
        let listed: Vec<String> = std::fs::read_dir(fd_dir())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        for file in &held {
            assert!(listed.contains(&file.as_raw_fd().to_string()));
        }
        drop(held);
        assert!(soft_limit().unwrap() > 0);
    }
}
