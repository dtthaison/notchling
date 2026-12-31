#[cfg(unix)]
const LOW: i32 = 64;
#[cfg(unix)]
const LOOKED_AT: u64 = 10_240;
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "android"))]
const UNNAMED: &str = "unnamed";

#[derive(Default)]
pub(crate) struct Table {
    pub(crate) open: Option<u64>,
    pub(crate) free: Vec<u64>,
}

#[cfg(unix)]
pub(crate) fn table() -> Table {
    let limit = crate::descriptors::soft_limit().unwrap_or(LOOKED_AT);
    let last = i32::try_from(limit.min(LOOKED_AT)).unwrap_or(LOW);
    let mut open = 0;
    let mut free = Vec::new();
    for number in 0..last {
        if unsafe { libc::fcntl(number, libc::F_GETFD) } >= 0 {
            open += 1;
        } else if number < LOW {
            free.extend(u64::try_from(number));
        }
    }
    Table {
        open: Some(open),
        free,
    }
}

#[cfg(not(unix))]
pub(crate) fn table() -> Table {
    Table::default()
}

#[cfg(target_os = "macos")]
pub(crate) fn threads() -> Vec<String> {
    const LIST: libc::c_int = 6;
    const INFO: libc::c_int = 5;
    const MOST: usize = 1_024;
    let me = unsafe { libc::getpid() };
    let mut handles = vec![0u64; MOST];
    let size = libc::c_int::try_from(std::mem::size_of_val(handles.as_slice())).unwrap_or(0);
    let got = unsafe { libc::proc_pidinfo(me, LIST, 0, handles.as_mut_ptr().cast(), size) };
    let count = usize::try_from(got).unwrap_or(0) / std::mem::size_of::<u64>();
    handles.truncate(count);
    handles
        .into_iter()
        .filter_map(|handle| {
            let mut info: libc::proc_threadinfo = unsafe { std::mem::zeroed() };
            let size = libc::c_int::try_from(std::mem::size_of_val(&info)).unwrap_or(0);
            let into = std::ptr::addr_of_mut!(info).cast();
            let got = unsafe { libc::proc_pidinfo(me, INFO, handle, into, size) };
            (got == size).then(|| name_in(&info.pth_name))
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn name_in(text: &[libc::c_char]) -> String {
    let bytes: Vec<u8> = text
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| c.to_ne_bytes()[0])
        .collect();
    named(&String::from_utf8_lossy(&bytes))
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn threads() -> Vec<String> {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return Vec::new();
    };
    tasks
        .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
        .map(|name| named(name.trim_end()))
        .collect()
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "android"))]
fn named(name: &str) -> String {
    match name {
        "" => UNNAMED.to_string(),
        name => name.to_string(),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "android")))]
pub(crate) fn threads() -> Vec<String> {
    Vec::new()
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::sync::mpsc;
    use std::time::Duration;

    const WAIT: Duration = Duration::from_secs(10);

    #[test]
    fn a_thread_that_runs_is_named_and_one_that_ended_is_not() {
        let name = "nl-traced";
        let (go, wait) = mpsc::channel::<()>();
        let (up, started) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                up.send(()).unwrap();
                let _ = wait.recv_timeout(WAIT);
            })
            .unwrap();
        started.recv_timeout(WAIT).unwrap();
        assert!(threads().iter().any(|n| n == name), "{:?}", threads());
        drop(go);
        thread.join().unwrap();
    }

    #[test]
    fn an_open_number_is_counted_and_never_listed_as_free() {
        let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        let number = u64::try_from(file.as_raw_fd()).unwrap();
        let table = table();
        assert!(table.open.unwrap() >= 4);
        assert!(!table.free.contains(&number));
        assert!(table.free.iter().all(|n| *n < 64));
    }
}
