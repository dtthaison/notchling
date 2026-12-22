use std::path::{Path, PathBuf};
use std::time::Duration;

use notchling_engine::app_update::stop::{started_of, term};
use notchling_engine::machines::runner::Runner;
use notchling_local_api::leftover::{leftover, Seen};
use notchling_locale as t;

pub const STOP_WAIT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    OtherUser { pid: u32 },
    Unnamed { pid: u32 },
    Program { pid: u32, program: PathBuf },
    Stuck { pid: u32 },
}

impl Holder {
    fn of(seen: &Seen, my_uid: u32) -> Holder {
        let pid = seen.pid;
        if seen.uid != my_uid {
            return Holder::OtherUser { pid };
        }
        match seen.program() {
            Some(program) => Holder::Program {
                pid,
                program: program.to_path_buf(),
            },
            None => Holder::Unnamed { pid },
        }
    }

    pub fn pid(&self) -> u32 {
        match self {
            Holder::OtherUser { pid }
            | Holder::Unnamed { pid }
            | Holder::Program { pid, .. }
            | Holder::Stuck { pid } => *pid,
        }
    }

    pub fn words(&self) -> String {
        match self {
            Holder::OtherUser { pid } => t::chat::daemon_held_other_user(&pid.to_string()),
            Holder::Unnamed { pid } => t::chat::daemon_held_unnamed(&pid.to_string()),
            Holder::Program { pid, program } => {
                t::chat::daemon_held_program(&program.display().to_string(), &pid.to_string())
            }
            Holder::Stuck { pid } => t::chat::daemon_held_stuck(&pid.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replaced {
    Nobody,
    Left(Holder),
    Stopped(u32),
    Stuck(Holder),
}

pub fn replace(
    look: &dyn Fn() -> Option<Seen>,
    runner: &dyn Runner,
    my_uid: u32,
    wait: Duration,
    may_signal: bool,
) -> Replaced {
    let Some(seen) = look() else {
        return Replaced::Nobody;
    };
    let left = || Replaced::Left(Holder::of(&seen, my_uid));
    if !may_signal || !leftover(&seen, my_uid) {
        return left();
    }
    let Some(started) = started_of(runner, seen.pid) else {
        return left();
    };
    if look().as_ref() != Some(&seen) {
        return left();
    }
    if started_of(runner, seen.pid).as_ref() != Some(&started) {
        return left();
    }
    match term(runner, seen.pid, wait) {
        Ok(()) => Replaced::Stopped(seen.pid),
        Err(_) => Replaced::Stuck(Holder::Stuck { pid: seen.pid }),
    }
}

pub fn replace_at(socket: &Path, may_signal: bool) -> Replaced {
    replace(
        &|| notchling_local_api::leftover::look(socket),
        &notchling_engine::machines::process::ProcessRunner,
        notchling_local_api::peer::current_uid(),
        STOP_WAIT,
        may_signal,
    )
}

#[cfg(test)]
#[path = "leftover_tests.rs"]
mod tests;
