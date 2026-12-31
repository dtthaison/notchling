use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use notchling_engine::bridge::net::crypto::{sha256_hex, uuid_v4};
use serde::{Deserialize, Serialize};

use super::pids::Pids;
#[cfg(unix)]
use super::procs::{ident_of, kill_if_same, marked, ours, started_since, Ident};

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
const MARKS_FILE: &str = "marks.json";
const NAME_CHARS: usize = 24;
const PASSES: usize = 50;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkNames {
    pub read: String,
    pub refused: String,
}

impl MarkNames {
    pub fn random() -> MarkNames {
        MarkNames {
            read: random_name(),
            refused: random_name(),
        }
    }

    pub fn make_in(&self, folder: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(folder.join(&self.read))?;
        std::fs::create_dir_all(folder.join(&self.refused))
    }

    fn plain(&self) -> bool {
        let plain =
            |name: &str| name.len() == NAME_CHARS && name.bytes().all(|b| b.is_ascii_hexdigit());
        plain(&self.read) && plain(&self.refused) && self.read != self.refused
    }
}

fn random_name() -> String {
    let own = uuid_v4()
        .unwrap_or_else(|_| format!("{}-{:?}", std::process::id(), std::time::Instant::now()));
    sha256_hex(own.as_bytes())
        .chars()
        .take(NAME_CHARS)
        .collect()
}

pub fn mark_names() -> &'static MarkNames {
    static NAMES: OnceLock<MarkNames> = OnceLock::new();
    NAMES.get_or_init(MarkNames::random)
}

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
    root.join(&mark_names().read)
}

fn marks_in(root: &Path) -> Vec<MarkNames> {
    let mut all: Vec<MarkNames> = std::fs::read(root.join(MARKS_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    all.retain(MarkNames::plain);
    all
}

fn keep_marks(root: &Path, all: &[MarkNames]) -> std::io::Result<()> {
    let text = serde_json::to_vec(all)?;
    notchling_platform::files::write_private_no_follow(&root.join(MARKS_FILE), &text)
        .map_err(std::io::Error::other)
}

pub fn make_marks(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    let (own, mut all) = (mark_names(), marks_in(root));
    if !all.contains(own) {
        all.push(own.clone());
        keep_marks(root, &all)?;
    }
    own.make_in(root)
}

#[cfg(unix)]
fn forget_earlier_marks(root: &Path) {
    let (own, all) = (mark_names(), marks_in(root));
    let (now, earlier): (Vec<_>, Vec<_>) = all.into_iter().partition(|names| names == own);
    if earlier.is_empty() || keep_marks(root, &now).is_err() {
        return;
    }
    for names in earlier {
        for name in [names.read, names.refused] {
            let _ = std::fs::remove_dir(root.join(name));
        }
    }
}

fn made_at(folder: &Path) -> Option<(u64, u64)> {
    let made = std::fs::symlink_metadata(folder).ok()?.created().ok()?;
    let since = made.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((since.as_secs(), u64::from(since.subsec_micros())))
}

#[cfg(unix)]
pub fn boxed_in(root: &Path, pids: &Pids) -> Vec<(u32, Ident)> {
    let Ok(root) = root.canonicalize() else {
        return Vec::new();
    };
    let marks: Vec<_> = marks_in(&root)
        .into_iter()
        .filter_map(|names| {
            let (read, refused) = (root.join(names.read), root.join(names.refused));
            made_at(&read).map(|since| (read, refused, since))
        })
        .collect();
    if marks.is_empty() {
        return Vec::new();
    }
    pids.list()
        .into_iter()
        .filter_map(|pid| ident_of(pid).map(|(ident, _)| (pid, ident)))
        .filter(|(pid, ident)| {
            ours(*ident)
                && marks.iter().any(|(read, refused, since)| {
                    started_since(ident.start, *since) && marked(*pid, read, refused)
                })
        })
        .collect()
}

#[cfg(unix)]
pub fn end_boxed(root: &Path, pids: &Pids) -> usize {
    for pass in 0..PASSES {
        if pass > 0 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let left = boxed_in(root, pids);
        if left.is_empty() {
            forget_earlier_marks(root);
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
pub fn end_boxed(_root: &Path, _pids: &Pids) -> usize {
    0
}

#[cfg(all(test, target_os = "macos"))]
#[path = "bot_box_tests.rs"]
mod bot_box_tests;
