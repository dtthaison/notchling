use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MAX_LINE: usize = 1 << 20;

const ERROR_TAIL: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Line(String),
    Oversize,
    Closed(Option<String>),
}

pub trait Killer: Send + Sync {
    fn kill(&self);
    fn group(&self) -> bool {
        false
    }
}

pub trait ToolProcess: Send {
    fn write_line(&mut self, line: &str) -> io::Result<()>;
    fn killer(&self) -> Arc<dyn Killer>;
    fn close_input(&mut self) {}
    fn pid(&self) -> Option<u32> {
        None
    }
}

pub struct Spawned {
    pub process: Box<dyn ToolProcess>,
    pub output: Receiver<Output>,
}

pub trait Spawner: Send + Sync {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String>;

    fn spawn_with_env(
        &self,
        program: &str,
        args: &[String],
        folder: &str,
        _env: &[(String, String)],
    ) -> Result<Spawned, String> {
        self.spawn(program, args, folder)
    }

    fn spawn_while(
        &self,
        program: &str,
        args: &[String],
        folder: &str,
        _wanted: &dyn Fn() -> bool,
    ) -> Result<Spawned, String> {
        self.spawn(program, args, folder)
    }
}

pub fn read_lines<R: Read>(mut reader: R, max: usize, mut emit: impl FnMut(Output)) {
    let mut line: Vec<u8> = Vec::new();
    let mut skipping = false;
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        let mut rest = &chunk[..n];
        while !rest.is_empty() {
            match rest.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    let head = &rest[..i];
                    rest = &rest[i + 1..];
                    if skipping {
                        skipping = false;
                    } else if line.len() + head.len() > max {
                        emit(Output::Oversize);
                    } else {
                        line.extend_from_slice(head);
                        emit(Output::Line(String::from_utf8_lossy(&line).into_owned()));
                    }
                    line.clear();
                }
                None => {
                    if !skipping {
                        if line.len() + rest.len() > max {
                            skipping = true;
                            line.clear();
                            emit(Output::Oversize);
                        } else {
                            line.extend_from_slice(rest);
                        }
                    }
                    rest = &[];
                }
            }
        }
    }
}

pub struct RealSpawner {
    home: PathBuf,
}

impl RealSpawner {
    pub fn new(home: &Path) -> RealSpawner {
        RealSpawner {
            home: home.to_path_buf(),
        }
    }
}

impl Spawner for RealSpawner {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        self.spawn_with_env(program, args, folder, &[])
    }

    fn spawn_with_env(
        &self,
        program: &str,
        args: &[String],
        folder: &str,
        env: &[(String, String)],
    ) -> Result<Spawned, String> {
        if let Some(why) = crate::tools::folder::gone(folder) {
            return Err(why);
        }
        let cwd = if folder.is_empty() {
            self.home.clone()
        } else {
            PathBuf::from(folder)
        };
        let path = [
            "/opt/homebrew/bin".to_string(),
            "/usr/local/bin".to_string(),
            self.home.join(".local/bin").to_string_lossy().into_owned(),
            std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
        ];
        let mut command = Command::new(program);
        notchling_platform::caller_env::drop_from(&mut command)
            .args(args)
            .current_dir(cwd)
            .env("PATH", path.join(":"))
            .env("NO_COLOR", "1")
            .envs(
                env.iter()
                    .filter(|(_, v)| !v.is_empty())
                    .map(|(k, v)| (k, v)),
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (key, _) in env.iter().filter(|(_, v)| v.is_empty()) {
            command.env_remove(key);
        }
        let group = cfg!(unix) && env.iter().any(|(key, _)| key == "HOME");
        #[cfg(unix)]
        if group {
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
        }
        let mut child = command.spawn().map_err(|e| e.to_string())?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("no standard output")?;
        let stderr = child.stderr.take().ok_or("no standard error")?;
        let tail = Arc::new(Mutex::new(String::new()));
        let tail_writer = tail.clone();
        let stderr_thread = std::thread::spawn(move || {
            let mut stderr = stderr;
            let mut buf = [0u8; 4096];
            while let Ok(n) = stderr.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                let mut tail = tail_writer.lock().unwrap_or_else(|e| e.into_inner());
                tail.push_str(&text);
                let extra = tail.chars().count().saturating_sub(ERROR_TAIL);
                if extra > 0 {
                    *tail = tail.chars().skip(extra).collect();
                }
            }
        });
        let child = Arc::new(Mutex::new(child));
        let (tx, rx) = channel();
        let waiter = child.clone();
        std::thread::spawn(move || {
            read_lines(stdout, MAX_LINE, |out| {
                let _ = tx.send(out);
            });
            let _ = stderr_thread.join();
            reap(&waiter);
            let last = tail
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .map(str::to_string);
            let _ = tx.send(Output::Closed(last));
        });
        Ok(Spawned {
            process: Box::new(RealProcess {
                stdin,
                child,
                group,
            }),
            output: rx,
        })
    }
}

