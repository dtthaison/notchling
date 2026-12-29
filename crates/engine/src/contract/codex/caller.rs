use std::path::{Path, PathBuf};

pub const VARIABLE: &str = crate::contract::caller::CODEX;
const NAME: &str = "codex";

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
    crate::tools::codex::caller::is_program(&exe, home, resolve)
}

pub fn session_exists(sessions_dir: &Path, id: &str) -> bool {
    sessions_dir.is_dir() && crate::tools::codex::list::find_rollout(sessions_dir, id).is_some()
}
