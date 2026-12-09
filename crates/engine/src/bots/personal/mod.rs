pub mod def;
pub mod home;
pub mod journal;
pub mod memory;
pub mod soul;
pub mod state;
pub mod turns;

#[cfg(test)]
mod def_tests;
#[cfg(test)]
mod home_tests;
#[cfg(test)]
mod journal_tests;
#[cfg(test)]
mod memory_tests;
#[cfg(test)]
mod soul_tests;
#[cfg(test)]
mod turns_tests;

use sha2::{Digest, Sha256};
use std::path::Path;

use crate::bots::store::BotStore;

pub use def::{DefError, Definition};
pub use home::BotHome;
pub use soul::{Soul, SoulError};
pub use state::{BotState, SoulVersion};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersonalError {
    Def(DefError),
    Soul(SoulError),
    Home,
    NotInstalled,
    Exists,
    NameMismatch,
    Changed,
    Paused,
    NoVersion,
    NotBroken,
    Io(String),
}

impl PersonalError {
    pub fn code(&self) -> &'static str {
        match self {
            PersonalError::Def(e) => e.code(),
            PersonalError::Soul(e) => e.code(),
            PersonalError::Home => "bot_name",
            PersonalError::NotInstalled => "bot_not_found",
            PersonalError::Exists => "bot_exists",
            PersonalError::NameMismatch => "def_name_mismatch",
            PersonalError::Changed => "bot_files_changed",
            PersonalError::Paused => "bot_paused",
            PersonalError::NoVersion => "soul_version_not_found",
            PersonalError::NotBroken => "bot_not_broken",
            PersonalError::Io(_) => "io",
        }
    }
}

