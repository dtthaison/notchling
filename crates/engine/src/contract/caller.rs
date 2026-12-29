use super::Tool;

pub const CLAUDE: &str = "CLAUDE_CODE_SESSION_ID";
pub const CODEX: &str = "CODEX_THREAD_ID";
pub const NOTCHLING: &str = "NOTCHLING_SESSION";

pub const INNERMOST_FIRST: [Tool; 3] = [Tool::Antigravity, Tool::Codex, Tool::Claude];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub tool: Tool,
    pub session: String,
}

pub fn variable(tool: Tool) -> Option<&'static str> {
    match tool {
        Tool::Claude => Some(CLAUDE),
        Tool::Codex => Some(CODEX),
        Tool::Antigravity => Some(NOTCHLING),
        Tool::Notchling => None,
    }
}

pub fn named_by_delegate_command(tool: Tool) -> bool {
    matches!(tool, Tool::Codex | Tool::Antigravity)
}

pub fn variables() -> Vec<&'static str> {
    Tool::PROVIDERS.into_iter().filter_map(variable).collect()
}

pub fn from_env(get: &dyn Fn(&str) -> Option<String>) -> Option<Caller> {
    INNERMOST_FIRST.into_iter().find_map(|tool| {
        let session = get(variable(tool)?)?.trim().to_owned();
        (!session.is_empty()).then_some(Caller { tool, session })
    })
}

pub fn parent_session(
    get: &dyn Fn(&str) -> Option<String>,
    process_tree: &dyn Fn() -> Option<String>,
) -> Option<String> {
    from_env(get)
        .map(|caller| caller.session)
        .or_else(process_tree)
        .map(|session| session.trim().to_owned())
        .filter(|session| !session.is_empty())
}
