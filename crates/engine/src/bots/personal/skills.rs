use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

use super::def::valid_slug;
use super::home::{self, hex, BotHome};
use super::memory::history_dir;
use super::state::{self, BotState};
use super::PersonalError;
use crate::bots::store::BotStore;

pub const MAX_SKILLS: usize = 40;
pub const MAX_NAME: usize = 64;
pub const MAX_SKILL_MD: usize = 20_000;
pub const MAX_REFERENCE: usize = 50_000;
pub const MAX_FILES: usize = 10;
pub const MAX_BYTES: usize = 200 * 1024;
pub const INDEX_LINE: usize = 300;
pub const INDEX_TOTAL: usize = 4_000;
pub const SKILL_FILE: &str = "SKILL.md";
pub const HEADINGS: &[&str] = &["When to use", "When not to use", "Red flags"];

pub const BUILTIN: &[(&str, &str)] = &[
    (
        "brief",
        include_str!("../../../data/bots/skills/brief/SKILL.md"),
    ),
    (
        "check-my-work",
        include_str!("../../../data/bots/skills/check-my-work/SKILL.md"),
    ),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkillError {
    Name,
    NoSkillFile,
    FrontMatter,
    Hidden(String),
    TooLong(String),
    TooManyFiles,
    TooBig,
    Secret(String),
    Vault(String),
    Full,
    NotFound,
    Changed,
    BadSource,
    Io(String),
}

impl SkillError {
    pub fn code(&self) -> &'static str {
        match self {
            SkillError::Name => "skill_name",
            SkillError::NoSkillFile => "skill_no_skill_md",
            SkillError::FrontMatter => "skill_front_matter",
            SkillError::Hidden(_) => "skill_hidden_characters",
            SkillError::TooLong(_) => "skill_too_long",
            SkillError::TooManyFiles => "skill_too_many_files",
            SkillError::TooBig => "skill_too_big",
            SkillError::Secret(_) => "skill_secret",
            SkillError::Vault(_) => "skill_vault_reference",
            SkillError::Full => "skills_full",
            SkillError::NotFound => "skill_not_found",
            SkillError::Changed => "skill_changed",
            SkillError::BadSource => "skill_source",
            SkillError::Io(_) => "io",
        }
    }

    pub fn file(&self) -> Option<&str> {
        match self {
            SkillError::Hidden(f)
            | SkillError::TooLong(f)
            | SkillError::Secret(f)
            | SkillError::Vault(f) => Some(f),
            _ => None,
        }
    }
}

impl From<io::Error> for SkillError {
    fn from(e: io::Error) -> SkillError {
        SkillError::Io(e.to_string())
    }
}

