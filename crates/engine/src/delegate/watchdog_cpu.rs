use std::collections::{HashMap, HashSet};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub pgid: u32,
    pub cpu: Duration,
}

pub fn tree_cpu(roots: &[u32], all: &[Proc]) -> Duration {
    let roots: HashSet<u32> = roots.iter().copied().filter(|pid| *pid > 1).collect();
    let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
    for p in all {
        children.entry(p.ppid).or_default().push(p);
    }
    let mut seen: HashSet<u32> = HashSet::new();
    let mut queue: Vec<&Proc> = all
        .iter()
        .filter(|p| roots.contains(&p.pid) || roots.contains(&p.pgid))
        .collect();
    let mut total = Duration::ZERO;
    while let Some(p) = queue.pop() {
        if !seen.insert(p.pid) {
            continue;
        }
        total += p.cpu;
        if let Some(kids) = children.get(&p.pid) {
            queue.extend(kids.iter().copied());
        }
    }
    total
}

pub struct TreeCpu;

impl super::Cpu for TreeCpu {
    fn used(&self, roots: &[u32]) -> Option<Duration> {
        let all = all_procs()?;
        Some(tree_cpu(roots, &all))
    }
}

#[cfg(target_os = "macos")]
#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

#[cfg(target_os = "macos")]
extern "C" {
    fn mach_timebase_info(info: *mut Timebase) -> libc::c_int;
}

#[cfg(target_os = "macos")]
fn all_procs() -> Option<Vec<Proc>> {
    let mut base = Timebase { numer: 0, denom: 0 };
    if unsafe { mach_timebase_info(&mut base) } != 0 || base.denom == 0 {
        return None;
    }
    let wanted = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    if wanted <= 0 {
        return None;
    }
    let mut pids = vec![0 as libc::c_int; wanted as usize * 2 + 16];
    let bytes = (pids.len() * std::mem::size_of::<libc::c_int>()) as libc::c_int;
    let got = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    if got <= 0 {
        return None;
    }
    pids.truncate(got as usize);
    let ticks = |t: u64| {
        let nanos = u128::from(t) * u128::from(base.numer) / u128::from(base.denom);
        Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
    };
    Some(
        pids.into_iter()
            .filter(|pid| *pid > 0)
            .filter_map(|pid| {
                let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
                let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
                let n = unsafe {
                    libc::proc_pidinfo(
                        pid,
                        libc::PROC_PIDTBSDINFO,
                        0,
                        (&mut info as *mut libc::proc_bsdinfo).cast(),
                        size,
                    )
                };
                if n != size {
                    return None;
                }
                let mut usage: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
                let ptr = &mut usage as *mut libc::rusage_info_v2 as *mut libc::rusage_info_t;
                let cpu = if unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, ptr) } == 0 {
                    ticks(usage.ri_user_time.saturating_add(usage.ri_system_time))
                } else {
                    Duration::ZERO
                };
                Some(Proc {
                    pid: pid as u32,
                    ppid: info.pbi_ppid,
                    pgid: info.pbi_pgid,
                    cpu,
                })
            })
            .collect(),
    )
}

#[cfg(target_os = "linux")]
pub fn stat_proc(pid: u32, stat: &str, hertz: u64) -> Option<Proc> {
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let number = |n: usize| fields.get(n)?.parse::<u64>().ok();
    let used = number(11)?.saturating_add(number(12)?);
    Some(Proc {
        pid,
        ppid: u32::try_from(number(1)?).ok()?,
        pgid: u32::try_from(number(2)?).ok()?,
        cpu: Duration::from_millis(used.saturating_mul(1000) / hertz.max(1)),
    })
}

#[cfg(target_os = "linux")]
fn all_procs() -> Option<Vec<Proc>> {
    let hertz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    let entries = std::fs::read_dir("/proc").ok()?;
    Some(
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
            .filter_map(|pid| {
                let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
                stat_proc(pid, &stat, hertz)
            })
            .collect(),
    )
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn all_procs() -> Option<Vec<Proc>> {
    None
}
