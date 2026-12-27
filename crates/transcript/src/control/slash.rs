use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    pub argument_hint: Option<String>,
}

pub const MENU_COMMANDS: [&str; 25] = [
    "plugin",
    "mcp",
    "agents",
    "config",
    "hooks",
    "permissions",
    "resume",
    "rewind",
    "memory",
    "output-style",
    "add-dir",
    "status",
    "help",
    "doctor",
    "export",
    "login",
    "logout",
    "theme",
    "skills",
    "diff",
    "tasks",
    "privacy-settings",
    "release-notes",
    "workflows",
    "passes",
];

const MENU_WHEN_BARE: [&str; 2] = ["model", "effort"];

const BUILT_INS: [(&str, &str); 72] = [
    ("clear", "Clear the conversation and start fresh"),
    ("compact", "Summarise the conversation to free up context"),
    ("chrome", "Turn on Chrome for this session"),
    ("context", "Show how much context is used"),
    ("cost", "Show the cost of this session"),
    ("usage", "Show plan usage limits"),
    ("model", "Change the model"),
    ("effort", "Change the effort level"),
    ("fast", "Turn fast mode on or off"),
    ("review", "Review a pull request"),
    ("code-review", "Review the current diff or a pull request"),
    ("security-review", "Security review of pending changes"),
    ("ultrareview", "Deep multi-agent review in the cloud"),
    ("simplify", "Clean up the changed code"),
    ("init", "Write a CLAUDE.md for this project"),
    ("memory", "Edit memory files"),
    ("rewind", "Go back to an earlier point"),
    ("rename", "Rename this session"),
    ("resume", "Resume an earlier session"),
    ("export", "Export this conversation"),
    ("status", "Show version, model and account"),
    ("todos", "Show the current task list"),
    ("agents", "Manage subagents"),
    ("mcp", "Manage MCP servers"),
    ("plugin", "Manage plugins"),
    ("reload-plugins", "Reload plugins"),
    ("reload-skills", "Reload skills"),
    ("hooks", "Manage hooks"),
    ("permissions", "Manage tool permissions"),
    ("config", "Open settings"),
    ("update-config", "Change settings.json"),
    ("output-style", "Change the output style"),
    ("add-dir", "Add a working directory"),
    ("loop", "Run a prompt on a repeating interval"),
    ("schedule", "Schedule a cloud agent"),
    ("run", "Run the app to check a change"),
    (
        "fewer-permission-prompts",
        "Allow common read-only commands",
    ),
    ("claude-api", "Claude API reference"),
    ("plugin-authoring", "Make or change a plugin"),
    ("workflow-authoring", "Write a workflow script"),
    ("skill-doctor", "Check a skill for problems"),
    ("doctor", "Check the Claude Code install"),
    ("debug", "Debug this session"),
    ("insights", "Show usage insights"),
    ("recap", "Recap this session"),
    ("goal", ""),
    ("focus", ""),
    ("advisor", ""),
    ("batch", ""),
    ("color", ""),
    ("import", ""),
    ("autocompact", ""),
    ("auto-mode-setup", ""),
    ("design", ""),
    ("design-sync", ""),
    ("deep-research", ""),
    ("list-agents", ""),
    ("team-onboarding", ""),
    ("verify", ""),
    ("extra-usage", ""),
    ("usage-credits", ""),
    ("theme", "Change the color theme"),
    ("skills", "List and manage skills"),
    ("diff", "Show changes in this session"),
    ("tasks", "Show background tasks"),
    ("privacy-settings", "Change privacy settings"),
    ("release-notes", "Show release notes"),
    ("workflows", "Show workflows"),
    ("passes", "Share a free week of Claude Code"),
    ("login", "Sign in"),
    ("logout", "Sign out"),
    ("help", "Show help"),
];

pub fn is_menu_command(name: &str) -> bool {
    MENU_COMMANDS.contains(&name)
}

pub fn menu_when_bare(name: &str) -> bool {
    MENU_WHEN_BARE.contains(&name.to_lowercase().as_str())
}

pub fn split(text: &str) -> (&str, &str) {
    let text = text.trim();
    let rest = text.strip_prefix('/').unwrap_or(text).trim_start();
    match rest.split_once(char::is_whitespace) {
        Some((name, args)) => (name, args.trim()),
        None => (rest, ""),
    }
}

pub fn opens_menu(text: &str) -> bool {
    if !text.trim_start().starts_with('/') {
        return false;
    }
    let (first, args) = split(text);
    let name = first.to_lowercase();
    is_menu_command(&name) || (menu_when_bare(&name) && args.is_empty())
}

