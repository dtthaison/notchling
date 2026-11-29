use serde_json::{json, Value};

pub const PERMISSION_MODE: &str = "dontAsk";
pub const READ_TOOLS: [&str; 4] = ["Read", "Grep", "Glob", "Bash"];
pub const NEVER_TOOLS: [&str; 8] = [
    "Write",
    "Edit",
    "MultiEdit",
    "NotebookEdit",
    "WebFetch",
    "WebSearch",
    "Task",
    "Agent",
];
pub const HOOK_TIMEOUT_SECS: u64 = 10;
pub const SETTING_SOURCES: &str = "project";

#[derive(Clone, Copy, Debug)]
pub struct Grant<'a> {
    pub tools: &'a [&'a str],
    pub commands: &'a [&'a str],
}

#[derive(Clone, Debug)]
pub struct ReaderStart<'a> {
    pub model: &'a str,
    pub effort: &'a str,
    pub name: &'a str,
    pub settings_path: &'a str,
    pub session_id: Option<&'a str>,
}

pub fn fence_tools(grant: &Grant<'_>) -> Vec<String> {
    let mut tools: Vec<String> = grant
        .tools
        .iter()
        .filter(|t| READ_TOOLS.contains(t))
        .map(|t| t.to_string())
        .collect();
    if !grant.commands.is_empty() && !tools.iter().any(|t| t == "Bash") {
        tools.push("Bash".to_string());
    }
    tools
}

pub fn settings_json(hook_command: &str) -> Value {
    json!({
        "permissions": {
            "defaultMode": PERMISSION_MODE,
            "deny": NEVER_TOOLS,
        },
        "disableAllHooks": false,
        "hooks": {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{
                    "type": "command",
                    "command": hook_command,
                    "timeout": HOOK_TIMEOUT_SECS,
                }],
            }],
        },
        "enableAllProjectMcpServers": false,
    })
}

pub fn start_args(start: &ReaderStart<'_>, grant: &Grant<'_>) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    let mut flag = |name: &str, value: &str| {
        args.push(name.to_string());
        args.push(value.to_string());
    };
    if !start.model.is_empty() {
        flag("--model", start.model);
    }
    if !start.effort.is_empty() {
        flag("--effort", start.effort);
    }
    flag("--permission-mode", PERMISSION_MODE);
    flag("--tools", &fence_tools(grant).join(","));
    flag("--disallowedTools", &NEVER_TOOLS.join(","));
    flag("--setting-sources", SETTING_SOURCES);
    flag("--settings", start.settings_path);
    if !start.name.is_empty() {
        flag("--name", start.name);
    }
    if let Some(id) = start.session_id {
        flag("--session-id", id);
    }
    args.push("--strict-mcp-config".to_string());
    args.push("--disable-slash-commands".to_string());
    args
}

pub fn flag_names(args: &[String]) -> Vec<&str> {
    args.iter()
        .map(String::as_str)
        .filter(|a| a.starts_with("--"))
        .collect()
}

pub fn commands_of(grant: &Grant<'_>) -> Vec<String> {
    grant.commands.iter().map(|c| c.to_string()).collect()
}