fn reap(child: &Mutex<Child>) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        {
            let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return;
                }
                Ok(None) => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct RealProcess {
    stdin: Option<ChildStdin>,
    child: Arc<Mutex<Child>>,
    group: bool,
}

impl ToolProcess for RealProcess {
    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "closed"))?;
        let mut data = Vec::with_capacity(line.len() + 1);
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        stdin.write_all(&data)?;
        stdin.flush()
    }

    fn killer(&self) -> Arc<dyn Killer> {
        Arc::new(ChildKiller(self.child.clone(), self.group))
    }

    fn close_input(&mut self) {
        self.stdin = None;
    }

    fn pid(&self) -> Option<u32> {
        Some(self.child.lock().unwrap_or_else(|e| e.into_inner()).id())
    }
}

struct ChildKiller(Arc<Mutex<Child>>, bool);

#[cfg(unix)]
fn kill_group(leader: u32) {
    if let Ok(pgid) = libc::pid_t::try_from(leader) {
        if pgid > 0 {
            unsafe { libc::killpg(pgid, libc::SIGKILL) };
        }
    }
}

#[cfg(not(unix))]
fn kill_group(_leader: u32) {}

impl Killer for ChildKiller {
    fn kill(&self) {
        let mut child = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if self.1 {
            kill_group(child.id());
        }
        let _ = child.kill();
    }

    fn group(&self) -> bool {
        self.1 && cfg!(unix)
    }
}

