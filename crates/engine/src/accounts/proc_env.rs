#[derive(Debug, PartialEq, Eq)]
pub enum Seen {
    Value(String),
    Absent,
    Unread,
    Gone,
}

pub const PS_ARGS: [&str; 2] = ["-xo", "pid=,command="];

pub const READS_ENVIRONMENT: bool = cfg!(any(target_os = "macos", target_os = "linux"));

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub pid: u32,
    pub command: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvSeen {
    pub held: Vec<Holder>,
    pub unread: Vec<Holder>,
}

impl EnvSeen {
    pub fn values(self) -> Option<Vec<String>> {
        self.unread
            .is_empty()
            .then(|| self.held.into_iter().map(|held| held.value).collect())
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
fn from_entries<'a>(entries: impl Iterator<Item = &'a [u8]>, name: &str) -> Seen {
    let prefix = format!("{name}=");
    let mut any = false;
    for entry in entries {
        any = true;
        if let Some(value) = entry.strip_prefix(prefix.as_bytes()) {
            return Seen::Value(String::from_utf8_lossy(value).into_owned());
        }
    }
    if any {
        Seen::Absent
    } else {
        Seen::Unread
    }
}

const FIRST_WORDS: usize = 4;

fn names_codex(word: &str) -> bool {
    let lower = word.trim_matches(['"', '\'']).to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    let base = base.split('@').next().unwrap_or(base);
    let stem = [".js", ".mjs", ".cjs"]
        .iter()
        .find_map(|ext| base.strip_suffix(ext))
        .unwrap_or(base);
    stem == "codex" || stem.starts_with("codex-")
}

fn is_codex_path(word: &str) -> bool {
    let word = word.trim_matches(['"', '\'']);
    if !word.contains('/') || word.starts_with('@') {
        return false;
    }
    let lower = word.trim_matches(['"', '\'']).to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    let script = !base.contains('.')
        || [".js", ".mjs", ".cjs"]
            .iter()
            .any(|ext| base.ends_with(ext));
    names_codex(word)
        || lower.contains("codex.app/")
        || (script && lower.split('/').any(|part| part == "codex"))
}

pub(crate) fn names_codex_path(command: &str) -> bool {
    command
        .split_whitespace()
        .take(FIRST_WORDS)
        .any(is_codex_path)
}

pub(crate) fn runs_codex_package(command: &str) -> bool {
    let mut words = command.split_whitespace().skip_while(|word| {
        let base = word.rsplit('/').next().unwrap_or(word);
        base == "env" || word.starts_with('-') || word.contains('=')
    });
    let Some(prog) = words.next() else {
        return false;
    };
    let prog = prog.rsplit('/').next().unwrap_or(prog).to_ascii_lowercase();
    let verbs: &[&str] = match prog.as_str() {
        "npx" | "bunx" | "pnpx" => &[],
        "bun" => &["x"],
        "pnpm" | "yarn" => &["dlx", "exec"],
        "npm" => &["exec", "x"],
        _ => return false,
    };
    if !verbs.is_empty() && !words.next().is_some_and(|verb| verbs.contains(&verb)) {
        return false;
    }
    words
        .find(|word| !word.starts_with('-'))
        .is_some_and(names_codex)
}

pub fn maybe_codex(command: &str) -> bool {
    command.split_whitespace().take(2).any(|word| {
        let base = word.rsplit('/').next().unwrap_or(word).to_lowercase();
        base == "node" || base.starts_with("codex")
    }) || names_codex_path(command)
        || runs_codex_package(command)
}

pub fn could_be_codex(command: &str) -> bool {
    maybe_codex(command) || crate::accounts::codex::store::delegate::is_codex_command(command)
}

pub fn scan(ps: &str, own: u32, mut read: impl FnMut(u32) -> Seen) -> Option<EnvSeen> {
    let mut seen = EnvSeen::default();
    let mut listed = false;
    for line in ps.lines() {
        let line = line.trim();
        let (pid, command) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        if pid == own {
            listed = true;
            continue;
        }
        let holder = |value: String| Holder {
            pid,
            command: command.trim().to_string(),
            value,
        };
        let first = read(pid);
        let found = if first == Seen::Unread && could_be_codex(command) {
            read(pid)
        } else {
            first
        };
        match found {
            Seen::Value(value) => seen.held.push(holder(value)),
            Seen::Unread if could_be_codex(command) => seen.unread.push(holder(String::new())),
            Seen::Absent | Seen::Unread | Seen::Gone => {}
        }
    }
    listed.then_some(seen)
}

#[cfg(any(target_os = "macos", test))]
fn is_env_entry(entry: &[u8]) -> bool {
    entry.iter().position(|b| *b == b'=').is_some_and(|i| i > 0)
}

#[cfg(any(target_os = "macos", test))]
fn from_procargs(data: &[u8], name: &str) -> Seen {
    let Some((exec_path, skipped, envp)) = parse_procargs(data) else {
        return Seen::Unread;
    };
    let found = from_entries(envp.into_iter(), name);
    if matches!(found, Seen::Value(_) | Seen::Unread) {
        return found;
    }
    let prefix = format!("{name}=");
    let needle = prefix.as_bytes();
    let swallowed = skipped.iter().any(|arg| arg.starts_with(needle));
    let zero_filled = skipped
        .windows(2)
        .any(|pair| pair[0].is_empty() && pair[1].is_empty());
    let shifted_to_env = !exec_path.contains(&b'=') && is_env_entry(skipped[0]);
    if swallowed || zero_filled || shifted_to_env {
        Seen::Unread
    } else {
        Seen::Absent
    }
}

#[cfg(any(target_os = "macos", test))]
type ParsedProcargs<'a> = (&'a [u8], Vec<&'a [u8]>, Vec<&'a [u8]>);