impl From<PersonalError> for SkillError {
    fn from(e: PersonalError) -> SkillError {
        match e {
            PersonalError::Changed => SkillError::Changed,
            other => SkillError::Io(other.code().to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub name: String,
    pub description: String,
    pub files: Vec<(String, String)>,
    #[serde(default)]
    pub dropped: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

impl Bundle {
    pub fn sha256(&self) -> String {
        sha_of(&self.files)
    }

    pub fn size(&self) -> usize {
        self.files.iter().map(|(_, t)| t.len()).sum()
    }

    pub fn skill_md(&self) -> &str {
        self.files
            .iter()
            .find(|(n, _)| n == SKILL_FILE)
            .map(|(_, t)| t.as_str())
            .unwrap_or("")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub name: String,
    pub description: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub origin: String,
    pub sha256: String,
    pub size: usize,
    pub at: i64,
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    pub enabled: bool,
}

pub struct Origin<'a> {
    pub source: &'a str,
    pub origin: &'a str,
    pub by: &'a str,
    pub card: Option<&'a str>,
    pub now: i64,
}

fn sha_of(files: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = files.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut h = Sha256::new();
    h.update(b"bot-skill-v1\0");
    for (name, text) in sorted {
        h.update(name.as_bytes());
        h.update(b"\0");
        h.update((text.len() as u64).to_le_bytes());
        h.update(text.as_bytes());
    }
    hex(&h.finalize())
}

fn hidden(c: char) -> bool {
    if c == '\n' || c == '\t' || c == '\r' {
        return false;
    }
    c.is_control()
        || matches!(c,
            '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
            | '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{E0000}'..='\u{E007F}')
}

pub fn front_matter(text: &str) -> Result<(String, String), SkillError> {
    let rest = text.strip_prefix("---\n").ok_or(SkillError::FrontMatter)?;
    let end = rest.find("\n---").ok_or(SkillError::FrontMatter)?;
    let (mut name, mut description) = (None, None);
    for line in rest[..end].lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
        match k.trim() {
            "name" => name = Some(v),
            "description" => description = Some(v),
            _ => {}
        }
    }
    match (name, description) {
        (Some(n), Some(d)) if !d.is_empty() => Ok((n, d)),
        _ => Err(SkillError::FrontMatter),
    }
}

fn kept(name: &str) -> bool {
    name == SKILL_FILE
        || name
            .strip_prefix("references/")
            .is_some_and(|f| !f.contains('/') && f.ends_with(".md") && !f.starts_with('.'))
}

pub fn from_files(raw: Vec<(String, Vec<u8>)>) -> Result<Bundle, SkillError> {
    let mut files = Vec::new();
    let mut dropped = Vec::new();
    for (name, bytes) in raw {
        match (kept(&name), String::from_utf8(bytes)) {
            (true, Ok(text)) => files.push((name, text)),
            _ => dropped.push(name),
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    dropped.sort();
    let skill = files
        .iter()
        .find(|(n, _)| n == SKILL_FILE)
        .map(|(_, t)| t.clone())
        .ok_or(SkillError::NoSkillFile)?;
    let (name, description) = front_matter(&skill)?;
    if !valid_slug(&name, MAX_NAME) {
        return Err(SkillError::Name);
    }
    if files.len() > MAX_FILES {
        return Err(SkillError::TooManyFiles);
    }
    if files.iter().map(|(_, t)| t.len()).sum::<usize>() > MAX_BYTES {
        return Err(SkillError::TooBig);
    }
    for (file, text) in &files {
        let cap = if file == SKILL_FILE {
            MAX_SKILL_MD
        } else {
            MAX_REFERENCE
        };
        if text.chars().count() > cap {
            return Err(SkillError::TooLong(file.clone()));
        }
        if text.chars().any(hidden) {
            return Err(SkillError::Hidden(file.clone()));
        }
        if text.to_ascii_lowercase().contains("vault:") {
            return Err(SkillError::Vault(file.clone()));
        }
        if crate::bots::outputs_scan::mask(text).1 > 0 {
            return Err(SkillError::Secret(file.clone()));
        }
    }
    let warnings = HEADINGS
        .iter()
        .filter(|h| {
            !skill.lines().any(|l| {
                l.trim_start_matches('#').trim().eq_ignore_ascii_case(h) && l.starts_with('#')
            })
        })
        .map(|h| format!("missing heading: {h}"))
        .collect();
    Ok(Bundle {
        name,
        description,
        files,
        dropped,
        warnings,
    })
}

pub fn builtin(name: &str) -> Option<Bundle> {
    BUILTIN
        .iter()
        .find(|(n, _)| *n == name)
        .and_then(|(_, text)| {
            from_files(vec![(SKILL_FILE.to_string(), text.as_bytes().to_vec())]).ok()
        })
}

fn walk(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
    seen: &mut usize,
) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let rel = entry
            .path()
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        *seen += 1;
        if *seen > 200 {
            return Err(io::Error::other("too many files"));
        }
        if kind.is_symlink() {
            out.push((format!("{rel}@"), Vec::new()));
        } else if kind.is_dir() {
            walk(root, &entry.path(), out, seen)?;
        } else if kind.is_file() {
            let len = entry.metadata()?.len() as usize;
            if kept(&rel) && len <= MAX_BYTES {
                out.push((rel, std::fs::read(entry.path())?));
            } else {
                out.push((rel, vec![0xff]));
            }
        }
    }
    Ok(())
}

pub fn read_folder(path: &Path) -> Result<Bundle, SkillError> {
    let meta = std::fs::symlink_metadata(path).map_err(|_| SkillError::BadSource)?;
    if !meta.is_dir() {
        return Err(SkillError::BadSource);
    }
    let mut raw = Vec::new();
    let mut seen = 0;
    walk(path, path, &mut raw, &mut seen).map_err(|e| match e.kind() {
        io::ErrorKind::Other => SkillError::TooManyFiles,
        _ => SkillError::Io(e.to_string()),
    })?;
    from_files(raw)
}

pub fn rows_path(data: &Path, home: &BotHome) -> PathBuf {
    history_dir(data, home).join("skills.json")
}

pub fn staged_path(data: &Path, home: &BotHome, sha: &str) -> PathBuf {
    history_dir(data, home)
        .join("skills-staged")
        .join(format!("{sha}.json"))
}

pub fn load_rows(data: &Path, home: &BotHome) -> Result<Vec<Row>, SkillError> {
    match std::fs::read(rows_path(data, home)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| SkillError::Io(e.to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

fn save_rows(data: &Path, home: &BotHome, rows: &[Row]) -> Result<(), SkillError> {
    let path = rows_path(data, home);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = serde_json::to_vec_pretty(rows).map_err(|e| SkillError::Io(e.to_string()))?;
    home::write_atomic(&path, &bytes)?;
    Ok(())
}

pub fn stage(data: &Path, home: &BotHome, bundle: &Bundle) -> Result<String, SkillError> {
    let sha = bundle.sha256();
    let path = staged_path(data, home, &sha);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = serde_json::to_vec(bundle).map_err(|e| SkillError::Io(e.to_string()))?;
    home::write_atomic(&path, &bytes)?;
    Ok(sha)
}

pub fn take_staged(data: &Path, home: &BotHome, sha: &str) -> Result<Bundle, SkillError> {
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(SkillError::NotFound);
    }
    let bytes = std::fs::read(staged_path(data, home, sha)).map_err(|_| SkillError::NotFound)?;
    let bundle: Bundle = serde_json::from_slice(&bytes).map_err(|_| SkillError::Changed)?;
    let raw = bundle
        .files
        .iter()
        .map(|(n, t)| (n.clone(), t.as_bytes().to_vec()))
        .collect();
    let mut checked = from_files(raw)?;
    checked.dropped = bundle.dropped;
    if checked.sha256() != sha {
        return Err(SkillError::Changed);
    }
    Ok(checked)
}

fn skill_dir(home: &BotHome, name: &str) -> PathBuf {
    home.root().join("skills").join(name)
}

fn write_dir(dir: &Path, bundle: &Bundle) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, text) in &bundle.files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text.as_bytes())?;
    }
    Ok(())
}

fn repin(store: &BotStore, home: &BotHome, st: &mut BotState) -> Result<(), SkillError> {
    let mut next = st.clone();
    next.installed_hash = home.definition_hash()?;
    state::save(store, home, &next)?;
    *st = next;
    Ok(())
}

pub fn install(
    store: &BotStore,
    data: &Path,
    (home, st): (&BotHome, &mut BotState),
    bundle: &Bundle,
    origin: &Origin<'_>,
) -> Result<Row, SkillError> {
    if home.definition_hash()? != st.installed_hash {
        return Err(SkillError::Changed);
    }
    let mut rows = load_rows(data, home)?;
    let replacing = rows.iter().any(|r| r.name == bundle.name);
    if !replacing && rows.len() >= MAX_SKILLS {
        return Err(SkillError::Full);
    }
    let dir = skill_dir(home, &bundle.name);
    let fresh = home.root().join(format!(
        ".skill-{}{}{}",
        bundle.name,
        home::STAGING_MARK,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&fresh);
    write_dir(&fresh, bundle)?;
    let old = home
        .root()
        .join(format!(".skill-{}.old-{}", bundle.name, std::process::id()));
    let _ = std::fs::remove_dir_all(&old);
    std::fs::create_dir_all(home.root().join("skills"))?;
    if dir.exists() {
        std::fs::rename(&dir, &old)?;
    }
    if let Err(e) = std::fs::rename(&fresh, &dir) {
        if old.exists() {
            let _ = std::fs::rename(&old, &dir);
        }
        let _ = std::fs::remove_dir_all(&fresh);
        return Err(e.into());
    }
    let row = Row {
        name: bundle.name.clone(),
        description: bundle.description.clone(),
        source: origin.source.to_string(),
        origin: origin.origin.to_string(),
        sha256: bundle.sha256(),
        size: bundle.size(),
        at: origin.now,
        by: origin.by.to_string(),
        card: origin.card.map(str::to_string),
        enabled: true,
    };
    let before = rows.clone();
    rows.retain(|r| r.name != row.name);
    rows.push(row.clone());
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    let saved = save_rows(data, home, &rows).and_then(|()| repin(store, home, st));
    if let Err(e) = saved {
        let _ = std::fs::remove_dir_all(&dir);
        if old.exists() {
            let _ = std::fs::rename(&old, &dir);
        }
        let _ = save_rows(data, home, &before);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(row)
}

pub fn remove(
    store: &BotStore,
    data: &Path,
    (home, st): (&BotHome, &mut BotState),
    name: &str,
) -> Result<Row, SkillError> {
    if home.definition_hash()? != st.installed_hash {
        return Err(SkillError::Changed);
    }
    let mut rows = load_rows(data, home)?;
    let at = rows
        .iter()
        .position(|r| r.name == name)
        .ok_or(SkillError::NotFound)?;
    let row = rows.remove(at);
    let dir = skill_dir(home, name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    save_rows(data, home, &rows)?;
    repin(store, home, st)?;
    Ok(row)
}

pub fn set_enabled(
    data: &Path,
    home: &BotHome,
    name: &str,
    enabled: bool,
) -> Result<Row, SkillError> {
    let mut rows = load_rows(data, home)?;
    let row = rows
        .iter_mut()
        .find(|r| r.name == name)
        .ok_or(SkillError::NotFound)?;
    row.enabled = enabled;
    let out = row.clone();
    save_rows(data, home, &rows)?;
    Ok(out)
}

pub fn read_installed(home: &BotHome, row: &Row) -> Result<Bundle, SkillError> {
    if !valid_slug(&row.name, MAX_NAME) {
        return Err(SkillError::Name);
    }
    let bundle = read_folder(&skill_dir(home, &row.name))?;
    if bundle.sha256() != row.sha256 || !bundle.dropped.is_empty() {
        return Err(SkillError::Changed);
    }
    Ok(bundle)
}

pub fn index(rows: &[Row]) -> String {
    let mut out = String::new();
    for row in rows.iter().filter(|r| r.enabled) {
        let line: String = format!("- {}: {}", row.name, row.description)
            .chars()
            .filter(|c| !c.is_control())
            .take(INDEX_LINE)
            .collect();
        if out.chars().count() + line.chars().count() + 1 > INDEX_TOTAL {
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

pub fn origin_changed(row: &Row) -> bool {
    match row.source.as_str() {
        "own" => read_folder(Path::new(&row.origin)).map_or(true, |b| b.sha256() != row.sha256),
        "builtin" => builtin(&row.name).is_none_or(|b| b.sha256() != row.sha256),
        _ => false,
    }
}
