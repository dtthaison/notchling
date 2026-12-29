use std::path::{Path, PathBuf};

pub const VARIABLE: &str = crate::contract::caller::NOTCHLING_AGENT;

pub fn is_program(
    exe: Option<&Path>,
    own_exe: Option<&Path>,
    argv: Option<&[String]>,
    is_session_argv: &dyn Fn(&[String]) -> bool,
    resolve: &dyn Fn(&Path) -> Option<PathBuf>,
) -> bool {
    let (Some(exe), Some(own_exe), Some(argv)) = (exe, own_exe, argv) else {
        return false;
    };
    let same = exe == own_exe
        || matches!(
            (resolve(exe), resolve(own_exe)),
            (Some(a), Some(b)) if a == b
        );
    same && is_session_argv(argv)
}

pub fn session_exists(agent_home: &Path, id: &str) -> bool {
    crate::tools::notchling_agent::list::find(agent_home, id).is_some()
}
