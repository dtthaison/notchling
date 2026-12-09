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

pub fn install(data: &Path, req: &Install<'_>) -> Result<(BotHome, BotState), PersonalError> {
    let def = def::parse(req.definition).map_err(PersonalError::Def)?;
    let parsed = soul::parse(req.soul, req.reserved).map_err(PersonalError::Soul)?;
    let home = home_for(data, &def.organization, &def.name)?;
    if state::load(data, &home)?.is_some() || home.exists() {
        return Err(PersonalError::Exists);
    }
    home.lay_out()?;
    home::write_atomic(&home.file(home::DEF_FILE), req.definition.as_bytes())?;
    home::write_atomic(&home.file(home::SOUL_FILE), req.soul.as_bytes())?;
    write_generated(&home)?;
    let sha = soul::sha256(req.soul, avatar_bytes(&home, &parsed).as_deref());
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
    state::save(data, &home, &st)?;
    Ok((home, st))
}

pub fn load(
    data: &Path,
    organization: &str,
    bot: &str,
) -> Result<(BotHome, BotState), PersonalError> {
    let home = home_for(data, organization, bot)?;
    let st = state::load(data, &home)?.ok_or(PersonalError::NotInstalled)?;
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
    data: &Path,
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
    home::write_atomic(&home.file(home::SOUL_FILE), text.as_bytes())?;
    write_generated(home)?;
    let sha = soul::sha256(text, avatar_bytes(home, &parsed).as_deref());
    let n = st.push_soul(SoulVersion {
        n: 0,
        sha256: sha,
        by: by.to_string(),
        at: now,
        text: text.to_string(),
        avatar: None,
    });
    st.installed_hash = home.definition_hash()?;
    state::save(data, home, st)?;
    Ok(n)
}

pub fn apply_soul(
    data: &Path,
    home: &BotHome,
    st: &mut BotState,
    text: &str,
    by: &str,
    now: i64,
    reserved: &[String],
) -> Result<u32, PersonalError> {
    write_soul(data, home, st, text, by, now, reserved)
}

pub fn revert_soul(
    data: &Path,
    home: &BotHome,
    st: &mut BotState,
    to: u32,
    by: &str,
    now: i64,
) -> Result<u32, PersonalError> {
    let text = st.version(to).ok_or(PersonalError::NoVersion)?.text.clone();
    write_soul(data, home, st, &text, by, now, &[])
}

pub fn set_paused(
    data: &Path,
    home: &BotHome,
    st: &mut BotState,
    paused: bool,
) -> Result<(), PersonalError> {
    st.paused = paused;
    state::save(data, home, st)?;
    Ok(())
}

pub fn list(data: &Path) -> Result<Vec<(BotHome, BotState)>, PersonalError> {
    let root = home::state_root(data);
    let mut out = Vec::new();
    let Ok(orgs) = std::fs::read_dir(&root) else {
        return Ok(out);
    };
    for org in orgs.flatten() {
        let org_name = org.file_name().to_string_lossy().into_owned();
        let Ok(bots) = std::fs::read_dir(org.path()) else {
            continue;
        };
        for bot in bots.flatten() {
            let bot_name = bot.file_name().to_string_lossy().into_owned();
            if let Ok(pair) = load(data, &org_name, &bot_name) {
                out.push(pair);
            }
        }
    }
    out.sort_by(|a, b| (a.0.organization(), a.0.bot()).cmp(&(b.0.organization(), b.0.bot())));
    Ok(out)
}
