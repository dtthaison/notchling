use crate::secrets::Env;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const DESCRIPTION_MAX: usize = 1500;
pub const INDEX_MAX: usize = 8 * 1024;
pub const INDEX_MIN: usize = 1024;
pub const INDEX_CAP: usize = 32 * 1024;
pub const BRIEF_MAX: usize = 300;
pub const SMALL_MAX: usize = 10;
pub const FILE_MAX: u64 = 256 * 1024;
pub const FILE: &str = "SKILL.md";
pub const SHARE_KEY: &str = "shareClaudeSkills";
pub const SETTING_KEY: &str = "agentShareClaudeSkills";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Home,
    Notchling,
    Agents,
    Claude,
    Shared,
}

impl Source {
    pub fn id(self) -> &'static str {
        match self {
            Source::Home => "home",
            Source::Notchling => "notchling",
            Source::Agents => "agents",
            Source::Claude => "claude",
            Source::Shared => "shared",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::Home => "the agent home",
            Source::Notchling => "the folder's .notchling/skills",
            Source::Agents => "the folder's .agents/skills",
            Source::Claude => "the folder's .claude/skills",
            Source::Shared => "~/.claude/skills",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub tools: Vec<String>,
    pub source: Source,
    pub dir: PathBuf,
    pub file: PathBuf,
    pub root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub name: String,
    pub source: Source,
    pub dir: PathBuf,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Skills {
    pub active: Vec<Skill>,
    pub left_out: Vec<Left>,
}

pub struct Where<'a> {
    pub home: &'a Path,
    pub folder: &'a Path,
    pub user_home: Option<&'a Path>,
    pub share: bool,
    pub project: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Front {
    pub name: Option<String>,
    pub description: Option<String>,
    pub tools: Vec<String>,
}

pub fn split(text: &str) -> (Option<&str>, &str) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return (None, text);
    };
    if first.trim_end() != "---" {
        return (None, text);
    }
    let start = first.len();
    let mut at = start;
    for line in lines {
        if line.trim_end() == "---" {
            return (Some(&text[start..at]), &text[at + line.len()..]);
        }
        at += line.len();
    }
    (None, text)
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return if quote == '"' {
                inner
                    .replace("\\\"", "\"")
                    .replace("\\\\", "\\")
                    .replace("\\n", " ")
            } else {
                inner.replace("''", "'")
            };
        }
    }
    value.to_string()
}

fn tool_names(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut depth = 0usize;
    let flush = |word: &mut String, out: &mut Vec<String>| {
        let base = word.split('(').next().unwrap_or("");
        let base = base.trim_matches(|c: char| c == '[' || c == ']' || c == '"' || c == '\'');
        if !base.is_empty() {
            out.push(base.to_string());
        }
        word.clear();
    };
    for c in text.chars() {
        match c {
            '(' => {
                depth += 1;
                word.push(c);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                word.push(c);
            }
            ',' | ' ' | '\t' if depth == 0 => flush(&mut word, &mut out),
            _ => word.push(c),
        }
    }
    flush(&mut word, &mut out);
    out
}