impl From<std::io::Error> for PersonalError {
    fn from(e: std::io::Error) -> PersonalError {
        PersonalError::Io(e.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pins {
    pub definition_hash: String,
    pub soul_version: u32,
    pub config_hash: String,
}

pub struct Install<'a> {
    pub definition: &'a str,
    pub soul: &'a str,
    pub by: &'a str,
    pub now: i64,
    pub reserved: &'a [String],
}

pub const FRAME: &str = include_str!("../../../data/bots/frame.md");
pub const GENERATED: &[&str] = &["CLAUDE.md", "AGENTS.md"];

pub fn generated(soul_text: &str) -> String {
    let body = soul_text
        .strip_prefix("---\n")
        .and_then(|rest| rest.find("\n---").map(|end| &rest[end + 4..]))
        .unwrap_or(soul_text)
        .trim();
    format!("{}\n# Who you are\n\n{}\n", FRAME.trim_end(), body)
}

pub fn write_generated(home: &BotHome) -> Result<bool, PersonalError> {
    let want = generated(&read_soul(home)?);
    let mut wrote = false;
    for name in GENERATED {
        let path = home.file(name);
        let same = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file())
            && std::fs::read_to_string(&path).is_ok_and(|t| t == want);
        if !same {
            let _ = std::fs::remove_file(&path);
            home::write_atomic(&path, want.as_bytes())?;
            wrote = true;
        }
    }
    Ok(wrote)
}

pub fn home_for(data: &Path, organization: &str, bot: &str) -> Result<BotHome, PersonalError> {
    BotHome::new(data, &canonical_org(organization), bot).map_err(|_| PersonalError::Home)
}

pub fn canonical_org(organization: &str) -> String {
    let t = organization.trim();
    if t.eq_ignore_ascii_case(crate::organizations::PERSONAL_NAME) {
        crate::organizations::PERSONAL_ID.to_string()
    } else {
        t.to_string()
    }
}

fn read_soul(home: &BotHome) -> Result<String, PersonalError> {
    Ok(std::fs::read_to_string(home.file(home::SOUL_FILE))?)
}

fn avatar_bytes(home: &BotHome, soul: &Soul) -> Option<Vec<u8>> {
    match soul.avatar.as_deref() {
        Some(soul::AVATAR_PATH) => std::fs::read(home.file(soul::AVATAR_PATH)).ok(),
        _ => None,
    }
}

pub fn install(
    store: &BotStore,
    data: &Path,
    req: &Install<'_>,
) -> Result<(BotHome, BotState), PersonalError> {
    let def = def::parse(req.definition).map_err(PersonalError::Def)?;
    let parsed = soul::parse(req.soul, req.reserved).map_err(PersonalError::Soul)?;
    let home = home_for(data, &def.organization, &def.name)?;
    if state::load(store, &home)?.is_some() {
        return Err(PersonalError::Exists);
    }
    if std::fs::symlink_metadata(home.root()).is_ok() {
        let st = adopt(store, &home, req)?;
        return Ok((home, st));
    }
    let staged = home.staged();
    let laid = lay_down(&staged, req, &parsed).and_then(|st| {
        state::save(store, &home, &st)?;
        Ok(st)
    });
    let st = match laid {
        Ok(st) => st,
        Err(e) => return Err(undo_stage(&staged, e)),
    };
    if let Err(moved) = std::fs::rename(staged.root(), home.root()) {
        let e = PersonalError::Io(moved.to_string());
        if let Err(row) = store.remove_personal(home.organization(), home.bot()) {
            return Err(undo_stage(
                &staged,
                PersonalError::Io(format!("{moved}; row: {row}")),
            ));
        }
        return Err(undo_stage(&staged, e));
    }
    Ok((home, st))
}

fn undo_stage(staged: &BotHome, e: PersonalError) -> PersonalError {
    match std::fs::remove_dir_all(staged.root()) {
        Ok(()) => e,
        Err(gone) if gone.kind() == std::io::ErrorKind::NotFound => e,
        Err(gone) => PersonalError::Io(format!("{e:?}; cleanup: {gone}")),
    }
}

fn adopt(store: &BotStore, home: &BotHome, req: &Install<'_>) -> Result<BotState, PersonalError> {
    if !home.exists() {
        return Err(PersonalError::Exists);
    }
    definition(home).map_err(|_| PersonalError::Exists)?;
    let text = read_soul(home)?;
    let parsed = soul::parse(&text, req.reserved).map_err(|_| PersonalError::Exists)?;
    write_generated(home)?;
    let mut st = BotState {
        installed_hash: home.definition_hash()?,
        installed_at: req.now,
        installed_by: req.by.to_string(),
        paused: false,
        soul: Vec::new(),
    };
    st.push_soul(SoulVersion {
        n: 0,
        sha256: soul::sha256(&text, avatar_bytes(home, &parsed).as_deref()),
        by: req.by.to_string(),
        at: req.now,
        text,
        avatar: None,
    });
    state::save(store, home, &st)?;
    Ok(st)
}

fn lay_down(home: &BotHome, req: &Install<'_>, parsed: &Soul) -> Result<BotState, PersonalError> {
    home.lay_out()?;
    home::write_atomic(&home.file(home::DEF_FILE), req.definition.as_bytes())?;
    home::write_atomic(&home.file(home::SOUL_FILE), req.soul.as_bytes())?;
    write_generated(home)?;
    let sha = soul::sha256(req.soul, avatar_bytes(home, parsed).as_deref());
    let mut st = BotState {
        installed_hash: home.definition_hash()?,
        installed_at: req.now,
        installed_by: req.by.to_string(),
        paused: false,
        soul: Vec::new(),
    };
    st.push_soul(SoulVersion {
        n: 0,
        sha256: sha,
        by: req.by.to_string(),
        at: req.now,
        text: req.soul.to_string(),
        avatar: None,
    });
    Ok(st)
}

pub fn load(
    store: &BotStore,
    data: &Path,
    organization: &str,
    bot: &str,
) -> Result<(BotHome, BotState), PersonalError> {
    let home = home_for(data, organization, bot)?;
    let st = state::load(store, &home)?.ok_or(PersonalError::NotInstalled)?;
    Ok((home, st))
}

pub fn definition(home: &BotHome) -> Result<Definition, PersonalError> {
    let text = std::fs::read_to_string(home.file(home::DEF_FILE))?;
    let d = def::parse(&text).map_err(PersonalError::Def)?;
    if d.name != home.bot() || canonical_org(&d.organization) != home.organization() {
        return Err(PersonalError::NameMismatch);
    }
    Ok(d)
}

pub fn current_soul(home: &BotHome) -> Result<Soul, PersonalError> {
    soul::parse(&read_soul(home)?, &[]).map_err(PersonalError::Soul)
}

pub fn config_hash(
    definition_hash: &str,
    soul_version: u32,
    role: &str,
    model: &str,
    effort: &str,
) -> String {
    let mut h = Sha256::new();
    for part in [
        "bot-config-v1",
        definition_hash,
        &soul_version.to_string(),
        role,
        model,
        effort,
    ] {
        h.update(part.as_bytes());
        h.update(b"\0");
    }
    home::hex(&h.finalize())
}

pub fn check_run(
    home: &BotHome,
    st: &BotState,
    model: &str,
    effort: &str,
) -> Result<Pins, PersonalError> {
    write_generated(home)?;
    let now = home.definition_hash()?;
    if now != st.installed_hash {
        return Err(PersonalError::Changed);
    }
    let def = definition(home)?;
    if st.paused {
        return Err(PersonalError::Paused);
    }
    let soul_version = st.soul_version();
    Ok(Pins {
        config_hash: config_hash(&now, soul_version, &def.brain.role, model, effort),
        definition_hash: now,
        soul_version,
    })
}

fn write_soul(
    store: &BotStore,
    home: &BotHome,
    st: &mut BotState,
    text: &str,
    by: &str,
    now: i64,
    reserved: &[String],
) -> Result<u32, PersonalError> {
    if home.definition_hash()? != st.installed_hash {
        return Err(PersonalError::Changed);
    }
    let parsed = soul::parse(text, reserved).map_err(PersonalError::Soul)?;
    let old = read_soul(home)?;
    home::write_atomic(&home.file(home::SOUL_FILE), text.as_bytes())?;
    match next_soul(store, home, st, text, &parsed, by, now) {
        Ok((next, n)) => {
            *st = next;
            Ok(n)
        }
        Err(e) => {
            home::write_atomic(&home.file(home::SOUL_FILE), old.as_bytes())?;
            write_generated(home)?;
            Err(e)
        }
    }
}

fn next_soul(
    store: &BotStore,
    home: &BotHome,
    st: &BotState,
    text: &str,
    parsed: &Soul,
    by: &str,
    now: i64,
) -> Result<(BotState, u32), PersonalError> {
    write_generated(home)?;
    let sha = soul::sha256(text, avatar_bytes(home, parsed).as_deref());
    let mut next = st.clone();
    let n = next.push_soul(SoulVersion {
        n: 0,
        sha256: sha,
        by: by.to_string(),
        at: now,
        text: text.to_string(),
        avatar: None,
    });
    next.installed_hash = home.definition_hash()?;
    state::save(store, home, &next)?;
    Ok((next, n))
}

pub fn apply_soul(
    store: &BotStore,
    home: &BotHome,
    st: &mut BotState,
    text: &str,
    by: &str,
    now: i64,
    reserved: &[String],
) -> Result<u32, PersonalError> {
    write_soul(store, home, st, text, by, now, reserved)
}

pub fn revert_soul(
    store: &BotStore,
    home: &BotHome,
    st: &mut BotState,
    to: u32,
    by: &str,
    now: i64,
) -> Result<u32, PersonalError> {
    let text = st.version(to).ok_or(PersonalError::NoVersion)?.text.clone();
    write_soul(store, home, st, &text, by, now, &[])
}

pub fn set_paused(
    store: &BotStore,
    home: &BotHome,
    st: &mut BotState,
    paused: bool,
) -> Result<(), PersonalError> {
    let next = BotState {
        paused,
        ..st.clone()
    };
    state::save(store, home, &next)?;
    *st = next;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Broken {
    pub organization: String,
    pub bot: String,
    pub error: PersonalError,
}

#[derive(Debug, Default)]
pub struct Listing {
    pub bots: Vec<(BotHome, BotState)>,
    pub broken: Vec<Broken>,
}

pub fn list(store: &BotStore, data: &Path) -> Result<Listing, PersonalError> {
    let mut out = Listing::default();
    for (org, bot) in state::list(store)? {
        match load(store, data, &org, &bot) {
            Ok(pair) => out.bots.push(pair),
            Err(error) => out.broken.push(Broken {
                organization: org,
                bot,
                error,
            }),
        }
    }
    out.bots
        .sort_by(|a, b| (a.0.organization(), a.0.bot()).cmp(&(b.0.organization(), b.0.bot())));
    Ok(out)
}

pub fn remove_broken(
    store: &BotStore,
    data: &Path,
    organization: &str,
    bot: &str,
) -> Result<(), PersonalError> {
    let listing = list(store, data)?;
    if !listing
        .broken
        .iter()
        .any(|b| b.organization == organization && b.bot == bot)
    {
        let known = listing
            .bots
            .iter()
            .any(|(h, _)| h.organization() == organization && h.bot() == bot);
        return Err(if known {
            PersonalError::NotBroken
        } else {
            PersonalError::NotInstalled
        });
    }
    store
        .remove_personal(organization, bot)
        .map_err(|e| PersonalError::Io(e.to_string()))
}
