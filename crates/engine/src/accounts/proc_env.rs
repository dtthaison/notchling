#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn from_entries<'a>(mut entries: impl Iterator<Item = &'a [u8]>, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    entries
        .find_map(|entry| entry.strip_prefix(prefix.as_bytes()))
        .map(|value| String::from_utf8_lossy(value).into_owned())
}

pub fn others(ps: &str, own: u32) -> impl Iterator<Item = u32> + '_ {
    ps.lines()
        .filter_map(|line| line.trim().parse().ok())
        .filter(move |pid| *pid != own)
}

#[cfg(any(target_os = "macos", test))]
fn from_procargs(data: &[u8], name: &str) -> Option<String> {
    let count = i32::from_ne_bytes(data.get(..4)?.try_into().ok()?);
    let count = usize::try_from(count).ok()?;
    let rest = &data[4..];
    let rest = &rest[rest.iter().position(|b| *b == 0)?..];
    let rest = &rest[rest.iter().position(|b| *b != 0)?..];
    let mut parts = rest.split(|b| *b == 0);
    for _ in 0..count {
        parts.next()?;
    }
    from_entries(parts.take_while(|part| !part.is_empty()), name)
}

#[cfg(target_os = "macos")]
pub fn values(pids: impl Iterator<Item = u32>, name: &str) -> Vec<String> {
    let mut most: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
    // SAFETY: the name has two entries and the result is a c_int of the size passed.
    let known = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&mut most as *mut libc::c_int).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    let most = usize::try_from(most)
        .ok()
        .filter(|most| known && *most > 0)
        .unwrap_or(1024 * 1024);
    let mut buffer = vec![0u8; most];
    pids.filter_map(|pid| {
        let pid = libc::c_int::try_from(pid).ok().filter(|pid| *pid > 0)?;
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size = buffer.len();
        // SAFETY: the name has three entries and the kernel writes at most `size` bytes into `buffer`.
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buffer.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        } == 0;
        from_procargs(buffer.get(..size).filter(|_| read)?, name)
    })
    .collect()
}

#[cfg(target_os = "linux")]
pub fn values(pids: impl Iterator<Item = u32>, name: &str) -> Vec<String> {
    pids.filter_map(|pid| {
        let data = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
        from_entries(data.split(|b| *b == 0), name)
    })
    .collect()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn values(_pids: impl Iterator<Item = u32>, _name: &str) -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_is_read_after_the_arguments_and_never_from_them() {
        let mut data = 3i32.to_ne_bytes().to_vec();
        data.extend_from_slice(
            b"/bin/codex\0\0\0\0codex\0\0SEAT=/in/args\0PATH=/bin\0SEAT=/the/seat\0\0tail",
        );
        assert_eq!(from_procargs(&data, "SEAT").as_deref(), Some("/the/seat"));
        assert_eq!(from_procargs(&data, "PATH").as_deref(), Some("/bin"));
        assert_eq!(from_procargs(&data, "HOME"), None);
        assert_eq!(from_procargs(&data[..3], "SEAT"), None);
        let mut short = 9i32.to_ne_bytes().to_vec();
        short.extend_from_slice(b"/bin/codex\0codex\0SEAT=/x\0");
        assert_eq!(from_procargs(&short, "SEAT"), None);
    }

    #[test]
    fn the_asking_process_is_left_out_of_the_list() {
        let seen: Vec<u32> = others("    1\n  41\n 7 \nPID\n\n", 41).collect();
        assert_eq!(seen, [1, 7]);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_running_process_shows_the_variable_it_was_started_with() {
        let seat = format!("/nl/seat-{}", std::process::id());
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .env("NL_PROC_ENV_PROBE", &seat)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let seen = values([child.id(), 0].into_iter(), "NL_PROC_ENV_PROBE");
        let none = values([child.id()].into_iter(), "NL_PROC_ENV_ABSENT");
        let own = values([std::process::id()].into_iter(), "PATH");
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(seen, [seat]);
        assert!(none.is_empty());
        assert_eq!(own, std::env::var("PATH").into_iter().collect::<Vec<_>>());
    }
}
