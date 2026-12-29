use super::{antigravity, claude, codex, notchling, Tool};
use crate::sessions::fresh::Process;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const CLAUDE: &str = "CLAUDE_CODE_SESSION_ID";
pub const CODEX: &str = "CODEX_THREAD_ID";
pub const NOTCHLING: &str = "NOTCHLING_SESSION";
pub const NOTCHLING_AGENT: &str = "NOTCHLING_AGENT_SESSION";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub tool: Tool,
    pub session: String,
}

pub fn variable(tool: Tool) -> Option<&'static str> {
    match tool {
        Tool::Claude => Some(claude::caller::VARIABLE),
        Tool::Codex => Some(codex::caller::VARIABLE),
        Tool::Antigravity => Some(antigravity::caller::VARIABLE),
        Tool::Notchling => Some(notchling::caller::VARIABLE),
    }
}

pub fn named_by_delegate_command(tool: Tool) -> bool {
    matches!(tool, Tool::Codex | Tool::Antigravity)
}

pub fn variables() -> Vec<&'static str> {
    Tool::PROVIDERS.into_iter().filter_map(variable).collect()
}

pub fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn variable_of(tool: Tool, get: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let session = get(variable(tool)?)?.trim().to_owned();
    (!session.is_empty()).then_some(session)
}

pub fn any_in_env(get: &dyn Fn(&str) -> Option<String>) -> bool {
    Tool::PROVIDERS
        .into_iter()
        .any(|tool| variable_of(tool, get).is_some())
}

pub fn from_env(get: &dyn Fn(&str) -> Option<String>) -> Option<Caller> {
    let mut found = None;
    for tool in Tool::PROVIDERS {
        if let Some(session) = variable_of(tool, get) {
            if found.is_some() {
                return None;
            }
            found = Some(Caller { tool, session });
        }
    }
    found
}

pub struct ProcessProbe<'a> {
    pub name: Option<&'a str>,
    pub exe: Option<&'a Path>,
    pub argv: Option<&'a [String]>,
    pub home: &'a Path,
    pub own_exe: Option<&'a Path>,
    pub is_agent_argv: &'a dyn Fn(&[String]) -> bool,
    pub resolve: &'a dyn Fn(&Path) -> Option<PathBuf>,
}

pub struct FallbackProbe<'a> {
    pub pid: u32,
    pub claude_lanes: &'a [PathBuf],
    pub agy_root: Option<&'a Path>,
    pub open_files: Option<&'a [PathBuf]>,
    pub process: &'a dyn Fn() -> Process,
    pub resolve: &'a dyn Fn(&Path) -> Option<PathBuf>,
}

pub struct SessionRoots<'a> {
    pub claude_lanes: &'a [PathBuf],
    pub codex_sessions: Option<&'a Path>,
    pub agy_root: Option<&'a Path>,
    pub agent_home: Option<&'a Path>,
}

pub fn is_program(tool: Tool, probe: &ProcessProbe<'_>) -> bool {
    match tool {
        Tool::Claude => {
            claude::caller::is_program(probe.name, probe.exe, probe.home, probe.resolve)
        }
        Tool::Codex => codex::caller::is_program(probe.name, probe.exe, probe.home, probe.resolve),
        Tool::Antigravity => antigravity::caller::is_cli_name(probe.name),
        Tool::Notchling => notchling::caller::is_program(probe.argv, probe.is_agent_argv),
    }
}

pub fn has_session_file(
    tool: Tool,
    claude_lanes: &[PathBuf],
    pid: u32,
    process: &dyn Fn() -> Process,
) -> bool {
    match tool {
        Tool::Claude => claude::caller::session_in_lanes(claude_lanes, pid, process()).is_some(),
        Tool::Codex | Tool::Antigravity | Tool::Notchling => false,
    }
}

pub fn needs_open_files(tool: Tool) -> bool {
    match tool {
        Tool::Antigravity => true,
        Tool::Claude | Tool::Codex | Tool::Notchling => false,
    }
}

pub fn prefers_fallback_over_env(tool: Tool) -> bool {
    match tool {
        Tool::Antigravity => true,
        Tool::Claude | Tool::Codex | Tool::Notchling => false,
    }
}

pub fn extra_claude_config_dir(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let dir = env(claude::caller::CONFIG_DIR_VAR)?;
    let path = PathBuf::from(dir);
    (!path.as_os_str().is_empty() && path.is_absolute()).then_some(path)
}

