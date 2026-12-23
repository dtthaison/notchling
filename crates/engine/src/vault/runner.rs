use super::redact::Redactor;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

pub const COULD_NOT_RUN: i32 = 127;

pub fn command_for(args: &[String]) -> Option<Command> {
    match args {
        [] => None,
        [one] => {
            let mut c = Command::new("/bin/sh");
            c.arg("-c").arg(one);
            Some(c)
        }
        many => {
            let mut c = Command::new("/usr/bin/env");
            c.args(many);
            Some(c)
        }
    }
}

pub fn run(
    args: &[String],
    extra: &BTreeMap<String, String>,
    hide: &BTreeMap<String, String>,
    out: &mut (dyn Write + Send),
    err: &mut (dyn Write + Send),
) -> i32 {
    let Some(mut command) = command_for(args) else {
        let _ = writeln!(err, "No command to run.");
        return 2;
    };
    command
        .envs(extra)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            let _ = writeln!(err, "Couldn't run {}: {e}", args[0]);
            return COULD_NOT_RUN;
        }
    };
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        return COULD_NOT_RUN;
    };
    let verdict = Verdict::default();
    let status = std::thread::scope(|scope| {
        let verdict = &verdict;
        scope.spawn(move || pump(stdout, hide, out, verdict));
        scope.spawn(move || pump(stderr, hide, err, verdict));
        let status = child.wait();
        verdict.set(status.as_ref().is_ok_and(|status| !signalled(*status)));
        status
    });
    match status {
        Ok(status) => exit_code(status),
        Err(_) => COULD_NOT_RUN,
    }
}

const VERDICT_WAIT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Verdict {
    whole: Mutex<Option<bool>>,
    given: Condvar,
    #[cfg(test)]
    wakes: std::sync::atomic::AtomicUsize,
}

impl Verdict {
    pub(super) fn set(&self, whole: bool) {
        let mut held = self.whole.lock().unwrap_or_else(|e| e.into_inner());
        held.get_or_insert(whole);
        self.given.notify_all();
    }

    fn whole(&self) -> bool {
        let mut held = self.whole.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(whole) = *held {
                return whole;
            }
            held = self
                .given
                .wait_timeout(held, VERDICT_WAIT)
                .unwrap_or_else(|e| e.into_inner())
                .0;
            #[cfg(test)]
            self.wakes.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[cfg(test)]
    fn wakes(&self) -> usize {
        self.wakes.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;

pub(super) fn pump(
    from: impl Read,
    hide: &BTreeMap<String, String>,
    to: &mut (dyn Write + Send),
    verdict: &Verdict,
) {
    pump_marked(from, hide, to, (&AtomicBool::new(false), verdict));
}

pub(super) fn pump_marked(
    mut from: impl Read,
    hide: &BTreeMap<String, String>,
    to: &mut (dyn Write + Send),
    (cut, verdict): (&AtomicBool, &Verdict),
) {
    let mut redactor = Redactor::new(hide);
    let mut buf = vec![0u8; 64 * 1024];
    let mut writable = true;
    let ended = loop {
        let n = match from.read(&mut buf) {
            Ok(0) => break !cut.load(Ordering::SeqCst) && verdict.whole(),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break false,
        };
        let ready = redactor.feed(&buf[..n]);
        if writable && (to.write_all(&ready).is_err() || to.flush().is_err()) {
            writable = false;
        }
    };
    if writable {
        let rest = if ended {
            redactor.finish()
        } else {
            redactor.finish_closed()
        };
        let _ = to.write_all(&rest);
        let _ = to.flush();
    }
}

#[cfg(unix)]
pub(super) fn signalled(status: std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    status.signal().is_some()
}

#[cfg(not(unix))]
pub(super) fn signalled(_: std::process::ExitStatus) -> bool {
    false
}

#[cfg(unix)]
pub(super) fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(code), _) => code,
        (None, Some(signal)) => 128 + signal,
        (None, None) => COULD_NOT_RUN,
    }
}

#[cfg(not(unix))]
pub(super) fn exit_code(status: std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(COULD_NOT_RUN)
}
