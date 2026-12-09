use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Path, PathBuf};

use super::def::valid_slug;
use super::home::{self, hex, BotHome};
use super::memory::history_dir;
use super::state::BotState;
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

pub fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{3164}'
            | '\u{FFA0}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}')
}

fn hidden(c: char) -> bool {
    if c == '\n' || c == '\t' || c == '\r' {
        return false;
    }
    invisible(c)
}

pub fn shown_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if invisible(c) {
                format!("\\u{{{:04X}}}", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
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
    if name.chars().any(invisible) {
        return false;
    }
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

#[cfg(unix)]
fn open_plain(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
fn open_plain(path: &Path) -> io::Result<std::fs::File> {
    std::fs::File::open(path)
}

#[cfg(unix)]
fn is_link_error(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::ELOOP)
}

#[cfg(not(unix))]
fn is_link_error(_e: &io::Error) -> bool {
    false
}

enum Read {
    Text(Vec<u8>),
    Link,
    Special,
}

fn read_capped(path: &Path, cap: usize) -> io::Result<Read> {
    use std::io::Read as _;
    let file = match open_plain(path) {
        Ok(f) => f,
        Err(e) if is_link_error(&e) => return Ok(Read::Link),
        Err(e) => return Err(e),
    };
    if !file.metadata()?.is_file() {
        return Ok(Read::Special);
    }
    let mut out = Vec::new();
    file.take(cap as u64 + 1).read_to_end(&mut out)?;
    Ok(Read::Text(out))
}

struct Walk {
    kept: Vec<(String, Vec<u8>)>,
    dropped: Vec<String>,
    seen: usize,
}

fn walk(root: &Path, dir: &Path, out: &mut Walk) -> Result<(), SkillError> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let rel = entry
            .path()
            .strip_prefix(root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        out.seen += 1;
        if out.seen > 200 {
            return Err(SkillError::TooManyFiles);
        }
        if kind.is_symlink() {
            out.dropped.push(format!("{rel}@"));
        } else if kind.is_dir() {
            walk(root, &entry.path(), out)?;
        } else if !kind.is_file() {
            out.dropped.push(format!("{rel}?"));
        } else if !kept(&rel) {
            out.dropped.push(rel);
        } else {
            match read_capped(&entry.path(), MAX_BYTES)? {
                Read::Text(bytes) if bytes.len() > MAX_BYTES => return Err(SkillError::TooBig),
                Read::Text(bytes) => out.kept.push((rel, bytes)),
                Read::Link => out.dropped.push(format!("{rel}@")),
                Read::Special => out.dropped.push(format!("{rel}?")),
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
    let mut found = Walk {
        kept: Vec::new(),
        dropped: Vec::new(),
        seen: 0,
    };
    walk(path, path, &mut found)?;
    let mut bundle = from_files(found.kept)?;
    bundle.dropped.extend(found.dropped);
    bundle.dropped.sort();
    Ok(bundle)
}

pub fn staged_dir(data: &Path, home: &BotHome) -> PathBuf {
    history_dir(data, home).join("skills-staged")
}

pub fn staged_path(data: &Path, home: &BotHome, sha: &str) -> PathBuf {
    staged_dir(data, home).join(format!("{sha}.json"))
}

pub const MAX_STAGED: usize = 20;
pub const STAGED_ORPHAN_MS: u128 = 60 * 60 * 1000;

#[derive(Serialize, Deserialize)]
struct Staged {
    #[serde(default)]
    card: Option<String>,
    bundle: Bundle,
}

pub fn load_rows(store: &BotStore, home: &BotHome) -> Result<Vec<Row>, SkillError> {
    store
        .load_skills(home.organization(), home.bot())
        .map_err(|e| SkillError::Io(e.to_string()))
}

pub fn stage(
    data: &Path,
    home: &BotHome,
    bundle: &Bundle,
    card: Option<&str>,
) -> Result<String, SkillError> {
    let sha = bundle.sha256();
    let path = staged_path(data, home, &sha);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let staged = Staged {
        card: card.map(str::to_string),
        bundle: bundle.clone(),
    };
    let bytes = serde_json::to_vec(&staged).map_err(|e| SkillError::Io(e.to_string()))?;
    home::write_atomic(&path, &bytes)?;
    Ok(sha)
}

pub fn staged_count(data: &Path, home: &BotHome) -> usize {
    std::fs::read_dir(staged_dir(data, home))
        .map(|d| d.filter_map(Result::ok).count())
        .unwrap_or(0)
}

pub fn sweep_staged(
    data: &Path,
    home: &BotHome,
    live: impl Fn(&str) -> bool,
) -> Result<Vec<String>, SkillError> {
    let dir = staged_dir(data, home);
    let entries = match std::fs::read_dir(&dir) {
        Ok(d) => d,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut gone = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let parsed = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Staged>(&b).ok());
        let keep = match parsed.as_ref().map(|s| s.card.as_deref()) {
            Some(Some(card)) => live(card),
            Some(None) => entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_millis() < STAGED_ORPHAN_MS),
            None => false,
        };
        if !keep {
            std::fs::remove_file(&path)?;
            gone.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    gone.sort();
    Ok(gone)
}

pub fn take_staged(data: &Path, home: &BotHome, sha: &str) -> Result<Bundle, SkillError> {
    if sha.len() != 64 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(SkillError::NotFound);
    }
    let bytes = std::fs::read(staged_path(data, home, sha)).map_err(|_| SkillError::NotFound)?;
    let staged: Staged = serde_json::from_slice(&bytes).map_err(|_| SkillError::Changed)?;
    let raw = staged
        .bundle
        .files
        .iter()
        .map(|(n, t)| (n.clone(), t.as_bytes().to_vec()))
        .collect();
    let mut checked = from_files(raw)?;
    checked.dropped = staged.bundle.dropped;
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

pub const INTENT_FILE: &str = ".skills-intent.json";
const FRESH: &str = ".skills-fresh";
const OLD: &str = ".skills-old";

#[derive(Serialize, Deserialize)]
struct Intent {
    name: String,
    install: bool,
}

struct Paths {
    intent: PathBuf,
    fresh: PathBuf,
    old: PathBuf,
}

fn paths(home: &BotHome) -> Paths {
    Paths {
        intent: home.root().join(INTENT_FILE),
        fresh: home.root().join(FRESH),
        old: home.root().join(OLD),
    }
}

fn clear(p: &Paths) {
    let _ = std::fs::remove_dir_all(&p.fresh);
    let _ = std::fs::remove_dir_all(&p.old);
    let _ = std::fs::remove_file(&p.intent);
}

fn roll_back(home: &BotHome, p: &Paths, intent: &Intent) {
    let dir = skill_dir(home, &intent.name);
    if intent.install && !p.fresh.exists() && dir.exists() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    if p.old.exists() {
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::rename(&p.old, &dir);
    }
    clear(p);
}

pub fn recover(home: &BotHome, st: &BotState) -> Result<bool, SkillError> {
    let p = paths(home);
    let intent = std::fs::read(&p.intent)
        .ok()
        .and_then(|b| serde_json::from_slice::<Intent>(&b).ok())
        .filter(|i| valid_slug(&i.name, MAX_NAME));
    let Some(intent) = intent else {
        clear(&p);
        return Ok(false);
    };
    if home.definition_hash()? == st.installed_hash {
        clear(&p);
        return Ok(false);
    }
    roll_back(home, &p, &intent);
    Ok(true)
}

fn begin(home: &BotHome, st: &BotState, name: &str, install: bool) -> Result<Paths, SkillError> {
    recover(home, st)?;
    if home.definition_hash()? != st.installed_hash {
        return Err(SkillError::Changed);
    }
    let p = paths(home);
    let intent = serde_json::to_vec(&Intent {
        name: name.to_string(),
        install,
    })
    .map_err(|e| SkillError::Io(e.to_string()))?;
    home::write_atomic(&p.intent, &intent)?;
    Ok(p)
}

fn commit(
    store: &BotStore,
    home: &BotHome,
    st: &mut BotState,
    rows: &[Row],
) -> Result<(), SkillError> {
    let hash = home.definition_hash()?;
    store
        .commit_skills(home.organization(), home.bot(), rows, &hash)
        .map_err(|e| SkillError::Io(e.to_string()))?;
    st.installed_hash = hash;
    Ok(())
}

pub fn install(
    store: &BotStore,
    (home, st): (&BotHome, &mut BotState),
    bundle: &Bundle,
    origin: &Origin<'_>,
) -> Result<Row, SkillError> {
    let mut rows = load_rows(store, home)?;
    let replacing = rows.iter().any(|r| r.name == bundle.name);
    if !replacing && rows.len() >= MAX_SKILLS {
        return Err(SkillError::Full);
    }
    let p = begin(home, st, &bundle.name, true)?;
    let intent = Intent {
        name: bundle.name.clone(),
        install: true,
    };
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
    rows.retain(|r| r.name != row.name);
    rows.push(row.clone());
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    let dir = skill_dir(home, &bundle.name);
    let done = (|| -> Result<(), SkillError> {
        write_dir(&p.fresh, bundle)?;
        std::fs::create_dir_all(home.root().join("skills"))?;
        if dir.exists() {
            std::fs::rename(&dir, &p.old)?;
        }
        std::fs::rename(&p.fresh, &dir)?;
        commit(store, home, st, &rows)
    })();
    match done {
        Ok(()) => {
            clear(&p);
            Ok(row)
        }
        Err(e) => {
            roll_back(home, &p, &intent);
            Err(e)
        }
    }
}

pub fn remove(
    store: &BotStore,
    (home, st): (&BotHome, &mut BotState),
    name: &str,
) -> Result<Row, SkillError> {
    let mut rows = load_rows(store, home)?;
    let at = rows
        .iter()
        .position(|r| r.name == name)
        .ok_or(SkillError::NotFound)?;
    let row = rows.remove(at);
    let p = begin(home, st, name, false)?;
    let intent = Intent {
        name: name.to_string(),
        install: false,
    };
    let dir = skill_dir(home, name);
    let done = (|| -> Result<(), SkillError> {
        if dir.exists() {
            std::fs::rename(&dir, &p.old)?;
        }
        commit(store, home, st, &rows)
    })();
    match done {
        Ok(()) => {
            clear(&p);
            Ok(row)
        }
        Err(e) => {
            roll_back(home, &p, &intent);
            Err(e)
        }
    }
}

pub fn set_enabled(
    store: &BotStore,
    home: &BotHome,
    name: &str,
    enabled: bool,
) -> Result<Row, SkillError> {
    let found = store
        .set_skill_enabled(home.organization(), home.bot(), name, enabled)
        .map_err(|e| SkillError::Io(e.to_string()))?;
    if !found {
        return Err(SkillError::NotFound);
    }
    load_rows(store, home)?
        .into_iter()
        .find(|r| r.name == name)
        .ok_or(SkillError::NotFound)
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

fn indented(text: &str) -> String {
    text.lines()
        .map(|l| format!("    {l}\n"))
        .collect::<String>()
}

pub fn card_text(bot: &str, bundle: &Bundle, replaced: Option<&Bundle>) -> String {
    use notchling_locale::consent as words;
    let mut out = String::new();
    if !bundle.dropped.is_empty() {
        let names: Vec<String> = bundle.dropped.iter().map(|n| shown_name(n)).collect();
        out.push_str(&words::bots_skill_left_out(&names.join(", ")));
        out.push('\n');
    }
    out.push_str(&words::bots_skill_sha(&bundle.sha256()));
    out.push('\n');
    match replaced {
        Some(old) => {
            out.push_str(&words::bots_skill_replaces(&shown_name(&bundle.name), bot));
            out.push('\n');
            let mut names: Vec<&String> = bundle
                .files
                .iter()
                .chain(old.files.iter())
                .map(|(n, _)| n)
                .collect();
            names.sort();
            names.dedup();
            for name in names {
                let text_of = |b: &Bundle| {
                    b.files
                        .iter()
                        .find(|(n, _)| n == name)
                        .map(|(_, t)| t.clone())
                        .unwrap_or_default()
                };
                let diff = crate::cost_profile::diff::unified(
                    &shown_name(name),
                    &text_of(old),
                    &text_of(bundle),
                );
                out.push_str(&indented(&diff));
            }
        }
        None => {
            for (name, text) in &bundle.files {
                out.push_str(&words::bots_skill_file(&shown_name(name)));
                out.push('\n');
                out.push_str(&indented(text));
            }
        }
    }
    out
}