#[cfg(any(target_os = "macos", test))]
fn parse_procargs(data: &[u8]) -> Option<ParsedProcargs<'_>> {
    let count = i32::from_ne_bytes(data.get(..4)?.try_into().ok()?);
    let count = usize::try_from(count)
        .ok()
        .filter(|count| *count > 0 && *count <= data.len())?;
    let rest = &data[4..];
    let exec_end = rest.iter().position(|b| *b == 0).filter(|end| *end > 0)?;
    let exec_path = &rest[..exec_end];
    let rest = &rest[exec_end..];
    let rest = &rest[rest.iter().position(|b| *b != 0)?..];
    let mut parts = rest.split(|b| *b == 0);
    let mut skipped = Vec::with_capacity(count);
    for _ in 0..count {
        skipped.push(parts.next()?);
    }
    let mut envp = Vec::new();
    let mut terminated = false;
    for part in parts {
        if part.is_empty() {
            terminated = true;
            break;
        }
        if !is_env_entry(part) {
            return None;
        }
        envp.push(part);
    }
    if !terminated || envp.is_empty() {
        return None;
    }
    Some((exec_path, skipped, envp))
}

pub struct Reader {
    #[cfg(target_os = "macos")]
    buffer: Vec<u8>,
}

impl Default for Reader {
    fn default() -> Reader {
        Reader::new()
    }
}

#[cfg(target_os = "macos")]
impl Reader {
    pub fn new() -> Reader {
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
        Reader {
            buffer: vec![0u8; most],
        }
    }

