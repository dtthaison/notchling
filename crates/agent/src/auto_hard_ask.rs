use crate::sandbox_paths::sensitive;
use crate::tools::{paths, text_of, Class};
use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::OnceLock;

pub(crate) const RULE_ASKS: &str = "A rule asks for this call, so the user decides.";
pub(crate) const SECRET_FILE: &str = "changes a file that may hold secrets";
pub(crate) const SECRET_READ: &str = "reads a file that may hold secrets";

pub(crate) const DOWNLOADED: &str = "runs a downloaded script";
pub(crate) const PUBLISHES: &str = "publishes a package";
pub(crate) const IMAGES: &str = "pushes an image or logs in";
pub(crate) const GITHUB: &str = "acts on GitHub";
pub(crate) const LIVE: &str = "changes live infrastructure";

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
        DOWNLOADED,
    ),
    (
        r"\b(npm|pnpm|yarn|cargo|gem|twine|poetry|flutter|dart|swift|pod)\s+(trunk\s+)?(publish|push|upload)\b",
        PUBLISHES,
    ),
    (r"\b(docker|podman)\s+(push|login)\b", IMAGES),
    (
        r"\bgh\s+(pr|issue|release|repo|api|secret|workflow|gist|auth)\b",
        GITHUB,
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
        LIVE,
    ),
    (r"\b(mkfs|diskutil|dd\s+if=)", "writes to a disk"),
    (r"\b(shutdown|reboot|halt)\b", "stops the machine"),
];

pub(crate) const GIT_SETTINGS: &str = "changes Git's config or hooks";
pub(crate) const AGENT_SETTINGS: &str = "changes an agent's or the system's own settings";

const STARTS_ITSELF: &[&str] = &[
    r"(^|/)\.(vscode|idea|zed|cursor|agents|clinerules|windsurf|roo|kiro)(/|$)",
    r"(^|/)\.(husky|githooks|devcontainer|github|gitlab|circleci|buildkite|woodpecker|cargo|mvn|mise)(/|$)",
    r"(^|/)(\.mcp\.json|\.gitmodules|\.gitattributes|\.lfsconfig|\.envrc|\.yarnrc(\.yml)?|\.npmrc|\.pnpmfile\.c?js|\.ripgreprc)$",
    r"(^|/)(\.pre-commit-config\.ya?ml|\.?lefthook[^/]*\.[a-z]+|\.?simple-git-hooks\.[a-z]+|\.?mise(\.[^/]+)?\.toml)$",
    r"(^|/)(\.gitlab-ci\.yml|\.travis\.yml|\.drone\.yml|\.cirrus\.yml|appveyor\.yml|(azure|bitbucket)-pipelines\.ya?ml|jenkinsfile)$",
    r"(^|/)((agents|claude|gemini)(\.[^/]+)?\.md|\.cursorrules|\.windsurfrules)$",
    r"(^|/)(\.exrc|\.nvimrc|\.nvim\.lua|\.vimrc|\.dir-locals\.el|\.devcontainer\.json|[^/]+\.code-workspace)$",
];

pub(crate) fn path_starts_itself(folder: Option<&Path>, path: &str) -> bool {
    static STARTS: OnceLock<Option<Regex>> = OnceLock::new();
    let all = || Regex::new(&format!("(?i){}", STARTS_ITSELF.join("|"))).ok();
    STARTS
        .get_or_init(all)
        .as_ref()
        .is_none_or(|re| forms(folder, path).iter().any(|form| re.is_match(form)))
}

pub(crate) fn starts_itself(folder: Option<&Path>, input: &Value) -> bool {
    ["file_path", "path", "notebook_path"]
        .iter()
        .filter_map(|key| text_of(input, key))
        .any(|path| path_starts_itself(folder, path))
}

