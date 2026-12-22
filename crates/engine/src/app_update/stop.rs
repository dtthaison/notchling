use crate::machines::runner::{Call, Runner};
use std::time::{Duration, Instant};

pub const KILL: &str = "/bin/kill";
const PS: &str = "/bin/ps";
pub const RUN_SECS: u64 = 120;
const POLL: Duration = Duration::from_millis(200);

pub fn kill_argv(signal: &str, pid: u32) -> Vec<String> {
    vec![KILL.to_string(), signal.to_string(), pid.to_string()]
}

pub fn started_argv(pid: u32) -> Vec<String> {
    let pid = pid.to_string();
    [PS, "-o", "lstart=", "-p", pid.as_str()]
        .map(str::to_string)
        .to_vec()
}

pub fn started_of(runner: &dyn Runner, pid: u32) -> Option<String> {
    let done = runner.run(&Call::secs(started_argv(pid), RUN_SECS));
    let text = done.out.trim();
    (done.code == 0 && !text.is_empty()).then(|| text.to_string())
}

fn alive(runner: &dyn Runner, pid: u32) -> bool {
    let probe = runner.run(&Call::secs(kill_argv("-0", pid), RUN_SECS));
    probe.code == 0
}

pub fn term(runner: &dyn Runner, pid: u32, wait: Duration) -> Result<(), String> {
    let sent = runner.run(&Call::secs(kill_argv("-TERM", pid), RUN_SECS));
    if sent.code != 0 {
        if alive(runner, pid) {
            return Err(format!("process {pid} couldn't be stopped"));
        }
        return Ok(());
    }
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if !alive(runner, pid) {
            return Ok(());
        }
        std::thread::sleep(POLL);
    }
    Err(format!("process {pid} did not stop"))
}
