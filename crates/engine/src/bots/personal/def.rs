use serde::Deserialize;

pub const FORMAT: u32 = 2;
pub const ROLES: &[&str] = &["read", "code", "fix", "judge", "hardest"];
pub const BRAIN_TOOLS: &[&str] = &["claude", "codex", "agy", "agent"];
pub const WEB_ALLOW: &[&str] = &["search", "fetch"];
pub const MAX_NAME: usize = 32;
pub const MAX_TITLE: usize = 40;
pub const MAX_ORG: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Personal,
    Project,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrainUse {
    Delegation,
    Override,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrainTool {
    pub name: String,
    pub accounts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brain {
    pub using: BrainUse,
    pub role: String,
    pub routine_role: String,
    pub tools: Vec<BrainTool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolUse {
    pub connector: String,
    pub allow: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    pub runs_per_day: u32,
    pub chat_turns_per_day: u32,
    pub minutes_per_run: u32,
    pub week_share: u32,
}

impl Default for Caps {
    fn default() -> Caps {
        Caps {
            runs_per_day: 12,
            chat_turns_per_day: 60,
            minutes_per_run: 15,
            week_share: 10,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryCaps {
    pub user_chars: usize,
    pub memory_chars: usize,
    pub journal_days: u32,
}

impl Default for MemoryCaps {
    fn default() -> MemoryCaps {
        MemoryCaps {
            user_chars: 1375,
            memory_chars: 2200,
            journal_days: 90,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Definition {
    pub name: String,
    pub title: String,
    pub kind: Kind,
    pub organization: String,
    pub brain: Brain,
    pub tools: Vec<ToolUse>,
    pub trigger_ids: Vec<String>,
    pub routines: Vec<super::routines::Routine>,
    pub caps: Caps,
    pub memory: MemoryCaps,
    pub grant_days: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefError {
    Toml,
    Format,
    Name,
    Title,
    Kind,
    Organization,
    BrainUse,
    Role,
    BrainTool,
    Override,
    Connector,
    Allow,
    Secret,
    Trigger,
    Cap,
}

impl DefError {
    pub fn code(&self) -> &'static str {
        match self {
            DefError::Toml => "def_toml",
            DefError::Format => "def_format",
            DefError::Name => "def_name",
            DefError::Title => "def_title",
            DefError::Kind => "def_kind",
            DefError::Organization => "def_organization",
            DefError::BrainUse => "def_brain_use",
            DefError::Role => "def_role",
            DefError::BrainTool => "def_brain_tool",
            DefError::Override => "def_override",
            DefError::Connector => "connector_unavailable",
            DefError::Allow => "def_allow",
            DefError::Secret => "def_secret",
            DefError::Trigger => "def_trigger",
            DefError::Cap => "def_cap",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct Raw {
    format: u32,
    name: String,
    title: Option<String>,
    kind: String,
    organization: Option<String>,
    brain: Option<RawBrain>,
    #[serde(default)]
    tools: Vec<RawTool>,
    #[serde(default)]
    triggers: Vec<RawTrigger>,
    channels: Option<RawChannels>,
    skills: Option<RawSkills>,
    checks: Option<RawChecks>,
    memory: Option<RawMemory>,
    caps: Option<RawCaps>,
    grant: Option<RawGrant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBrain {
    #[serde(rename = "use")]
    using: String,
    role: Option<String>,
    routine_role: Option<String>,
    #[serde(default)]
    tool: Vec<RawBrainTool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBrainTool {
    name: String,
    #[serde(default)]
    accounts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTool {
    connector: String,
    secret: Option<String>,
    #[serde(default)]
    allow: Vec<String>,
    #[serde(default)]
    ask: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct RawTrigger {
    id: String,
    cron: Option<String>,
    tz: Option<String>,
    prompt: Option<String>,
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    skip: Vec<String>,
    stale_after: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct RawChannels {
    chat: Option<bool>,
    phone: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct RawSkills {
    max: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct RawChecks {
    judge: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct RawMemory {
    user_chars: Option<usize>,
    memory_chars: Option<usize>,
    episodes: Option<bool>,
    episode_days: Option<u32>,
    recall: Option<String>,
    journal_days: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCaps {
    runs_per_day: Option<u32>,
    chat_turns_per_day: Option<u32>,
    minutes_per_run: Option<u32>,
    week_share: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGrant {
    expires_days: Option<u32>,
}

pub fn valid_slug(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !text.starts_with('-')
}

pub fn valid_org(text: &str) -> bool {
    text == crate::organizations::PERSONAL_NAME
        || (text.chars().count() <= MAX_ORG && crate::organizations::valid_id(text))
}

fn within(value: Option<u32>, default: u32, low: u32, high: u32) -> Result<u32, DefError> {
    let v = value.unwrap_or(default);
    if v < low || v > high {
        return Err(DefError::Cap);
    }
    Ok(v)
}

fn brain(raw: Option<RawBrain>) -> Result<Brain, DefError> {
    let Some(raw) = raw else {
        return Ok(Brain {
            using: BrainUse::Delegation,
            role: "judge".into(),
            routine_role: "read".into(),
            tools: Vec::new(),
        });
    };
    let using = match raw.using.as_str() {
        "delegation" => BrainUse::Delegation,
        "override" => BrainUse::Override,
        _ => return Err(DefError::BrainUse),
    };
    let role = raw.role.unwrap_or_else(|| "judge".into());
    let routine_role = raw.routine_role.unwrap_or_else(|| "read".into());
    if !ROLES.contains(&role.as_str()) || !ROLES.contains(&routine_role.as_str()) {
        return Err(DefError::Role);
    }
    let mut tools = Vec::new();
    for t in raw.tool {
        if !BRAIN_TOOLS.contains(&t.name.as_str())
            || tools.iter().any(|x: &BrainTool| x.name == t.name)
        {
            return Err(DefError::BrainTool);
        }
        if t.accounts.is_empty()
            || t.accounts
                .iter()
                .any(|a| a.trim().is_empty() || a.len() > 128)
        {
            return Err(DefError::Override);
        }
        tools.push(BrainTool {
            name: t.name,
            accounts: t.accounts,
        });
    }
    match using {
        BrainUse::Delegation if !tools.is_empty() => return Err(DefError::Override),
        BrainUse::Override if tools.is_empty() => return Err(DefError::Override),
        _ => {}
    }
    Ok(Brain {
        using,
        role,
        routine_role,
        tools,
    })
}

fn tool(raw: RawTool) -> Result<ToolUse, DefError> {
    if raw.connector != "web" {
        return Err(DefError::Connector);
    }
    if raw.secret.is_some() {
        return Err(DefError::Secret);
    }
    if raw.allow.is_empty()
        || raw
            .allow
            .iter()
            .chain(raw.ask.iter())
            .any(|a| !WEB_ALLOW.contains(&a.as_str()))
    {
        return Err(DefError::Allow);
    }
    let mut allow = raw.allow;
    allow.extend(raw.ask);
    allow.sort();
    allow.dedup();
    Ok(ToolUse {
        connector: raw.connector,
        allow,
    })
}

pub fn parse(text: &str) -> Result<Definition, DefError> {
    let raw: Raw = toml::from_str(text).map_err(|_| DefError::Toml)?;
    if raw.format != FORMAT {
        return Err(DefError::Format);
    }
    if !valid_slug(&raw.name, MAX_NAME) {
        return Err(DefError::Name);
    }
    let title = raw.title.unwrap_or_else(|| raw.name.clone());
    if title.trim().is_empty()
        || title.chars().count() > MAX_TITLE
        || title.chars().any(char::is_control)
    {
        return Err(DefError::Title);
    }
    let kind = match raw.kind.as_str() {
        "personal" => Kind::Personal,
        "project" => Kind::Project,
        _ => return Err(DefError::Kind),
    };
    let organization = raw.organization.unwrap_or_else(|| "Personal".into());
    if !valid_org(&organization) {
        return Err(DefError::Organization);
    }
    let brain = brain(raw.brain)?;
    let tools = raw
        .tools
        .into_iter()
        .map(tool)
        .collect::<Result<Vec<_>, _>>()?;
    if tools.len() > 1 {
        return Err(DefError::Connector);
    }
    let mut trigger_ids = Vec::new();
    let mut routines = Vec::new();
    for t in &raw.triggers {
        if !valid_slug(&t.id, MAX_NAME) || trigger_ids.contains(&t.id) {
            return Err(DefError::Trigger);
        }
        if let Some(p) = &t.prompt {
            if !valid_slug(p, MAX_NAME) {
                return Err(DefError::Trigger);
            }
        }
        trigger_ids.push(t.id.clone());
        if let Some(cron) = &t.cron {
            let stale_after_ms = match &t.stale_after {
                None => super::routines::DEFAULT_STALE_MS,
                Some(s) => super::routines::parse_stale(s).ok_or(DefError::Trigger)?,
            };
            let routine = super::routines::Routine {
                id: t.id.clone(),
                cron: cron.clone(),
                tz: t
                    .tz
                    .clone()
                    .unwrap_or_else(|| super::routines::DEFAULT_TZ.into()),
                prompt: t.prompt.clone(),
                skills: t.skills.clone(),
                skip: t.skip.clone(),
                stale_after_ms,
            };
            routine.validate().map_err(|_| DefError::Trigger)?;
            routines.push(routine);
        }
    }
    if trigger_ids.len() > crate::bots::MAX_TRIGGERS {
        return Err(DefError::Trigger);
    }
    let d = Caps::default();
    let caps = match raw.caps {
        None => d,
        Some(c) => Caps {
            runs_per_day: within(c.runs_per_day, d.runs_per_day, 0, 96)?,
            chat_turns_per_day: within(c.chat_turns_per_day, d.chat_turns_per_day, 1, 500)?,
            minutes_per_run: within(c.minutes_per_run, d.minutes_per_run, 1, 120)?,
            week_share: within(c.week_share, d.week_share, 1, 100)?,
        },
    };
    let m = MemoryCaps::default();
    let memory = match raw.memory {
        None => m,
        Some(r) => {
            let user_chars = r.user_chars.unwrap_or(m.user_chars);
            let memory_chars = r.memory_chars.unwrap_or(m.memory_chars);
            if !(1..=4000).contains(&user_chars) || !(1..=8000).contains(&memory_chars) {
                return Err(DefError::Cap);
            }
            MemoryCaps {
                user_chars,
                memory_chars,
                journal_days: within(r.journal_days, m.journal_days, 1, 365)?,
            }
        }
    };
    let grant_days = within(raw.grant.and_then(|g| g.expires_days), 14, 1, 90)?;
    Ok(Definition {
        name: raw.name,
        title,
        kind,
        organization,
        brain,
        tools,
        trigger_ids,
        routines,
        caps,
        memory,
        grant_days,
    })
}
