use std::path::Path;

pub const VARIABLE: &str = crate::contract::caller::NOTCHLING_AGENT;

pub fn is_program(argv: Option<&[String]>, is_session_argv: &dyn Fn(&[String]) -> bool) -> bool {
    argv.is_some_and(is_session_argv)
}

pub fn session_exists(agent_home: &Path, id: &str) -> bool {
    crate::tools::notchling_agent::list::find(agent_home, id).is_some()
}
