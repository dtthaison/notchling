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
use notchling_engine::cluster::grant_files_sys::{
    file_refused, is_not_a_folder, Dir, EntryKind, FileRefused,
};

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
    (
        "morning-brief",
        include_str!("../../../data/bots/skills/morning-brief/SKILL.md"),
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
            | '\u{FE00}'..='\u{FE0D}'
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

struct Walk {
    kept: Vec<(String, Vec<u8>)>,
    dropped: Vec<String>,
    seen: usize,
}

fn read_capped(file: std::fs::File, cap: usize) -> io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut out = Vec::new();
    file.take(cap as u64 + 1).read_to_end(&mut out)?;
    Ok(out)
}

pub fn shown_os(name: &std::ffi::OsStr) -> String {
    match name.to_str() {
        Some(text) => text.to_string(),
        None => name
            .as_encoded_bytes()
            .iter()
            .map(|b| match *b {
                0x20..=0x7E if *b != b'\\' => (*b as char).to_string(),
                other => format!("\\x{other:02X}"),
            })
            .collect(),
    }
}

pub fn refused_mark(e: std::io::Error) -> Result<char, SkillError> {
    match file_refused(&e) {
        Some(FileRefused::Link) => Ok('@'),
        Some(FileRefused::NotRegular) => Ok('?'),
        None => Err(e.into()),
    }
}

