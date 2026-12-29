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

pub fn session_exists(codex_home: &Path, id: &str) -> bool {
    let sessions = codex_home.join("sessions");
    sessions.is_dir() && crate::tools::codex::list::find_rollout(&sessions, id).is_some()
}
