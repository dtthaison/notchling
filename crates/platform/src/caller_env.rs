use std::ffi::{OsStr, OsString};
use std::process::Command;

pub const SESSION_VARIABLES: [&str; 18] = [
    "AI_AGENT",
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_NOTES_DIR",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_STARTER_READS_FOLDER_SETTINGS",
    "CLAUDE_CODE_SUBAGENT_MODEL",
    "CLAUDE_EFFORT",
    "CLAUDE_JOB_DIR",
    "CLAUDE_PID",
    "CODEX_THREAD_ID",
    "NOTCHLING_AGENT_SESSION",
    "NOTCHLING_SESSION",
];

const CLAUDE_CODE_PREFIX: &str = "CLAUDE_CODE_";
pub const DEVELOPER_DIR: &str = "DEVELOPER_DIR";
pub const DEVELOPER_FOLDERS: [&str; 2] = [
    "/Applications/Xcode.app/Contents/Developer",
    "/Library/Developer/CommandLineTools",
];
const PLACES: [&str; 2] = ["TMPDIR", DEVELOPER_DIR];

pub fn is_session(name: impl AsRef<OsStr>) -> bool {
    SESSION_VARIABLES
        .iter()
        .any(|known| name.as_ref() == OsStr::new(known))
}

pub fn is_session_or_claude_code(name: &str) -> bool {
    name.starts_with(CLAUDE_CODE_PREFIX) || is_session(name)
}

pub fn drop_from(command: &mut Command) -> &mut Command {
    for name in SESSION_VARIABLES {
        command.env_remove(name);
    }
    command
}

pub fn pass_places(command: &mut Command) -> &mut Command {
    pass_places_of(command, |name| std::env::var_os(name))
}

fn pass_places_of(command: &mut Command, place: impl Fn(&str) -> Option<OsString>) -> &mut Command {
    let known = |value: OsString| {
        let chosen = value.to_str()?.trim_end_matches('/');
        let folder = DEVELOPER_FOLDERS.iter().find(|folder| **folder == chosen);
        folder.map(OsString::from)
    };
    command.envs(PLACES.iter().filter_map(|name| {
        let value = place(name)?;
        let value = if *name == DEVELOPER_DIR {
            known(value)
        } else {
            Some(value)
        };
        value.map(|value| (name, value))
    }))
}

pub fn drop_own() {
    for name in SESSION_VARIABLES {
        std::env::remove_var(name);
    }
}

#[cfg(test)]
#[path = "caller_env_tests.rs"]
mod tests;
