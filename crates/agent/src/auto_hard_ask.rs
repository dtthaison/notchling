use crate::sandbox_paths::sensitive;
use crate::tools::{text_of, Class};
use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::OnceLock;

pub(crate) const RULE_ASKS: &str = "A rule asks for this call, so the user decides.";

const COMMANDS: &[(&str, &str)] = &[
    (r"\bsudo\b|\bdoas\b", "runs as another user"),
    (r"\bgit\s+push\b", "pushes to a remote"),
    (
        r"\bgit\s+(reset\s+--hard|clean\s+-[a-zA-Z]*f[a-zA-Z]*|branch\s+-D|filter-branch|filter-repo)\b|\bgit\s+push\b.*(--force|-f\b)",
        "throws away Git history or work",
    ),
    (
        r"\brm\s+(-[a-zA-Z]*[rRf][a-zA-Z]*|--recursive|--force)\b",
        "deletes files recursively or by force",
    ),
    (
        r"\b(curl|wget)\b[^|;&]*\|\s*(sudo\s+)?(ba|z|da|k|fi)?sh\b",
        "runs a downloaded script",
    ),
    (
        r"\b(npm|pnpm|yarn|cargo|gem|twine|poetry|flutter|dart|swift|pod)\s+(trunk\s+)?(publish|push|upload)\b",
        "publishes a package",
    ),
    (
        r"\b(docker|podman)\s+(push|login)\b",
        "pushes an image or logs in",
    ),
    (
        r"\bgh\s+(pr|issue|release|repo|api|secret|workflow|gist|auth)\b",
        "acts on GitHub",
    ),
    (r"\b(ssh|scp|sftp|rsync)\b", "reaches another machine"),
    (
        r"\bsecurity\s+(find|add|delete|dump|unlock|export|set)-",
        "reads or changes the Keychain",
    ),
    (
        r"\bnotchling\s+(secret|vault|accounts?|switch|settings)\b",
        "uses Notchling's Vault, accounts or settings",
    ),
    (
        r"\b(launchctl|crontab|systemctl)\b|\bdefaults\s+write\b",
        "changes how the system starts or runs",
    ),
    (
        r"\b(kubectl|helm)\s+(apply|delete|install|upgrade|rollout)\b|\bterraform\s+(apply|destroy|import)\b",
        "changes live infrastructure",
    ),
    (r"\b(mkfs|diskutil|dd\s+if=)", "writes to a disk"),
    (r"\b(shutdown|reboot|halt)\b", "stops the machine"),
];

const PATHS: &[(&str, &str)] = &[
    (
        r"(^|/)\.git/(config|hooks/)",
        "changes Git's config or hooks",
    ),
    (
        r"(^|/)\.(profile|bash_profile|bash_login|bashrc|zshenv|zprofile|zshrc|zlogin|zlogout)$|(^|/)\.config/fish/",
        "changes a shell startup file",
    ),
    (
        r"(^|/)\.(claude|codex|gemini|notchling)(/|\.json$)|(^|/)Library/(LaunchAgents|LaunchDaemons|Keychains)(/|$)",
        "changes an agent's or the system's own settings",
    ),
    (
        r"^/(private/)?(etc|usr|bin|sbin|System|Library)/",
        "changes system files",
    ),
];

fn compiled(list: &'static [(&'static str, &'static str)]) -> Vec<(Regex, &'static str)> {
    list.iter()
        .filter_map(|(pattern, why)| Regex::new(pattern).ok().map(|re| (re, *why)))
        .collect()
}

fn commands() -> &'static [(Regex, &'static str)] {
    static LIST: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    LIST.get_or_init(|| compiled(COMMANDS))
}

fn paths() -> &'static [(Regex, &'static str)] {
    static LIST: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    LIST.get_or_init(|| compiled(PATHS))
}

fn first_match(list: &[(Regex, &'static str)], text: &str) -> Option<&'static str> {
    list.iter()
        .find(|(re, _)| re.is_match(text))
        .map(|(_, why)| *why)
}

pub(crate) fn hard_ask(class: Class, tool: &str, input: &Value) -> Option<String> {
    let why = match class {
        Class::Question => Some("is a question for the user"),
        Class::Shell => text_of(input, "command").and_then(|c| first_match(commands(), c)),
        Class::Edit => ["file_path", "path", "notebook_path"]
            .iter()
            .filter_map(|key| text_of(input, key))
            .find_map(|path| {
                if sensitive(Path::new(path)) {
                    Some("changes a file that may hold secrets")
                } else {
                    first_match(paths(), path)
                }
            }),
        _ => None,
    }?;
    Some(format!("{tool} {why}, so the user decides."))
}

#[cfg(test)]
#[path = "auto_hard_ask_tests.rs"]
mod tests;