pub fn built_ins() -> Vec<SlashCommand> {
    BUILT_INS
        .iter()
        .map(|(name, description)| SlashCommand {
            name: (*name).to_string(),
            description: if is_menu_command(name) {
                if description.is_empty() {
                    "Opens a menu".to_string()
                } else {
                    format!("{description} · Opens a menu")
                }
            } else {
                (*description).to_string()
            },
            argument_hint: None,
        })
        .collect()
}

fn project_folders<'a>(home: &Path, cwd: &'a str) -> Vec<&'a Path> {
    if cwd.is_empty() {
        return Vec::new();
    }
    let start = Path::new(cwd);
    let repository = start
        .ancestors()
        .take_while(|f| !f.as_os_str().is_empty() && *f != home)
        .find(|f| f.join(".git").exists());
    let reaches = |folder: &Path| match repository {
        Some(root) => folder.starts_with(root),
        None => folder.starts_with(home) && folder != home,
    };
    std::iter::once(start)
        .chain(start.ancestors().skip(1).take_while(|f| reaches(f)))
        .collect()
}

pub fn all(home: &Path, cwd: &str) -> Vec<SlashCommand> {
    all_in(&home.join(".claude"), home, cwd)
}

pub fn all_in(own: &Path, home: &Path, cwd: &str) -> Vec<SlashCommand> {
    let mut found = scan(own, None);
    for folder in project_folders(home, cwd) {
        found.extend(scan(&folder.join(".claude"), None));
    }
    for (name, path) in enabled_plugins_in(own, cwd) {
        found.extend(scan(Path::new(&path), Some(&name)));
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    let mut seen = HashSet::new();
    built_ins()
        .into_iter()
        .chain(found)
        .filter(|c| seen.insert(c.name.clone()))
        .collect()
}

pub fn matches(typed: &str, commands: &[SlashCommand], limit: usize) -> Vec<SlashCommand> {
    let q = typed.to_lowercase();
    let is_prefix = |c: &SlashCommand| {
        let name = c.name.to_lowercase();
        name.starts_with(&q)
            || name
                .split(':')
                .rfind(|p| !p.is_empty())
                .is_some_and(|last| last.starts_with(&q))
    };
    let prefix: Vec<&SlashCommand> = commands.iter().filter(|c| is_prefix(c)).collect();
    let rest: Vec<&SlashCommand> = if q.is_empty() {
        Vec::new()
    } else {
        commands
            .iter()
            .filter(|c| c.name.to_lowercase().contains(&q) && !is_prefix(c))
            .collect()
    };
    prefix
        .into_iter()
        .chain(rest)
        .take(limit)
        .cloned()
        .collect()
}

fn scan(dir: &Path, prefix: Option<&str>) -> Vec<SlashCommand> {
    let mut result = Vec::new();
    commands_in(&dir.join("commands"), "", 0, prefix, &mut result);
    let skills_dir = dir.join("skills");
    skills_in(&skills_dir, 0, prefix, &mut result);
    result
}

const SCAN_DEPTH: usize = 5;

fn commands_in(
    dir: &Path,
    within: &str,
    depth: usize,
    prefix: Option<&str>,
    result: &mut Vec<SlashCommand>,
) {
    let mut entries = names_in(dir);
    entries.sort();
    for entry in entries {
        let path = dir.join(&entry);
        if let Some(stem) = entry.strip_suffix(".md").filter(|_| !path.is_dir()) {
            let meta = front_matter(&path);
            let name = [within, stem].concat();
            result.push(make(&name, &meta, prefix));
        } else if depth + 1 < SCAN_DEPTH && !entry.starts_with('.') && path.is_dir() {
            let below = [within, entry.as_str(), ":"].concat();
            commands_in(&path, &below, depth + 1, prefix, result);
        }
    }
}

fn skills_in(dir: &Path, depth: usize, prefix: Option<&str>, result: &mut Vec<SlashCommand>) {
    let mut subs = names_in(dir);
    subs.sort();
    for sub in subs {
        let folder = dir.join(&sub);
        let file = folder.join("SKILL.md");
        if file.is_file() {
            let meta = front_matter(&file);
            let name = meta.get("name").cloned().unwrap_or_else(|| sub.clone());
            result.push(make(&name, &meta, prefix));
        } else if depth + 1 < SCAN_DEPTH && !sub.starts_with('.') && folder.is_dir() {
            skills_in(&folder, depth + 1, prefix, result);
        }
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

fn make(name: &str, meta: &BTreeMap<String, String>, prefix: Option<&str>) -> SlashCommand {
    let mut description = meta.get("description").cloned().unwrap_or_default();
    if let Some((index, _)) = description.char_indices().find(|(_, c)| *c == '.') {
        if description[..index].chars().count() < 110 {
            description.truncate(index + 1);
        }
    }
    SlashCommand {
        name: prefix.map_or_else(|| name.to_string(), |p| format!("{p}:{name}")),
        description,
        argument_hint: meta.get("argument-hint").cloned(),
    }
}

fn front_matter(path: &Path) -> BTreeMap<String, String> {
    use std::io::Read;
    let mut meta = BTreeMap::new();
    let Ok(file) = std::fs::File::open(path) else {
        return meta;
    };
    let mut bytes = Vec::new();
    if file.take(4096).read_to_end(&mut bytes).is_err() {
        return meta;
    }
    let text = String::from_utf8_lossy(&bytes);
    if !text.starts_with("---") {
        return meta;
    }
    for line in text.split('\n').filter(|l| !l.is_empty()).skip(1) {
        if line.starts_with("---") {
            break;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let mut value = value.trim().to_string();
        let bytes = value.as_bytes();
        if bytes.len() >= 2
            && (bytes[0] == b'"' || bytes[0] == b'\'')
            && bytes[bytes.len() - 1] == bytes[0]
        {
            value = value[1..value.len() - 1].to_string();
        }
        meta.insert(key.trim().to_string(), value);
    }
    meta
}

fn read_object(path: &Path) -> Option<Value> {
    let data = std::fs::read(path).ok()?;
    serde_json::from_slice(&data).ok().filter(Value::is_object)
}

pub fn enabled_plugins(home: &Path, cwd: &str) -> Vec<(String, String)> {
    enabled_plugins_in(&home.join(".claude"), cwd)
}

pub fn enabled_plugins_in(claude: &Path, cwd: &str) -> Vec<(String, String)> {
    let mut files: Vec<PathBuf> = vec![claude.join("settings.json")];
    if !cwd.is_empty() {
        let project = Path::new(cwd).join(".claude");
        files.push(project.join("settings.json"));
        files.push(project.join("settings.local.json"));
    }
    let mut enabled: BTreeMap<String, bool> = BTreeMap::new();
    for file in files {
        let Some(Value::Object(map)) = read_object(&file)
            .and_then(|v| v.get("enabledPlugins").cloned())
            .filter(Value::is_object)
        else {
            continue;
        };
        for (key, on) in map {
            if let Some(on) = on.as_bool() {
                enabled.insert(key, on);
            }
        }
    }
    let Some(installed) = read_object(&claude.join("plugins/installed_plugins.json"))
        .and_then(|v| v.get("plugins").cloned())
    else {
        return Vec::new();
    };
    enabled
        .into_iter()
        .filter_map(|(key, on)| {
            if !on {
                return None;
            }
            let entries = installed.get(&key)?.as_array()?;
            let project_of = |e: &Value| {
                e.get("projectPath")
                    .and_then(Value::as_str)
                    .map(String::from)
            };
            let entry = entries
                .iter()
                .find(|e| project_of(e).as_deref() == Some(cwd))
                .or_else(|| entries.iter().find(|e| e.get("projectPath").is_none()))
                .or_else(|| entries.first())?;
            let path = entry.get("installPath")?.as_str()?;
            let name = key.split('@').next().unwrap_or(&key).to_string();
            Some((name, path.to_string()))
        })
        .collect()
}

pub fn word_of(text: &str) -> Option<&str> {
    if !text.trim_start().starts_with('/') {
        return None;
    }
    let (word, _) = split(text);
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.');
    (!word.is_empty() && word.chars().all(plain)).then_some(word)
}

pub fn as_plain_text(text: &str, lead: &str) -> String {
    if word_of(text).is_some() {
        format!("{lead} {}", text.trim_start())
    } else {
        text.to_string()
    }
}

pub fn unknown_word(text: &str, commands: &[SlashCommand]) -> Option<String> {
    let word = word_of(text)?;
    let low = word.to_lowercase();
    if low.starts_with("mcp__") {
        return None;
    }
    let known = commands.iter().any(|c| {
        let name = c.name.to_lowercase();
        name == low || name.rsplit(':').next() == Some(low.as_str())
    });
    (!known).then(|| word.to_string())
}

#[cfg(test)]
#[path = "slash_tests.rs"]
mod tests;