    pub fn read(&mut self, pid: u32, name: &str) -> Seen {
        let Some(pid) = libc::c_int::try_from(pid).ok().filter(|pid| *pid > 0) else {
            return Seen::Unread;
        };
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size = self.buffer.len();
        // SAFETY: the name has three entries and the kernel writes at most `size` bytes into the buffer.
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                self.buffer.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        } == 0;
        match self.buffer.get(..size).filter(|_| read) {
            Some(data) => from_procargs(data, name),
            None if gone(pid.unsigned_abs()) => Seen::Gone,
            None => Seen::Unread,
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn gone(pid: u32) -> bool {
    let Some(pid) = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 0) else {
        return false;
    };
    // SAFETY: signal 0 only checks that the process exists; nothing is sent.
    let missing = unsafe { libc::kill(pid, 0) } != 0;
    missing && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

#[cfg(target_os = "linux")]
impl Reader {
    pub fn new() -> Reader {
        Reader {}
    }

    pub fn read(&mut self, pid: u32, name: &str) -> Seen {
        match std::fs::read(format!("/proc/{pid}/environ")) {
            Ok(data) => from_entries(data.split(|b| *b == 0).filter(|e| !e.is_empty()), name),
            Err(_) if gone(pid) => Seen::Gone,
            Err(_) => Seen::Unread,
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl Reader {
    pub fn new() -> Reader {
        Reader {}
    }

    pub fn read(&mut self, _pid: u32, _name: &str) -> Seen {
        Seen::Unread
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Seen {
        Seen::Value(text.to_string())
    }

    #[test]
    fn the_variable_is_read_after_the_arguments_and_never_from_them() {
        let mut data = 3i32.to_ne_bytes().to_vec();
        data.extend_from_slice(
            b"/bin/codex\0\0\0\0codex\0\0SEAT=/in/args\0PATH=/bin\0SEAT=/the/seat\0\0tail",
        );
        assert_eq!(from_procargs(&data, "SEAT"), value("/the/seat"));
        assert_eq!(from_procargs(&data, "PATH"), value("/bin"));
        assert_eq!(from_procargs(&data, "HOME"), Seen::Absent);
        assert_eq!(from_procargs(&data[..3], "SEAT"), Seen::Unread);
        let mut short = 9i32.to_ne_bytes().to_vec();
        short.extend_from_slice(b"/bin/codex\0codex\0SEAT=/x\0");
        assert_eq!(from_procargs(&short, "SEAT"), Seen::Unread);
    }

    #[test]
    fn a_process_that_shows_no_environment_at_all_is_unread_not_free() {
        let mut hidden = 2i32.to_ne_bytes().to_vec();
        hidden.extend_from_slice(b"/bin/sh\0\0\0sh\0/usr/local/bin/codex\0\0\0\0");
        assert_eq!(from_procargs(&hidden, "SEAT"), Seen::Unread);
        assert_eq!(from_entries(std::iter::empty(), "SEAT"), Seen::Unread);
    }

    #[test]
    fn clobbered_or_empty_arguments_never_hide_an_environment_entry_as_absent() {
        let build = |argc: i32, payload: &[u8]| {
            let mut out = argc.to_ne_bytes().to_vec();
            out.extend_from_slice(payload);
            out
        };
        let clobbered = build(
            3,
            b"/opt/homebrew/bin/node\0mcp-worker         \0CODEX_HOME=/seat\0PATH=/usr/bin\0USER=me\0\0",
        );
        assert_eq!(from_procargs(&clobbered, "CODEX_HOME"), Seen::Unread);
        assert_eq!(from_procargs(&clobbered, "USER"), value("me"));

        let zero_filled = build(
            4,
            b"/opt/homebrew/bin/node\0mcp\0\0\0CODEX_HOME=/seat\0PATH=/usr/bin\0\0",
        );
        assert_eq!(from_procargs(&zero_filled, "CODEX_HOME"), Seen::Unread);
        assert_eq!(from_procargs(&zero_filled, "OTHER"), Seen::Unread);

        let empty_arg0 = build(
            2,
            b"/bin/codex\0\0exec\0CODEX_HOME=/seat\0PATH=/usr/bin\0\0",
        );
        assert_eq!(from_procargs(&empty_arg0, "CODEX_HOME"), Seen::Unread);

        let one_empty = build(1, b"/bin/codex\0\0CODEX_HOME=/s\0PATH=/b\0\0");
        assert_eq!(from_procargs(&one_empty, "CODEX_HOME"), Seen::Unread);
        assert_eq!(from_procargs(&one_empty, "OTHER"), Seen::Unread);

        let overshot = build(
            5,
            b"/bin/codex\0merged\0CODEX_HOME=/seat\0PATH=/bin\0\0executable_path=/bin/codex\0pfz=1\0\0",
        );
        assert_eq!(from_procargs(&overshot, "CODEX_HOME"), Seen::Unread);

        let zero_argc = build(0, b"/bin/codex\0codex\0CODEX_HOME=/seat\0PATH=/bin\0\0");
        assert_eq!(from_procargs(&zero_argc, "CODEX_HOME"), Seen::Unread);

        let huge_argc = build(i32::MAX, b"/bin/codex\0codex\0PATH=/bin\0\0");
        assert_eq!(from_procargs(&huge_argc, "PATH"), Seen::Unread);
    }

    fn values(seen: Option<EnvSeen>) -> Option<Vec<String>> {
        seen.and_then(EnvSeen::values)
    }

    #[test]
    fn an_unread_process_that_could_be_codex_leaves_the_answer_unknown() {
        let ps = "    1 /sbin/launchd\n  41 /opt/notchling daemon\n 7 /usr/local/bin/codex exec x\nPID COMMAND\n\n 9 /bin/zsh -l\n";
        let read = |pid: u32| match pid {
            1 => Seen::Unread,
            7 => value("/seat"),
            9 => Seen::Absent,
            other => panic!("{other} is not to be read"),
        };
        assert_eq!(values(scan(ps, 41, read)), Some(vec!["/seat".to_string()]));
        let unread = |_: u32| Seen::Unread;
        assert_eq!(
            values(scan(ps, 41, unread)),
            None,
            "codex itself can't be read"
        );
        let with = |line: &str| {
            values(scan(
                &format!(" 41 /opt/notchling daemon\n{line}\n"),
                41,
                unread,
            ))
        };
        assert_eq!(
            with(" 3 /bin/sh /usr/local/bin/codex exec"),
            None,
            "a script named codex under a system shell"
        );
        assert_eq!(with(" 3 /opt/homebrew/bin/node x.js"), None);
        assert_eq!(with(" 3 node /lib/codex.js"), None);
        assert_eq!(
            with(" 3 /Applications/Codex.app/Contents/MacOS/Codex"),
            None
        );
        assert_eq!(
            with(" 3 /usr/bin/tail -f /logs/codex.log\n 4 /bin/sleep 5"),
            Some(vec![]),
            "an unread process that isn't codex closes nothing"
        );
        assert_eq!(
            values(scan(" 41 /usr/local/bin/codex\n", 41, unread)),
            Some(vec![])
        );
        assert_eq!(
            scan(" 9 /bin/zsh -l\n", 41, |_| Seen::Absent),
            None,
            "a list without the asking process is not the whole list"
        );
        assert_eq!(scan("", 41, unread), None);
    }

    #[test]
    fn every_command_the_seat_check_counts_as_codex_is_read_twice_and_keeps_the_seat_closed() {
        for line in [
            "nodejs /usr/lib/x/codex.js",
            "bash -c 'codex exec'",
            "/usr/bin/env A=1 codex exec",
            "/opt/homebrew/bin/bun x codex exec",
            "nodejs --require /hook.js /usr/lib/codex/bin/run.js",
        ] {
            let mut reads = 0;
            let seen = scan(
                &format!(" 41 /opt/notchling daemon\n 3 {line}\n"),
                41,
                |pid| {
                    assert_eq!(pid, 3);
                    reads += 1;
                    Seen::Unread
                },
            );
            assert_eq!(reads, 2, "{line} is read once more");
            assert_eq!(values(seen), None, "{line} keeps the seat closed");
        }
    }

    #[test]
    fn package_runners_and_codex_paths_in_the_first_words_count_as_codex() {
        use crate::accounts::codex::store::delegate::is_codex_command;
        for command in [
            "bun x codex exec",
            "/opt/homebrew/bin/bunx codex",
            "bunx @openai/codex@latest exec",
            "npx codex exec",
            "npx -y @openai/codex exec",
            "pnpm dlx codex",
            "pnpm dlx @openai/codex@0.9 exec",
            "npm exec codex",
            "npm exec -- @openai/codex exec",
            "npm x codex",
            "yarn dlx @openai/codex",
            "env NODE_OPTIONS=x npx codex",
            "/usr/bin/time -p /opt/codex/bin/codex exec",
            "nice -n 5 /usr/local/bin/codex-aarch64-apple-darwin exec",
            "/usr/bin/caffeinate -i /usr/lib/node_modules/@openai/codex/bin/codex.js",
            "deno run /srv/codex/main.js",
        ] {
            assert!(maybe_codex(command), "{command}");
            assert!(is_codex_command(command), "{command}");
            assert!(could_be_codex(command), "{command}");
        }
        for command in [
            "npx prettier codex",
            "npm install codex",
            "pnpm add @openai/codex",
            "bun run codex",
            "/usr/bin/tail -f /logs/codex.log",
            "/usr/bin/tail -f /logs/codex/out.log",
            "/bin/sleep 5",
            "git log codex",
            "/usr/bin/vim a b c /opt/codex/bin/codex",
        ] {
            assert!(!maybe_codex(command), "{command}");
            assert!(!is_codex_command(command), "{command}");
            assert!(!could_be_codex(command), "{command}");
        }
    }

    #[test]
    fn a_process_that_exits_mid_scan_is_skipped_and_an_unread_one_is_read_once_more() {
        let ps = " 41 /opt/notchling daemon\n 7 /usr/local/bin/codex exec x\n 8 node /lib/codex.js\n 9 /opt/homebrew/bin/node mcp\n 10 /bin/sleep 9\n";
        let mut reads: Vec<u32> = Vec::new();
        let seen = scan(ps, 41, |pid| {
            let again = reads.contains(&pid);
            reads.push(pid);
            match (pid, again) {
                (7, _) => Seen::Gone,
                (8, false) => Seen::Unread,
                (8, true) => value("/seat-8"),
                (9, _) => Seen::Unread,
                (10, _) => Seen::Unread,
                (other, _) => panic!("{other} is not to be read"),
            }
        })
        .unwrap();
        assert_eq!(
            reads,
            [7, 8, 8, 9, 9, 10],
            "only an unread codex is read twice"
        );
        assert_eq!(
            seen.held,
            [Holder {
                pid: 8,
                command: "node /lib/codex.js".into(),
                value: "/seat-8".into()
            }]
        );
        assert_eq!(
            seen.unread,
            [Holder {
                pid: 9,
                command: "/opt/homebrew/bin/node mcp".into(),
                value: String::new()
            }],
            "the process that vanished closes nothing; the one still unread is named"
        );
        assert_eq!(seen.clone().values(), None);
        let gone = scan(" 41 x\n 7 codex exec\n", 41, |_| Seen::Gone);
        assert_eq!(values(gone), Some(vec![]));
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    #[test]
    fn other_systems_say_they_cannot_read_an_environment() {
        use crate::accounts::procs::{Procs, SystemProcs};
        const { assert!(!READS_ENVIRONMENT) };
        assert_eq!(Reader::new().read(std::process::id(), "PATH"), Seen::Unread);
        let procs = SystemProcs {
            home: std::env::temp_dir(),
        };
        assert_eq!(procs.env_seen("CODEX_HOME"), None);
        assert_eq!(procs.env_values("CODEX_HOME"), None);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_process_that_has_exited_reads_as_gone() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("0")
            .stdin(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let _ = child.wait();
        let mut reader = Reader::new();
        const { assert!(READS_ENVIRONMENT) };
        assert_eq!(reader.read(pid, "PATH"), Seen::Gone);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn the_real_list_shows_the_asking_process_and_its_child() {
        use crate::accounts::procs::{Procs, SystemProcs};
        let seat = format!("/nl/listed-{}", std::process::id());
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .env("NL_PROC_ENV_LISTED", &seat)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let procs = SystemProcs {
            home: std::env::temp_dir(),
        };
        let ps = procs.capture("/bin/ps", &PS_ARGS, std::time::Duration::from_secs(10));
        let mut reader = Reader::new();
        let pid = child.id();
        let seen = ps.map(|ps| {
            values(scan(&ps, std::process::id(), |other| {
                if other == pid {
                    reader.read(other, "NL_PROC_ENV_LISTED")
                } else {
                    Seen::Absent
                }
            }))
        });
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(seen, Some(Some(vec![seat])));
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
        let mut system = std::process::Command::new("/bin/sleep")
            .arg("20")
            .env("NL_PROC_ENV_PROBE", &seat)
            .stdin(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let mut reader = Reader::new();
        let seen = reader.read(child.id(), "NL_PROC_ENV_PROBE");
        let none = reader.read(child.id(), "NL_PROC_ENV_ABSENT");
        let hidden = reader.read(system.id(), "NL_PROC_ENV_PROBE");
        let own = reader.read(std::process::id(), "PATH");
        let gone = reader.read(0, "PATH");
        let _ = child.kill();
        let _ = child.wait();
        let _ = system.kill();
        let _ = system.wait();
        assert_eq!(seen, value(&seat));
        assert_eq!(none, Seen::Absent);
        assert!(
            hidden == value(&seat) || hidden == Seen::Unread,
            "a process started with the variable never reads as lacking it: {hidden:?}"
        );
        assert_eq!(own, std::env::var("PATH").map_or(Seen::Absent, Seen::Value));
        assert_eq!(gone, Seen::Unread);
    }
}