const PATHS: &[(&str, &str)] = &[
    (
        r"(^|/)\.git(/|$)|(^|/)\.gitconfig[^/]*/?$|(^|/)\.config/git(/|$)",
        GIT_SETTINGS,
    ),
    (
        r"(^|/)\.(profile|bash_profile|bash_login|bash_logout|bashrc|zshenv|zprofile|zshrc|zlogin|zlogout)/?$|(^|/)\.config/?$|(^|/)\.config/fish(/|$)",
        "changes a shell startup file",
    ),
    (
        r"(^|/)\.(claude|codex|gemini|notchling)(/|$|\.json/?$)|(^|/)library/(launchagents|launchdaemons|keychains)(/|$)|^(~|/users/[^/]+|/home/[^/]+|/var/root|/root)(/library)?/?$",
        AGENT_SETTINGS,
    ),
    (
        r"^/(private/?)?$|^/(private/)?(etc|usr|bin|sbin|system|library)(/|$)",
        "changes system files",
    ),
];

fn compiled(list: &'static [(&'static str, &'static str)]) -> Vec<(Regex, &'static str)> {
    list.iter()
        .filter_map(|(pattern, why)| {
            Regex::new(&format!("(?i){pattern}"))
                .ok()
                .map(|re| (re, *why))
        })
        .collect()
}

fn commands() -> &'static [(Regex, &'static str)] {
    static LIST: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    LIST.get_or_init(|| compiled(COMMANDS))
}

fn paths_list() -> &'static [(Regex, &'static str)] {
    static LIST: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    LIST.get_or_init(|| compiled(PATHS))
}

fn first_match(list: &[(Regex, &'static str)], text: &str) -> Option<&'static str> {
    list.iter()
        .find(|(re, _)| re.is_match(text))
        .map(|(_, why)| *why)
}

pub(crate) fn forms(folder: Option<&Path>, given: &str) -> Vec<String> {
    let slashed = given.replace('\\', "/");
    let joined = |text: &str| {
        let path = Path::new(text);
        match folder {
            Some(folder) if !path.is_absolute() => folder.join(path),
            _ => path.to_path_buf(),
        }
    };
    let lexical = paths::lexical(&joined(&slashed));
    let mut out = vec![
        slashed.to_lowercase(),
        lexical.to_string_lossy().to_lowercase(),
    ];
    let followed = [joined(given), joined(&slashed), lexical];
    let followed = followed.iter().filter(|path| path.is_absolute());
    for real in followed.filter_map(|path| paths::walked(path)) {
        let real = real.to_string_lossy().to_lowercase();
        if !out[2..].contains(&real) {
            out.push(real);
        }
    }
    out
}

pub(crate) fn only_a_git_lock(why: &str, folder: Option<&Path>, given: &str) -> bool {
    let lock = |form: &String| {
        let split = below_worktree(form).rsplit_once('/');
        split.is_some_and(|(dir, name)| {
            name.ends_with(".lock") && (dir == ".git" || dir.ends_with("/.git"))
        })
    };
    why == GIT_SETTINGS && !given.contains('$') && forms(folder, given).iter().all(lock)
}

fn below_worktree(form: &str) -> &str {
    static WORKTREE: OnceLock<Option<Regex>> = OnceLock::new();
    WORKTREE
        .get_or_init(|| {
            Regex::new(r"^(?:.*/)?\.(?:claude|codex|gemini|notchling)/worktrees/[^/]+(?:/|$)").ok()
        })
        .as_ref()
        .and_then(|re| re.find(form))
        .map_or(form, |found| &form[found.end()..])
}

pub(crate) fn path_ask(folder: Option<&Path>, given: &str) -> Option<&'static str> {
    forms(folder, given).iter().find_map(|form| {
        let form = below_worktree(form);
        if sensitive(Path::new(form)) {
            Some(SECRET_FILE)
        } else {
            first_match(paths_list(), form)
        }
    })
}

pub(crate) fn raw_command_ask(command: &str) -> Option<&'static str> {
    first_match(commands(), command)
}

pub(crate) fn started_command_ask(command: &str) -> Option<&'static str> {
    commands()
        .iter()
        .find(|(re, _)| re.find(command).is_some_and(|found| found.start() == 0))
        .map(|(_, why)| *why)
}

