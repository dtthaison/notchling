use std::path::{Path, PathBuf};

#[cfg(unix)]
use super::procs::{all_pids, ident_of, kill_if_same, marked, ours, started_since, Ident};
use super::runner::UNMARKED;

pub struct Service {
    pub name: &'static str,
    pub why: &'static str,
}

pub const SERVICES: [Service; 1] = [Service {
    name: "com.apple.system.opendirectoryd.libinfo",
    why:
        "git, sh and Python ask it for the user's name; cargo, rustc and the linker need no service",
}];

const RULES: &str = include_str!("check_box.sb");
const MARK: &str = "mark";
const PASSES: usize = 50;

pub fn rules() -> String {
    let mut out = RULES.to_string();
    for service in &SERVICES {
        out.push_str(&format!(
            "(allow mach-lookup (global-name \"{}\"))\n",
            service.name
        ));
    }
    out
}

pub fn mark_of(root: &Path) -> PathBuf {
    root.join(MARK)
}

pub fn make_marks(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(mark_of(root))?;
    std::fs::create_dir_all(root.join(UNMARKED))
}

fn made_at(folder: &Path) -> Option<(u64, u64)> {
    let made = std::fs::symlink_metadata(folder).ok()?.created().ok()?;
    let since = made.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((since.as_secs(), u64::from(since.subsec_micros())))
}

#[cfg(unix)]
pub fn boxed_in(root: &Path) -> Vec<(u32, Ident)> {
    let Ok(root) = root.canonicalize() else {
        return Vec::new();
    };
    let (mark, unmarked) = (mark_of(&root), root.join(UNMARKED));
    let Some(since) = made_at(&mark) else {
        return Vec::new();
    };
    all_pids()
        .into_iter()
        .filter_map(|pid| ident_of(pid).map(|(ident, _)| (pid, ident)))
        .filter(|(_, ident)| ours(*ident) && started_since(ident.start, since))
        .filter(|(pid, _)| marked(*pid, &mark, &unmarked))
        .collect()
}

#[cfg(unix)]
pub fn end_boxed(root: &Path) -> usize {
    for pass in 0..PASSES {
        if pass > 0 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let left = boxed_in(root);
        if left.is_empty() {
            return 0;
        }
        for (pid, ident) in &left {
            kill_if_same(*pid, *ident);
        }
        if pass + 1 == PASSES {
            return left.len();
        }
    }
    0
}

#[cfg(not(unix))]
pub fn end_boxed(_root: &Path) -> usize {
    0
}

#[cfg(all(test, target_os = "macos"))]
#[path = "bot_box_tests.rs"]
mod bot_box_tests;