fn walk(dir: &Dir, prefix: &str, depth: usize, out: &mut Walk) -> Result<(), SkillError> {
    let mut names = dir.names()?;
    names.sort();
    for name in names {
        let rel = format!("{prefix}{}", shown_os(&name));
        if name.to_str().is_none() {
            out.seen += 1;
            out.dropped.push(format!("{rel}?"));
            continue;
        }
        out.seen += 1;
        if out.seen > 200 {
            return Err(SkillError::TooManyFiles);
        }
        let kind = match dir.entry_kind(&name) {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        if kind == EntryKind::Link {
            out.dropped.push(format!("{rel}@"));
        } else if kind == EntryKind::Folder {
            match dir.child(&name, false) {
                Ok(Some(sub)) if depth < 4 => walk(&sub, &format!("{rel}/"), depth + 1, out)?,
                Ok(Some(_)) => out.dropped.push(format!("{rel}/")),
                Ok(None) => {}
                Err(e) if is_not_a_folder(&e) => out.dropped.push(format!("{rel}@")),
                Err(e) => return Err(e.into()),
            }
        } else if kind != EntryKind::File {
            out.dropped.push(format!("{rel}?"));
        } else if !kept(&rel) {
            out.dropped.push(rel);
        } else {
            match dir.open_file(&name) {
                Ok(Some(file)) => {
                    let bytes = read_capped(file, MAX_BYTES)?;
                    if bytes.len() > MAX_BYTES {
                        return Err(SkillError::TooBig);
                    }
                    out.kept.push((rel, bytes));
                }
                Ok(None) => {}
                Err(e) => out.dropped.push(format!("{rel}{}", refused_mark(e)?)),
            }
        }
    }
    Ok(())
}

pub fn read_folder(path: &Path) -> Result<Bundle, SkillError> {
    let root = Dir::open_root(path).map_err(|_| SkillError::BadSource)?;
    read_opened(&root)
}

pub fn read_opened(root: &Dir) -> Result<Bundle, SkillError> {
    let mut found = Walk {
        kept: Vec::new(),
        dropped: Vec::new(),
        seen: 0,
    };
    walk(root, "", 0, &mut found)?;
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
    #[serde(default)]
    cards: Vec<String>,
    bundle: Bundle,
}

impl Staged {
    fn all_cards(self) -> Vec<String> {
        let mut cards = self.cards;
        cards.extend(self.card);
        cards
    }
}

fn read_staged(path: &Path) -> Option<Staged> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Staged>(&b).ok())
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
    let mut cards = read_staged(&path)
        .map(Staged::all_cards)
        .unwrap_or_default();
    if let Some(card) = card.filter(|c| !cards.iter().any(|k| k == c)) {
        cards.push(card.to_string());
    }
    let staged = Staged {
        card: None,
        cards,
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
        let cards = read_staged(&path).map(Staged::all_cards);
        let keep = match cards {
            Some(cards) if !cards.is_empty() => cards.iter().any(|c| live(c)),
            Some(_) => entry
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
    #[serde(default)]
    had: bool,
    #[serde(default)]
    sha: Option<String>,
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
    let ours = intent.install
        && dir.exists()
        && if intent.had {
            p.old.exists()
        } else {
            intent
                .sha
                .as_deref()
                .is_some_and(|sha| read_folder(&dir).is_ok_and(|b| b.sha256() == sha))
        };
    if ours {
        let _ = std::fs::remove_dir_all(&dir);
    }
    if p.old.exists() && !dir.exists() {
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

fn begin(home: &BotHome, st: &BotState, intent: &Intent) -> Result<Paths, SkillError> {
    recover(home, st)?;
    if home.definition_hash()? != st.installed_hash {
        return Err(SkillError::Changed);
    }
    let p = paths(home);
    let bytes = serde_json::to_vec(intent).map_err(|e| SkillError::Io(e.to_string()))?;
    home::write_atomic(&p.intent, &bytes)?;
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
    let dir = skill_dir(home, &bundle.name);
    recover(home, st)?;
    let intent = Intent {
        name: bundle.name.clone(),
        install: true,
        had: dir.exists(),
        sha: Some(bundle.sha256()),
    };
    let p = begin(home, st, &intent)?;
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
    let dir = skill_dir(home, name);
    recover(home, st)?;
    let intent = Intent {
        name: name.to_string(),
        install: false,
        had: dir.exists(),
        sha: None,
    };
    let p = begin(home, st, &intent)?;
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

type Stamp = Vec<(String, u64, u128)>;

fn stamp_into(dir: &Path, prefix: &str, depth: usize, out: &mut Stamp) -> Option<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let meta = std::fs::symlink_metadata(entry.path()).ok()?;
        let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
        let at = meta
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_nanos();
        out.push((rel.clone(), meta.len(), at));
        if out.len() > 200 {
            return None;
        }
        if meta.is_dir() && depth < 4 {
            stamp_into(&entry.path(), &format!("{rel}/"), depth + 1, out)?;
        }
    }
    Some(())
}

fn stamp(dir: &Path) -> Option<Stamp> {
    let mut out = Vec::new();
    stamp_into(dir, "", 0, &mut out)?;
    Some(out)
}

type OriginCache = std::collections::HashMap<(String, String), (Stamp, bool)>;

fn origin_cache() -> &'static std::sync::Mutex<OriginCache> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<OriginCache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn own_origin_changed(row: &Row) -> bool {
    let key = (row.origin.clone(), row.sha256.clone());
    let now = stamp(Path::new(&row.origin));
    if let (Some(now), Ok(cache)) = (now.as_ref(), origin_cache().lock()) {
        if let Some((seen, changed)) = cache.get(&key) {
            if seen == now {
                return *changed;
            }
        }
    }
    let changed = read_folder(Path::new(&row.origin)).map_or(true, |b| b.sha256() != row.sha256);
    if let (Some(now), Ok(mut cache)) = (now, origin_cache().lock()) {
        if cache.len() > 512 {
            cache.clear();
        }
        cache.insert(key, (now, changed));
    }
    changed
}

pub fn origin_changed(row: &Row) -> bool {
    match row.source.as_str() {
        "own" => own_origin_changed(row),
        "builtin" => builtin(&row.name).is_none_or(|b| b.sha256() != row.sha256),
        _ => false,
    }
}

pub const QUOTE_WIDTH: usize = 72;

fn escaped_line(line: &str) -> Vec<char> {
    line.chars()
        .flat_map(|c| match c {
            '\t' => "    ".chars().collect::<Vec<_>>(),
            c if invisible(c) => format!("\\u{{{:04X}}}", c as u32).chars().collect(),
            c => vec![c],
        })
        .collect()
}

pub fn escaped(text: &str) -> String {
    text.lines()
        .map(|l| escaped_line(l).into_iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn quoted(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let shown = escaped_line(line);
        if shown.is_empty() {
            out.push_str("    \u{2502}\n");
            continue;
        }
        for (i, part) in shown.chunks(QUOTE_WIDTH).enumerate() {
            out.push_str(if i == 0 {
                "    \u{2502} "
            } else {
                "    \u{2506} "
            });
            out.extend(part);
            out.push('\n');
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardPart {
    Line(String),
    Quote(String),
}

pub fn card_parts(bot: &str, bundle: &Bundle, replaced: Option<&Bundle>) -> Vec<CardPart> {
    use notchling_locale::consent as words;
    let mut out = Vec::new();
    if !bundle.dropped.is_empty() {
        let names: Vec<String> = bundle.dropped.iter().map(|n| shown_name(n)).collect();
        out.push(CardPart::Line(words::bots_skill_left_out(
            &names.join(", "),
        )));
    }
    out.push(CardPart::Line(words::bots_skill_sha(&bundle.sha256())));
    match replaced {
        Some(old) => {
            out.push(CardPart::Line(words::bots_skill_replaces(
                &shown_name(&bundle.name),
                bot,
            )));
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
                out.push(CardPart::Quote(
                    notchling_engine::cost_profile::diff::unified(
                        &shown_name(name),
                        &text_of(old),
                        &text_of(bundle),
                    ),
                ));
            }
        }
        None => {
            for (name, text) in &bundle.files {
                out.push(CardPart::Line(words::bots_skill_file(&shown_name(name))));
                out.push(CardPart::Quote(text.clone()));
            }
        }
    }
    out
}

pub fn card_text(bot: &str, bundle: &Bundle, replaced: Option<&Bundle>) -> String {
    parts_text(&card_parts(bot, bundle, replaced))
}

pub fn parts_text(parts: &[CardPart]) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            CardPart::Line(line) => {
                out.push_str(line);
                out.push('\n');
            }
            CardPart::Quote(text) => out.push_str(&quoted(text)),
        }
    }
    out
}
