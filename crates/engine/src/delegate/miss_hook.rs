use super::outcome::Outcome;
use std::path::Path;
use std::sync::OnceLock;

pub type NoteMiss = fn(&Path, &Outcome, &str, &str, i64) -> bool;

static HOOK: OnceLock<NoteMiss> = OnceLock::new();

pub fn link(note: NoteMiss) {
    let _ = HOOK.set(note);
}

pub fn note(data_dir: &Path, outcome: &Outcome, folder: &str, job: &str, at_ms: i64) -> bool {
    HOOK.get()
        .is_some_and(|note| note(data_dir, outcome, folder, job, at_ms))
}