impl Drop for RealProcess {
    fn drop(&mut self) {
        self.stdin = None;
        ChildKiller(self.child.clone(), self.group).kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(data: &[u8], max: usize) -> Vec<Output> {
        let mut out = Vec::new();
        read_lines(data, max, |o| out.push(o));
        out
    }

    fn line(s: &str) -> Output {
        Output::Line(s.to_string())
    }

    #[cfg(unix)]
    #[test]
    fn a_private_home_run_is_killed_with_its_whole_group() {
        let dir = std::env::temp_dir().join(format!("nl-acp-group-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spawner = RealSpawner::new(&dir);
        let pidfile = dir.join("grandchild");
        let script = format!("/bin/sleep 30 & echo $! > {}; wait", pidfile.display());
        let env = vec![("HOME".to_string(), dir.to_string_lossy().into_owned())];
        let spawned = spawner
            .spawn_with_env(
                "/bin/sh",
                &["-c".to_string(), script],
                &dir.to_string_lossy(),
                &env,
            )
            .unwrap();
        let begun = std::time::Instant::now();
        let mut grandchild: Option<libc::pid_t> = None;
        while grandchild.is_none() && begun.elapsed() < std::time::Duration::from_secs(5) {
            grandchild = std::fs::read_to_string(&pidfile)
                .ok()
                .and_then(|t| t.trim().parse().ok());
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let grandchild = grandchild.unwrap();
        spawned.process.killer().kill();
        let begun = std::time::Instant::now();
        let mut gone = false;
        while !gone && begun.elapsed() < std::time::Duration::from_secs(5) {
            gone = unsafe { libc::kill(grandchild, 0) } != 0;
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !gone {
            unsafe { libc::kill(grandchild, libc::SIGKILL) };
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(gone, "the grandchild outlived the kill");
    }

    #[test]
    fn it_cuts_lines_and_drops_the_unfinished_one() {
        assert_eq!(
            lines(b"a\n\nbb\ncc", 10),
            vec![line("a"), line(""), line("bb")]
        );
    }

    #[test]
    fn a_line_over_the_cap_is_dropped_whole_and_the_next_one_reads() {
        let mut data = vec![b'x'; 40];
        data.extend_from_slice(b"\nok\n");
        assert_eq!(lines(&data, 10), vec![Output::Oversize, line("ok")]);
        let mut at = vec![b'y'; 10];
        at.push(b'\n');
        assert_eq!(lines(&at, 10), vec![line(&"y".repeat(10))]);
    }

    #[test]
    fn a_line_over_one_mebibyte_does_not_buffer_the_rest() {
        let mut data = vec![b'x'; 3 << 20];
        data.extend_from_slice(b"\n{\"a\":1}\n");
        assert_eq!(
            lines(&data, MAX_LINE),
            vec![Output::Oversize, line("{\"a\":1}")]
        );
    }

    #[test]
    fn a_line_split_over_reads_joins_and_bad_utf8_is_replaced() {
        struct Dribble(Vec<Vec<u8>>);
        impl Read for Dribble {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.0.is_empty() {
                    return Ok(0);
                }
                let part = self.0.remove(0);
                buf[..part.len()].copy_from_slice(&part);
                Ok(part.len())
            }
        }
        let mut out = Vec::new();
        read_lines(
            Dribble(vec![b"he".to_vec(), b"llo\nb".to_vec(), vec![0xff, b'\n']]),
            100,
            |o| out.push(o),
        );
        assert_eq!(out, vec![line("hello"), line("b\u{fffd}")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_real_child_talks_over_pipes_and_its_end_is_reported() {
        let spawner = RealSpawner::new(&std::env::temp_dir());
        let args = vec![
            "-c".to_string(),
            "read x; echo \"got $x\"; echo oops >&2".to_string(),
        ];
        let mut spawned = spawner
            .spawn("/bin/sh", &args, &std::env::temp_dir().to_string_lossy())
            .unwrap();
        spawned.process.write_line("hi").unwrap();
        let got = spawned
            .output
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(got, line("got hi"));
        let end = spawned
            .output
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(end, Output::Closed(Some("oops".into())));
    }

    #[cfg(unix)]
    #[test]
    fn an_empty_value_removes_the_variable_from_the_child() {
        let spawner = RealSpawner::new(&std::env::temp_dir());
        let args = vec![
            "-c".to_string(),
            "echo \"${NO_COLOR-unset} ${NL_PROBE-unset}\"".to_string(),
        ];
        let env = vec![
            ("NO_COLOR".to_string(), String::new()),
            ("NL_PROBE".to_string(), "set".to_string()),
        ];
        let spawned = spawner
            .spawn_with_env(
                "/bin/sh",
                &args,
                &std::env::temp_dir().to_string_lossy(),
                &env,
            )
            .unwrap();
        let got = spawned
            .output
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(got, line("unset set"));
    }

    #[cfg(unix)]
    #[test]
    fn the_callers_session_is_not_passed_on_and_a_given_value_wins() {
        for name in ["CLAUDE_CODE_SESSION_ID", "CLAUDE_JOB_DIR", "CLAUDE_EFFORT"] {
            std::env::set_var(name, "of the caller");
        }
        let args = [
            "-c",
            "echo \"${CLAUDE_CODE_SESSION_ID-unset} ${CLAUDE_JOB_DIR-unset} ${CLAUDE_EFFORT-unset}\"",
        ]
        .map(String::from);
        let env = [("CLAUDE_EFFORT".to_string(), "high".to_string())];
        let folder = std::env::temp_dir();
        let spawned = RealSpawner::new(&folder)
            .spawn_with_env("/bin/sh", &args, &folder.to_string_lossy(), &env)
            .unwrap();
        let got = spawned
            .output
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert_eq!(got, line("unset unset high"));
    }

    #[cfg(unix)]
    #[test]
    fn killing_a_real_child_ends_it() {
        let spawner = RealSpawner::new(&std::env::temp_dir());
        let args = vec!["-c".to_string(), "exec sleep 30".to_string()];
        let spawned = spawner
            .spawn("/bin/sh", &args, &std::env::temp_dir().to_string_lossy())
            .unwrap();
        spawned.process.killer().kill();
        let end = spawned
            .output
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        assert!(matches!(end, Output::Closed(_)));
        assert!(spawner.spawn("/no/such/program", &[], "").is_err());
    }
}
