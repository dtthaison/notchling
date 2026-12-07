use super::store::refresh::{AgyJob, AgyOutput, AgyRunner};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub const CAP: usize = 1 << 20;
const TICK: Duration = Duration::from_millis(25);
const JOIN: Duration = Duration::from_secs(2);

pub struct SystemAgy;

fn drain(mut source: impl Read + Send + 'static) -> Receiver<(Vec<u8>, bool)> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut over = false;
        let mut chunk = [0u8; 8192];
        while let Ok(n) = source.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let room = CAP.saturating_sub(kept.len());
            kept.extend_from_slice(&chunk[..n.min(room)]);
            over |= n > room;
        }
        let _ = tx.send((kept, over));
    });
    rx
}

fn kill_group(pgid: i32) {
    unsafe {
        libc::kill(-pgid, libc::SIGKILL);
    }
}

fn exited(info: &libc::siginfo_t) -> bool {
    #[cfg(target_os = "linux")]
    let pid = unsafe { info.si_pid() };
    #[cfg(not(target_os = "linux"))]
    let pid = info.si_pid;
    info.si_signo != 0 && pid != 0
}

fn finished(pid: i32) -> Option<bool> {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    (rc == 0).then_some(exited(&info))
}

impl AgyRunner for SystemAgy {
    fn run(&self, job: &AgyJob, cancel: &AtomicBool) -> AgyOutput {
        let spawned = Command::new(&job.program)
            .args(&job.args)
            .env_clear()
            .envs(job.env.iter().map(|(k, v)| (k, v)))
            .current_dir(&job.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn();
        let Ok(mut child) = spawned else {
            return AgyOutput::default().with_failed_start();
        };
        let pgid = child.id() as i32;
        let out = child.stdout.take().map(drain);
        let err = child.stderr.take().map(drain);
        let started = Instant::now();
        let mut output = AgyOutput::default();
        loop {
            match finished(pgid) {
                Some(true) => {
                    kill_group(pgid);
                    output.exit = child.wait().ok().and_then(|status| status.code());
                    break;
                }
                Some(false) => {}
                None => {
                    output.exit = child.wait().ok().and_then(|status| status.code());
                    break;
                }
            }
            if cancel.load(Ordering::SeqCst) {
                output.cancelled = true;
                kill_group(pgid);
                let _ = child.wait();
                break;
            }
            if started.elapsed() >= job.limit {
                output.timed_out = true;
                kill_group(pgid);
                let _ = child.wait();
                break;
            }
            std::thread::sleep(TICK);
        }
        if let Some((data, over)) = out.and_then(|rx| rx.recv_timeout(JOIN).ok()) {
            output.stdout = data;
            output.over_cap |= over;
        }
        if let Some((data, over)) = err.and_then(|rx| rx.recv_timeout(JOIN).ok()) {
            output.stderr = data;
            output.over_cap |= over;
        }
        output
    }
}

#[cfg(test)]
#[path = "refresh_run_tests.rs"]
mod tests;
