use crate::clients::app_footprint::{memory_of, Memory};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub rss_bytes: u64,
    pub elapsed_secs: u64,
    pub command: String,
}

pub trait Probe: Send + Sync {
    fn processes(&self) -> Vec<Proc>;
    fn memory(&self, pid: u32) -> Option<Memory>;
    fn exe_bytes(&self, pid: u32) -> Option<u64>;
    fn own_cpu_secs(&self) -> Option<f64>;
    fn own_heap(&self) -> Option<notchling_platform::heap::Usage>;
}

pub fn parse_etime(text: &str) -> Option<u64> {
    let (days, clock) = match text.split_once('-') {
        Some((d, rest)) => (d.parse::<u64>().ok()?, rest),
        None => (0, text),
    };
    let mut secs = 0u64;
    let parts: Vec<&str> = clock.split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    for part in &parts {
        secs = secs * 60 + part.parse::<u64>().ok()?;
    }
    Some(days * 86_400 + secs)
}

pub fn parse_ps(text: &str) -> Vec<Proc> {
    text.lines().filter_map(parse_line).collect()
}

fn parse_line(line: &str) -> Option<Proc> {
    let mut rest = line.trim_start();
    let mut field = || {
        let end = rest.find(char::is_whitespace)?;
        let (word, tail) = rest.split_at(end);
        rest = tail.trim_start();
        Some(word)
    };
    let pid = field()?.parse().ok()?;
    let rss_kb: u64 = field()?.parse().ok()?;
    let elapsed_secs = parse_etime(field()?)?;
    let command = rest.trim_end();
    (!command.is_empty()).then(|| Proc {
        pid,
        rss_bytes: rss_kb * 1024,
        elapsed_secs,
        command: command.to_string(),
    })
}

pub fn helper_name(command: &str) -> Option<String> {
    let mut words = command.split_whitespace();
    let exe = words.next()?.rsplit('/').next()?;
    match (exe, words.next()) {
        ("notchling-embed", _) => Some("embed".to_owned()),
        ("notchling-ptyhost", _) => Some("ptyhost".to_owned()),
        ("notchling-agent", _) => Some("agent".to_owned()),
        ("notchling", Some("agent")) => Some("agent".to_owned()),
        ("notchling", Some(sub)) if sub.ends_with("-sidecar") => Some(sub.to_owned()),
        _ => None,
    }
}

pub struct System;

impl Probe for System {
    fn processes(&self) -> Vec<Proc> {
        let out = std::process::Command::new("ps")
            .args(["-axo", "pid=,rss=,etime=,command="])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output();
        match out {
            Ok(out) if out.status.success() => parse_ps(&String::from_utf8_lossy(&out.stdout)),
            _ => Vec::new(),
        }
    }

    fn memory(&self, pid: u32) -> Option<Memory> {
        memory_of(pid)
    }

    fn exe_bytes(&self, pid: u32) -> Option<u64> {
        let path = if pid == std::process::id() {
            std::env::current_exe().ok()
        } else {
            exe_path(pid)
        }?;
        std::fs::metadata(path).ok().map(|m| m.len())
    }

    #[cfg(unix)]
    fn own_cpu_secs(&self) -> Option<f64> {
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        let rc = unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) };
        let secs = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
        (rc == 0).then(|| secs(usage.ru_utime) + secs(usage.ru_stime))
    }

    #[cfg(not(unix))]
    fn own_cpu_secs(&self) -> Option<f64> {
        None
    }

    fn own_heap(&self) -> Option<notchling_platform::heap::Usage> {
        notchling_platform::heap::usage()
    }
}

#[cfg(target_os = "macos")]
fn exe_path(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let pid = libc::c_int::try_from(pid).ok()?;
    let mut buf = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    let len = usize::try_from(n).ok().filter(|n| *n > 0)?;
    buf.truncate(len);
    Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

#[cfg(target_os = "linux")]
fn exe_path(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn exe_path(_pid: u32) -> Option<PathBuf> {
    None
}