pub(crate) const SECRET_URL: &str = "sends a value that looks like a secret in a URL";
pub(crate) const MCP_WRITES: &str = "is a tool that may change something, not only read";

const SECRET_PREFIXES: &[&str] = &[
    "sk-",
    "sk_",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "akia",
    "aiza",
];

const SECRET_KEYS: &[&str] = &[
    "token", "key", "secret", "pass", "pwd", "auth", "sig", "session", "cred",
];

const READ_VERBS: &[&str] = &[
    "get", "list", "read", "search", "fetch", "find", "query", "describe", "show", "view",
    "lookup", "browse", "count", "inspect", "status",
];

const WRITE_VERBS: &[&str] = &[
    "create",
    "update",
    "delete",
    "remove",
    "replace",
    "set",
    "write",
    "send",
    "post",
    "put",
    "patch",
    "add",
    "move",
    "rename",
    "upload",
    "run",
    "exec",
    "insert",
    "drop",
    "merge",
    "push",
    "publish",
    "apply",
    "execute",
    "save",
    "submit",
    "approve",
    "commit",
    "edit",
    "modify",
    "reply",
    "comment",
    "assign",
    "deploy",
    "trigger",
    "start",
    "stop",
    "cancel",
    "close",
    "import",
    "sync",
    "copy",
    "clear",
    "reset",
    "invoke",
    "restart",
    "grant",
    "revoke",
    "invite",
    "pay",
    "buy",
    "withdraw",
    "tweet",
    "notify",
    "install",
    "uninstall",
    "enable",
    "disable",
    "terminate",
    "kill",
    "destroy",
    "purge",
    "wipe",
    "erase",
    "ban",
    "shutdown",
    "reboot",
    "subscribe",
    "unsubscribe",
    "confirm",
    "accept",
    "reject",
    "eval",
];

const NOUN_VERBS: &[&str] = &[
    "order", "call", "book", "email", "mail", "dm", "charge", "refund", "transfer", "purchase",
    "checkout", "share", "forward", "schedule", "archive", "block", "register", "sign", "scale",
    "delegate",
];

const SECRET_BARE: &[&str] = &[
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
    "credentials",
    "credentials.json",
    ".netrc",
    ".pgpass",
];

fn token_like(word: &str) -> bool {
    word.len() >= 32
        && word.bytes().any(|b| b.is_ascii_digit())
        && word.bytes().any(|b| b.is_ascii_alphabetic())
        && !(matches!(word.len(), 40 | 64) && word.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub(crate) fn secret_in_url(url: &str) -> bool {
    if url.contains('$') {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .split_once("://")
        .map_or(lower.as_str(), |(_, rest)| rest);
    if rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .contains('@')
    {
        return true;
    }
    if let Some((_, query)) = rest.split_once(['?', '#']) {
        let keyed = query.split(['&', ';', '?', '#']).any(|pair| {
            pair.split_once('=').is_some_and(|(name, value)| {
                !value.is_empty() && SECRET_KEYS.iter().any(|key| name.contains(key))
            })
        });
        if keyed {
            return true;
        }
    }
    url.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .any(|word| {
            let low = word.to_ascii_lowercase();
            token_like(word)
                || word.len() >= 20 && SECRET_PREFIXES.iter().any(|p| low.starts_with(p))
        })
}

fn name_tokens(tool: &str) -> Vec<String> {
    let name = tool.rsplit("__").next().unwrap_or(tool);
    let name = name.rsplit(['/', ':', '.']).next().unwrap_or(name);
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut last_lower = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            tokens.push(std::mem::take(&mut current));
            last_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && last_lower {
            tokens.push(std::mem::take(&mut current));
        }
        last_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        current.push(c.to_ascii_lowercase());
    }
    tokens.push(current);
    tokens.retain(|token| !token.is_empty());
    tokens
}

fn names_one(tokens: &[String], list: &[&str]) -> bool {
    tokens.iter().any(|token| list.contains(&token.as_str()))
}

pub(crate) fn mcp_writes(tool: &str) -> bool {
    let tokens = name_tokens(tool);
    let joined = tokens.windows(2).any(|pair| {
        matches!(pair[0].as_str(), "and" | "or" | "then") && names_one(&pair[1..], NOUN_VERBS)
    });
    joined
        || names_one(&tokens, WRITE_VERBS)
        || !names_one(&tokens, READ_VERBS) && names_one(&tokens, NOUN_VERBS)
}

pub(crate) fn writes_by_name(word: &str) -> bool {
    let tokens = name_tokens(word);
    names_one(&tokens, WRITE_VERBS) || names_one(&tokens, &["switch", "recheck", "use"])
}

pub(crate) fn mcp_reads(tool: &str) -> bool {
    !mcp_writes(tool) && names_one(&name_tokens(tool), READ_VERBS)
}

fn strings_in(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| strings_in(item, out)),
        Value::Object(map) => map.values().for_each(|item| strings_in(item, out)),
        _ => {}
    }
}

