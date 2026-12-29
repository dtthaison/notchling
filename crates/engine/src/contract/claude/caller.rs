use crate::contract::caller::is_safe_id;
use crate::sessions::fresh::{session_matches_process, Process};
use crate::sessions::jobs::parse_object;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const VARIABLE: &str = crate::contract::caller::CLAUDE;
pub const CONFIG_DIR_VAR: &str = "CLAUDE_CONFIG_DIR";
const NAME: &str = "claude";

pub fn install_folders(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".local").join("share").join("claude"),
        home.join(".claude").join("local"),
        PathBuf::from("/opt/homebrew/Caskroom/claude-code"),
        PathBuf::from("/usr/local/Caskroom/claude-code"),
    ]
}

pub fn is_program(
    name: Option<&str>,
    exe: Option<&Path>,
    home: &Path,
    resolve: &dyn Fn(&Path) -> Option<PathBuf>,
) -> bool {
    if name == Some(NAME) {
        return true;
    }
    let Some(exe) = exe.and_then(resolve) else {
        return false;
    };
    install_folders(home)
        .iter()
        .filter_map(|f| resolve(f))
        .any(|f| exe.starts_with(&f))
}

pub fn session_id_in(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .and_then(|data| parse_object(&data))
        .and_then(|s| {
            s.get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .filter(|id| !id.is_empty())
}

fn session_in_file(path: &Path, process: Process) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    let obj = parse_object(&data)?;
    if !session_matches_process(&obj, process) {
        return None;
    }
    obj.get("sessionId")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

pub fn session_in_lanes(lanes: &[PathBuf], pid: u32, process: Process) -> Option<String> {
    lanes.iter().find_map(|lane| {
        session_in_file(&lane.join("sessions").join(format!("{pid}.json")), process)
    })
}

pub fn session_exists(lanes: &[PathBuf], id: &str) -> bool {
    if !is_safe_id(id) {
        return false;
    }
    for lane in lanes {
        if let Ok(entries) = std::fs::read_dir(lane.join("sessions")) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "json")
                    && session_id_in(&path).as_deref() == Some(id)
                {
                    return true;
                }
            }
        }
    }
    let wanted = format!("{id}.jsonl");
    for lane in lanes {
        if let Ok(entries) = std::fs::read_dir(lane.join("projects")) {
            for entry in entries.flatten() {
                if entry.path().join(&wanted).is_file() {
                    return true;
                }
            }
        }
    }
    false
}