pub fn fallback_session(tool: Tool, probe: &FallbackProbe<'_>) -> Option<String> {
    match tool {
        Tool::Claude => {
            claude::caller::session_in_lanes(probe.claude_lanes, probe.pid, (probe.process)())
        }
        Tool::Antigravity => {
            let root = (probe.resolve)(probe.agy_root?)?;
            antigravity::caller::single_session_in(&root, probe.open_files?)
        }
        Tool::Codex | Tool::Notchling => None,
    }
}

pub fn session_exists(tool: Tool, roots: &SessionRoots<'_>, id: &str) -> bool {
    match tool {
        Tool::Claude => claude::caller::session_exists(roots.claude_lanes, id),
        Tool::Codex => roots
            .codex_sessions
            .is_some_and(|dir| codex::caller::session_exists(dir, id)),
        Tool::Antigravity => roots
            .agy_root
            .is_some_and(|root| antigravity::caller::session_exists(root, id)),
        Tool::Notchling => roots
            .agent_home
            .is_some_and(|home| notchling::caller::session_exists(home, id)),
    }
}

pub fn blocks_orphan_guess(tool: Tool, agy_alive: &dyn Fn() -> bool) -> bool {
    match tool {
        Tool::Antigravity => agy_alive(),
        Tool::Claude | Tool::Codex | Tool::Notchling => false,
    }
}

pub fn blocks_orphan_env(
    tool: Tool,
    var: &str,
    value: &str,
    agy_has_env: &dyn Fn(&str, &str) -> bool,
) -> bool {
    match tool {
        Tool::Antigravity => agy_has_env(var, value),
        Tool::Claude | Tool::Codex | Tool::Notchling => false,
    }
}

pub trait ToolSource {
    fn tool(&self) -> Tool;
    fn matches_process(&self, pid: u32) -> bool;
    fn matches_session_file(&self, _pid: u32) -> bool {
        false
    }
    fn prefers_fallback_over_env(&self) -> bool {
        false
    }
    fn fallback_session(&self, _pid: u32) -> Option<String> {
        None
    }
    fn is_known_session(&self, _id: &str) -> bool {
        true
    }
    fn blocks_orphan_guess(&self) -> bool {
        false
    }
    fn blocks_orphan_env(&self, _var: &str, _value: &str) -> bool {
        false
    }
}

pub fn resolve(
    tools: &[&dyn ToolSource],
    env: &dyn Fn(&str) -> Option<String>,
    parent_of: &dyn Fn(u32) -> Option<u32>,
    pid: u32,
    max_depth: usize,
    orphan_fallback: &dyn Fn() -> Option<String>,
) -> Option<Caller> {
    let mut seen = HashSet::from([pid]);
    let mut next = parent_of(pid);
    for step in 0..max_depth {
        let Some(p) = next.filter(|p| *p > 1 && seen.insert(*p)) else {
            break;
        };
        if let Some(adapter) = tools
            .iter()
            .find(|t| t.matches_process(p))
            .or_else(|| tools.iter().find(|t| t.matches_session_file(p)))
        {
            if adapter.prefers_fallback_over_env() {
                if let Some(session) = adapter
                    .fallback_session(p)
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                {
                    return Some(Caller {
                        tool: adapter.tool(),
                        session,
                    });
                }
                let mut ancestor = parent_of(p);
                for _ in (step + 1)..max_depth {
                    let Some(q) = ancestor.filter(|q| *q > 1 && seen.insert(*q)) else {
                        break;
                    };
                    if adapter.matches_process(q) || adapter.matches_session_file(q) {
                        return None;
                    }
                    ancestor = parent_of(q);
                }
                return variable_of(adapter.tool(), env)
                    .filter(|s| is_safe_id(s))
                    .map(|session| Caller {
                        tool: adapter.tool(),
                        session,
                    });
            }
            if let Some(session) = variable_of(adapter.tool(), env) {
                return is_safe_id(&session).then(|| Caller {
                    tool: adapter.tool(),
                    session,
                });
            }
            return adapter
                .fallback_session(p)
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .map(|session| Caller {
                    tool: adapter.tool(),
                    session,
                });
        }
        next = parent_of(p);
    }
    if let Some(caller) = from_env(env) {
        if let Some(var) = variable(caller.tool) {
            if tools
                .iter()
                .any(|t| t.tool() != caller.tool && t.blocks_orphan_env(var, &caller.session))
            {
                return None;
            }
        }
        return tools
            .iter()
            .find(|t| t.tool() == caller.tool)
            .filter(|t| t.is_known_session(&caller.session))
            .map(|_| caller);
    }
    if any_in_env(env) {
        return None;
    }
    if tools.iter().any(|t| t.blocks_orphan_guess()) {
        return None;
    }
    orphan_fallback().map(|session| Caller {
        tool: Tool::Claude,
        session,
    })
}