pub fn parse_front(block: &str) -> Front {
    let mut front = Front::default();
    let mut key: Option<(String, String, Vec<String>)> = None;
    let done = |entry: Option<(String, String, Vec<String>)>, front: &mut Front| {
        let Some((key, value, rest)) = entry else {
            return;
        };
        let indicator = value.starts_with(['>', '|']);
        let mut text = if indicator { String::new() } else { value };
        let mut items = Vec::new();
        for line in &rest {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(item) = line.strip_prefix("- ") {
                items.push(unquote(item));
                continue;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(line);
        }
        match key.as_str() {
            "name" => front.name = Some(unquote(&text)).filter(|t| !t.is_empty()),
            "description" => front.description = Some(unquote(&text)).filter(|t| !t.is_empty()),
            "allowed-tools" | "allowed_tools" => {
                front.tools = tool_names(&text);
                for item in items {
                    front.tools.extend(tool_names(&item));
                }
            }
            _ => {}
        }
    };
    for line in block.lines() {
        let top = !line.starts_with([' ', '\t']) && !line.trim().is_empty();
        if top && !line.starts_with("- ") && !line.starts_with('#') {
            if let Some((k, v)) = line.split_once(':') {
                done(key.take(), &mut front);
                key = Some((k.trim().to_string(), v.trim().to_string(), Vec::new()));
                continue;
            }
        }
        if let Some((_, _, rest)) = key.as_mut() {
            if !line.trim_start().starts_with('#') {
                rest.push(line.to_string());
            }
        }
    }
    done(key.take(), &mut front);
    front
}

pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

pub fn tidy(text: &str, max: usize) -> String {
    let joined = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>();
    joined.chars().take(max).collect()
}

pub fn read_limited(path: &Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(FILE_MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > FILE_MAX {
        return Err(format!("{FILE} is larger than 256 KiB"));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn first_line(body: &str) -> Option<&str> {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
}

struct Candidate {
    name: String,
    skill: Option<Skill>,
    dir: PathBuf,
    source: Source,
    reason: Option<String>,
}

fn left(dir: PathBuf, name: &str, source: Source, reason: &str) -> Candidate {
    Candidate {
        name: name.to_string(),
        skill: None,
        dir,
        source,
        reason: Some(reason.to_string()),
    }
}

fn read_skill(path: &Path, real: &Path, base: &Path, source: Source) -> Candidate {
    let fname = real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file = real.join(FILE);
    let meta = match std::fs::symlink_metadata(&file) {
        Ok(meta) => meta,
        Err(_) => return left(path.to_path_buf(), &fname, source, "no SKILL.md"),
    };
    let Ok(file_real) = file.canonicalize() else {
        return left(path.to_path_buf(), &fname, source, "SKILL.md can't be read");
    };
    if meta.file_type().is_symlink() && !file_real.starts_with(base) {
        return left(
            path.to_path_buf(),
            &fname,
            source,
            "SKILL.md is a link that leaves the skills folder",
        );
    }
    if !file_real.is_file() {
        return left(path.to_path_buf(), &fname, source, "SKILL.md is not a file");
    }
    let text = match read_limited(&file_real) {
        Ok(text) => text,
        Err(reason) => return left(path.to_path_buf(), &fname, source, &reason),
    };
    let (block, body) = split(&text);
    let front = block.map(parse_front).unwrap_or_default();
    let name = front.name.unwrap_or_else(|| fname.clone());
    if !valid_name(&name) {
        return left(
            path.to_path_buf(),
            &name,
            source,
            "the name has characters a skill name can't have",
        );
    }
    let description = front
        .description
        .or_else(|| first_line(body).map(str::to_string))
        .map(|d| tidy(&d, DESCRIPTION_MAX))
        .unwrap_or_default();
    Candidate {
        name: name.clone(),
        dir: path.to_path_buf(),
        source,
        reason: None,
        skill: Some(Skill {
            name,
            description,
            tools: front.tools,
            source,
            dir: real.to_path_buf(),
            file: file_real,
            root: base.to_path_buf(),
        }),
    }
}

fn scan(dir: &Path, base: &Path, source: Source, synced: bool, out: &mut Vec<Candidate>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        let Ok(real) = path.canonicalize() else {
            continue;
        };
        if !real.is_dir() {
            continue;
        }
        if !real.starts_with(base) {
            out.push(left(
                path,
                &name,
                source,
                "a link that leaves the skills folder",
            ));
            continue;
        }
        if std::fs::symlink_metadata(real.join(FILE)).is_err() {
            if synced && name == "synced" {
                scan_synced(&real, base, source, out);
            }
            continue;
        }
        out.push(read_skill(&path, &real, base, source));
    }
}

fn scan_synced(dir: &Path, base: &Path, source: Source, out: &mut Vec<Candidate>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let hidden = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if hidden {
            continue;
        }
        if let Ok(real) = path.canonicalize() {
            if real.is_dir() && real.starts_with(base) {
                scan(&real, base, source, false, out);
            }
        }
    }
}

fn missing(tools: &[String], available: &[String]) -> Vec<String> {
    tools
        .iter()
        .filter(|tool| {
            !available
                .iter()
                .any(|name| name.eq_ignore_ascii_case(tool.as_str()))
        })
        .cloned()
        .collect()
}

pub fn discover(place: &Where, available: &[String]) -> Skills {
    let mut roots = vec![(Source::Home, place.home.join("skills"))];
    if place.project {
        roots.extend([
            (Source::Notchling, place.folder.join(".notchling/skills")),
            (Source::Agents, place.folder.join(".agents/skills")),
            (Source::Claude, place.folder.join(".claude/skills")),
        ]);
    }
    if place.share {
        if let Some(user) = place.user_home {
            roots.push((Source::Shared, user.join(".claude/skills")));
        }
    }
    let mut found = Vec::new();
    for (source, root) in roots {
        let Ok(base) = root.canonicalize() else {
            continue;
        };
        scan(&root, &base, source, source == Source::Shared, &mut found);
    }
    let mut skills = Skills::default();
    let mut taken: HashMap<String, Source> = HashMap::new();
    for candidate in found {
        let Some(skill) = candidate.skill else {
            skills.left_out.push(Left {
                name: candidate.name,
                source: candidate.source,
                dir: candidate.dir,
                reason: candidate.reason.unwrap_or_default(),
            });
            continue;
        };
        let key = skill.name.to_lowercase();
        if let Some(by) = taken.get(&key) {
            skills.left_out.push(Left {
                name: skill.name,
                source: skill.source,
                dir: candidate.dir,
                reason: format!("{} has a skill with this name", by.label()),
            });
            continue;
        }
        taken.insert(key, skill.source);
        let lacking = missing(&skill.tools, available);
        if !lacking.is_empty() {
            skills.left_out.push(Left {
                name: skill.name,
                source: skill.source,
                dir: candidate.dir,
                reason: format!(
                    "it needs {}, which this agent lacks",
                    lacking
                        .iter()
                        .map(|t| format!("the {t} tool"))
                        .collect::<Vec<_>>()
                        .join(" and ")
                ),
            });
            continue;
        }
        skills.active.push(skill);
    }
    skills
        .active
        .sort_by(|a, b| (a.source, &a.name).cmp(&(b.source, &b.name)));
    skills
}

pub struct Index {
    pub text: String,
    pub unlisted: Vec<String>,
}

pub fn budget(window: Option<u64>) -> usize {
    window.map_or(INDEX_MAX, |tokens| {
        let bytes = usize::try_from(tokens).unwrap_or(usize::MAX);
        (bytes.saturating_mul(12) / 100).clamp(INDEX_MIN, INDEX_CAP)
    })
}

pub fn brief(description: &str) -> String {
    let end = description
        .find(". ")
        .map_or(description.len(), |at| at + 1);
    let sentence = &description[..end];
    if sentence.chars().count() <= BRIEF_MAX {
        return sentence.to_string();
    }
    let mut cut: String = sentence.chars().take(BRIEF_MAX - 3).collect();
    cut.push_str("...");
    cut
}

fn first_group(skill: &Skill) -> bool {
    skill.source == Source::Home
}

fn listing(ordered: &[&Skill], cap: usize, room: usize, short: bool) -> (String, Vec<String>) {
    let mut text = String::new();
    let mut unlisted = Vec::new();
    let mut full = false;
    for (n, skill) in ordered.iter().enumerate() {
        let description = if short {
            brief(&skill.description)
        } else {
            skill.description.clone()
        };
        let line = if description.is_empty() {
            format!("- {}\n", skill.name)
        } else {
            format!("- {}: {}\n", skill.name, description)
        };
        if full || n >= cap || text.len() + line.len() > room {
            full = true;
            unlisted.push(skill.name.clone());
            continue;
        }
        text.push_str(&line);
    }
    (text, unlisted)
}

pub fn index(active: &[Skill], small: bool, window: Option<u64>) -> Index {
    let header = "Skills: call the Skill tool with a name to load that skill's instructions.\n";
    if active.is_empty() {
        return Index {
            text: String::new(),
            unlisted: Vec::new(),
        };
    }
    let mut ordered: Vec<&Skill> = active.iter().filter(|s| first_group(s)).collect();
    ordered.extend(active.iter().filter(|s| !first_group(s)));
    let cap = if small { SMALL_MAX } else { usize::MAX };
    let room = budget(window).saturating_sub(header.len());
    let (mut body, mut unlisted) = listing(&ordered, cap, room, small);
    if !small && unlisted.len() > ordered.len().saturating_sub(cap) {
        (body, unlisted) = listing(&ordered, cap, room, true);
    }
    let mut text = format!("{header}{body}");
    if !unlisted.is_empty() {
        text.push_str(&format!(
            "[{} more skills are not listed]\n",
            unlisted.len()
        ));
    }
    Index { text, unlisted }
}

pub fn with_index(system: &str, skills: &Skills, small: bool, window: Option<u64>) -> String {
    let index = index(&skills.active, small, window);
    if index.text.is_empty() {
        return system.to_string();
    }
    format!("{system}\n\n{}", index.text.trim_end())
}

fn home_switch(home: &Path) -> Option<bool> {
    let text = read_limited(&home.join("settings.json")).ok()?;
    serde_json::from_str::<Value>(&text)
        .ok()?
        .get(SHARE_KEY)?
        .as_bool()
}

fn app_switch(data: &Path) -> Option<bool> {
    notchling_engine::settings::Settings::open(&data.join("settings.json"))
        .ok()?
        .get_bool(SETTING_KEY)
}

pub fn sharing(refuse: bool, home: &Path, data: Option<&Path>) -> bool {
    if refuse || home_switch(home) == Some(false) {
        return false;
    }
    data.and_then(app_switch) != Some(false)
}

pub struct Request<'a> {
    pub refuse_shared: bool,
    pub home: &'a Path,
    pub folder: &'a Path,
    pub data: Option<&'a Path>,
    pub project: bool,
}

pub fn load(request: &Request, env: &dyn Env, available: &[String]) -> Skills {
    let user_home = crate::rules::user_home(env);
    discover(
        &Where {
            home: request.home,
            folder: request.folder,
            user_home: user_home.as_deref(),
            share: sharing(request.refuse_shared, request.home, request.data),
            project: request.project,
        },
        available,
    )
}

pub fn rows(skills: &Skills, small: bool, window: Option<u64>) -> Vec<Value> {
    let unlisted = index(&skills.active, small, window).unlisted;
    let mut rows: Vec<Value> = skills
        .active
        .iter()
        .map(|s| {
            let listed = !unlisted.contains(&s.name);
            let mut row = json!({
                "name": s.name,
                "description": s.description,
                "source": s.source.id(),
                "dir": s.dir.display().to_string(),
                "loaded": true,
                "listed": listed,
            });
            if !listed {
                row["reason"] = json!("loadable by name; the list in the prompt is full");
            }
            row
        })
        .collect();
    rows.extend(skills.left_out.iter().map(|l| {
        json!({
            "name": l.name,
            "source": l.source.id(),
            "dir": l.dir.display().to_string(),
            "loaded": false,
            "listed": false,
            "reason": l.reason,
        })
    }));
    rows
}

pub fn lines(skills: &Skills, small: bool, window: Option<u64>) -> Vec<String> {
    rows(skills, small, window)
        .iter()
        .map(|row| {
            let text = |key: &str| row[key].as_str().unwrap_or("").to_string();
            let state = match (row["loaded"].as_bool(), row["listed"].as_bool()) {
                (Some(true), Some(true)) => "listed".to_string(),
                (Some(true), _) => format!("not listed ({})", text("reason")),
                _ => format!("left out ({})", text("reason")),
            };
            crate::display::plain(&format!(
                "{}  {}  {}  {}",
                text("name"),
                text("source"),
                state,
                text("dir")
            ))
        })
        .collect()
}

pub fn strip(text: &str) -> &str {
    split(text).1.trim_start_matches(['\r', '\n'])
}

#[cfg(test)]
#[path = "skills_tests.rs"]
mod tests;