fn secret_path_in(input: &Value, folder: Option<&Path>) -> bool {
    let mut found = Vec::new();
    strings_in(input, &mut found);
    found.iter().any(|text| {
        text.split_whitespace().any(|word| {
            let word = word.trim_matches(['"', '\'', ',', ';', '(', ')', '<', '>']);
            let lower = word.to_ascii_lowercase();
            let path = match lower.strip_prefix("file://") {
                Some(rest) => &word[word.len() - rest.len()..],
                None if word.contains("://") => return false,
                None => word,
            };
            SECRET_BARE.contains(&path.to_ascii_lowercase().as_str())
                || (path.contains('/') || path.starts_with('.') || path.starts_with('~'))
                    && crate::shell_paths::secret_path(folder, path)
        })
    })
}

fn urls_in(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) if text.contains("://") => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|item| urls_in(item, out)),
        Value::Object(map) => map.values().for_each(|item| urls_in(item, out)),
        _ => {}
    }
}

pub(crate) fn names_url(input: &Value) -> bool {
    let mut urls = Vec::new();
    urls_in(input, &mut urls);
    !urls.is_empty()
}

fn secret_url_in(input: &Value) -> bool {
    let mut urls = Vec::new();
    urls_in(input, &mut urls);
    urls.iter().any(|text| {
        text.split_whitespace()
            .filter(|word| word.contains("://"))
            .any(secret_in_url)
    })
}

pub(crate) fn hard_ask(
    class: Class,
    tool: &str,
    input: &Value,
    secret_read: bool,
    folder: Option<&Path>,
) -> Option<String> {
    let why = match class {
        Class::Question => Some("is a question for the user"),
        Class::Shell => text_of(input, "command")
            .map(|command| crate::auto_shell::ask(command, folder))
            .unwrap_or(Some(crate::auto_shell::NOT_PLAIN)),
        Class::Edit => ["file_path", "path", "notebook_path"]
            .iter()
            .filter_map(|key| text_of(input, key))
            .find_map(|path| path_ask(folder, path)),
        Class::Read => secret_read.then_some(SECRET_READ).or_else(|| {
            ["file_path", "path"]
                .iter()
                .filter_map(|key| text_of(input, key))
                .any(|path| {
                    forms(folder, path)
                        .iter()
                        .any(|form| sensitive(Path::new(form)))
                })
                .then_some(SECRET_READ)
        }),
        Class::WebFetch => secret_url_in(input).then_some(SECRET_URL),
        Class::Mcp | Class::McpRead => {
            if secret_url_in(input) {
                Some(SECRET_URL)
            } else {
                secret_path_in(input, folder).then_some(SECRET_READ)
            }
        }
        Class::Free => None,
    }?;
    Some(user_decides(tool, why))
}

pub(crate) fn user_decides(tool: &str, why: &str) -> String {
    format!("{tool} {why}, so the user decides.")
}

#[cfg(test)]
#[path = "auto_hard_ask_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "auto_web_tests.rs"]
mod web_tests;
