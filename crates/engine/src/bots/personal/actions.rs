use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const SHADOW_DAYS: i64 = 7;
pub const DAY_MS: i64 = 86_400_000;
pub const CHANGE_GRANT_DAYS: i64 = 14;
pub const READ_GRANT_DAYS: i64 = 90;
pub const CARD_TIMEOUT_MS: i64 = DAY_MS;
pub const DENIALS_IN_A_ROW: usize = 3;
pub const DENIALS_A_DAY: usize = 20;
pub const MAX_BODY_CHARS: usize = 100_000;
pub const MAX_TABLE_ROWS: usize = 200;
pub const CARD_TABLE_ROWS: usize = 50;
pub const SHARED_PROVIDERS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "yahoo.com",
    "ymail.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "pm.me",
    "gmx.com",
    "gmx.net",
    "mail.com",
    "zoho.com",
    "yandex.com",
    "yandex.ru",
    "qq.com",
    "163.com",
    "126.com",
    "fastmail.com",
    "hey.com",
    "tutanota.com",
];
const SECOND_LEVEL: &[&str] = &[
    "co", "com", "net", "org", "gov", "edu", "ac", "or", "ne", "go",
];
pub const MAX_TABLE_COLUMNS: usize = 12;
pub const MAX_RECIPIENTS: usize = 50;
pub const MAX_PLAN_CHARS: usize = 2_000;
pub const MAX_TARGET_CHARS: usize = 300;
pub const MAX_TOOL_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Read,
    ReadPrivate,
    ReadUntrusted,
    WriteOwn,
    Draft,
    Send,
    Destroy,
    Generate,
    Spend,
}

impl Class {
    pub fn parse(text: &str) -> Class {
        match text {
            "read" => Class::Read,
            "read_private" => Class::ReadPrivate,
            "read_untrusted" => Class::ReadUntrusted,
            "write_own" => Class::WriteOwn,
            "draft" => Class::Draft,
            "destroy" => Class::Destroy,
            "generate" => Class::Generate,
            "spend" => Class::Spend,
            _ => Class::Send,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Class::Read => "read",
            Class::ReadPrivate => "read_private",
            Class::ReadUntrusted => "read_untrusted",
            Class::WriteOwn => "write_own",
            Class::Draft => "draft",
            Class::Send => "send",
            Class::Destroy => "destroy",
            Class::Generate => "generate",
            Class::Spend => "spend",
        }
    }

    pub fn needs_plan(self) -> bool {
        matches!(self, Class::Send | Class::Destroy | Class::Spend)
    }

    pub fn changes_outside(self) -> bool {
        matches!(
            self,
            Class::Draft | Class::Send | Class::Destroy | Class::Generate | Class::Spend
        )
    }

    pub fn grantable(self) -> bool {
        !matches!(self, Class::Destroy | Class::Spend)
    }

    pub fn rank(self) -> u8 {
        match self {
            Class::Read | Class::ReadPrivate | Class::ReadUntrusted => 0,
            Class::WriteOwn | Class::Draft | Class::Generate => 1,
            Class::Send => 2,
            Class::Destroy | Class::Spend => 3,
        }
    }

    pub fn of_tool(class: super::connectors::ToolClass) -> Class {
        use super::connectors::ToolClass as T;
        match class {
            T::Read => Class::Read,
            T::ReadPrivate => Class::ReadPrivate,
            T::ReadUntrusted => Class::ReadUntrusted,
            T::WriteOwn => Class::WriteOwn,
            T::Draft => Class::Draft,
            T::Send => Class::Send,
            T::Destroy => Class::Destroy,
            T::Generate => Class::Generate,
            T::Spend => Class::Spend,
        }
    }

    pub fn grant_days(self) -> i64 {
        if self.changes_outside() {
            CHANGE_GRANT_DAYS
        } else {
            READ_GRANT_DAYS
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Initiator {
    Owner,
    Routine,
    Agent,
    Child,
    Outside,
}

impl Initiator {
    pub fn parse(text: &str) -> Option<Initiator> {
        match text {
            "owner" => Some(Initiator::Owner),
            "routine" => Some(Initiator::Routine),
            "agent" => Some(Initiator::Agent),
            "child" => Some(Initiator::Child),
            "outside" => Some(Initiator::Outside),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Initiator::Owner => "owner",
            Initiator::Routine => "routine",
            Initiator::Agent => "agent",
            Initiator::Child => "child",
            Initiator::Outside => "outside",
        }
    }

    pub fn watched(self) -> bool {
        self == Initiator::Owner
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Watch,
    Act,
}

pub fn level(installed_at: i64, now: i64) -> Level {
    if now < installed_at.saturating_add(SHADOW_DAYS * DAY_MS) {
        Level::Watch
    } else {
        Level::Act
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Payload {
    Mail {
        to: Vec<String>,
        #[serde(default)]
        cc: Vec<String>,
        subject: String,
        body: String,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Text {
        text: String,
    },
}

impl Payload {
    pub fn kind(&self) -> &'static str {
        match self {
            Payload::Mail { .. } => "mail",
            Payload::Table { .. } => "table",
            Payload::Text { .. } => "text",
        }
    }

    pub fn readable(&self) -> bool {
        match self {
            Payload::Mail {
                to,
                cc,
                subject,
                body,
                ..
            } => {
                !to.is_empty()
                    && to.len() + cc.len() <= MAX_RECIPIENTS
                    && to.iter().chain(cc.iter()).all(|a| address(a))
                    && subject.chars().count() <= 500
                    && body.chars().count() <= MAX_BODY_CHARS
            }
            Payload::Table { columns, rows } => {
                !columns.is_empty()
                    && columns.len() <= MAX_TABLE_COLUMNS
                    && rows.len() <= MAX_TABLE_ROWS
                    && rows.iter().all(|r| r.len() == columns.len())
            }
            Payload::Text { text } => {
                !text.trim().is_empty() && text.chars().count() <= MAX_BODY_CHARS
            }
        }
    }

    pub fn fits_card(&self) -> bool {
        match self {
            Payload::Table { rows, .. } => rows.len() <= CARD_TABLE_ROWS,
            _ => true,
        }
    }

    pub fn names_target(&self, target: &str) -> bool {
        let t = target.trim().to_lowercase();
        if t.is_empty() || t.contains(',') || t.contains(';') {
            return false;
        }
        match self {
            Payload::Mail { to, .. } => to.iter().any(|a| a.trim().to_lowercase() == t),
            _ => true,
        }
    }

    pub fn same_frame(&self, other: &Payload) -> bool {
        match (self, other) {
            (
                Payload::Mail {
                    to, cc, subject, ..
                },
                Payload::Mail {
                    to: to2,
                    cc: cc2,
                    subject: subject2,
                    ..
                },
            ) => to == to2 && cc == cc2 && subject == subject2,
            (Payload::Text { .. }, Payload::Text { .. }) => true,
            _ => false,
        }
    }

    pub fn sha256(&self) -> String {
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        hex(&Sha256::digest(&bytes))
    }

    pub fn recipients(&self) -> Vec<String> {
        match self {
            Payload::Mail { to, cc, .. } => to.iter().chain(cc.iter()).cloned().collect(),
            _ => Vec::new(),
        }
    }
}

fn address(a: &str) -> bool {
    let a = a.trim();
    a.len() <= 254
        && !a
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, ',' | ';' | '<' | '>'))
        && a.split_once('@').is_some_and(|(user, host)| {
            !user.is_empty() && host.contains('.') && !host.contains('@')
        })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn action_key(run: &str, tool: &str, payload_sha256: &str) -> String {
    let mut h = Sha256::new();
    h.update(run.as_bytes());
    h.update([0]);
    h.update(tool.as_bytes());
    h.update([0]);
    h.update(payload_sha256.as_bytes());
    hex(&h.finalize())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Pending,
    Draft,
    Sending,
    Sent,
    Done,
    Denied,
    Failed,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Pending => "pending",
            State::Draft => "draft",
            State::Sending => "sending",
            State::Sent => "sent",
            State::Done => "done",
            State::Denied => "denied",
            State::Failed => "failed",
        }
    }

    pub fn open(self) -> bool {
        matches!(self, State::Pending | State::Draft)
    }

    pub fn went_out(self) -> bool {
        matches!(self, State::Sending | State::Sent)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub judge: String,
    pub family: String,
    pub issues: u32,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub payload_sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: String,
    pub key: String,
    pub run: String,
    pub tool: String,
    pub class: Class,
    pub target: String,
    pub payload: Payload,
    pub payload_sha256: String,
    pub initiator: Initiator,
    pub tainted: bool,
    pub private: bool,
    pub level: Level,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub plan: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub writer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    #[serde(default)]
    pub judged: bool,
    pub state: State,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<String>,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<i64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub answer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub receipt: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub attempt: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    pub id: String,
    pub tool: String,
    pub class: Class,
    pub target: String,
    pub until: i64,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<String>,
}

impl Grant {
    pub fn live(&self, now: i64) -> bool {
        now < self.until
    }

    pub fn covers(
        &self,
        tool: &str,
        class: Class,
        target: &str,
        recipients: &[String],
        chat: Option<&str>,
        now: i64,
    ) -> bool {
        self.live(now)
            && self.tool == tool
            && self.class == class
            && match (&self.chat, chat) {
                (None, _) => true,
                (Some(mine), Some(theirs)) => mine == theirs,
                (Some(_), None) => false,
            }
            && pattern_matches(&self.target, target)
            && recipients
                .iter()
                .all(|r| pattern_matches(&self.target, r.trim()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionError {
    Unreadable,
    PlanNeeded,
    Tool,
    Target,
    NotGrantable,
    TooLong,
    TooWide,
    Past,
    NotOpen,
    Unknown,
    ClassTooLow,
    Stale,
    Expired,
    EditScope,
    NoChat,
    TooBig,
    RateLimited,
    Full,
    Io(String),
}

impl ActionError {
    pub fn code(&self) -> &'static str {
        match self {
            ActionError::Unreadable => "unreadable",
            ActionError::PlanNeeded => "plan_needed",
            ActionError::Tool => "bad_tool",
            ActionError::Target => "bad_target",
            ActionError::NotGrantable => "not_grantable",
            ActionError::TooLong => "grant_too_long",
            ActionError::TooWide => "grant_too_wide",
            ActionError::Past => "grant_past",
            ActionError::NotOpen => "not_open",
            ActionError::Unknown => "no_such_action",
            ActionError::ClassTooLow => "class_too_low",
            ActionError::Stale => "stale",
            ActionError::Expired => "expired",
            ActionError::EditScope => "edit_scope",
            ActionError::NoChat => "no_chat",
            ActionError::TooBig => "too_big_for_card",
            ActionError::RateLimited => "rate_limited",
            ActionError::Full => "ledger_full",
            ActionError::Io(_) => "io",
        }
    }
}

pub fn pattern_matches(pattern: &str, target: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = target.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] != '*' && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn shared_provider(domain: &str) -> bool {
    let d = domain.trim().trim_end_matches('.').to_lowercase();
    SHARED_PROVIDERS.iter().any(|p| d == *p)
}

pub fn registrable(domain: &str) -> bool {
    let d = domain.trim().to_lowercase();
    let labels: Vec<&str> = d.split('.').collect();
    let label_ok = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    if labels.len() < 2 || !labels.iter().all(label_ok) {
        return false;
    }
    let tld = labels[labels.len() - 1];
    if tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    let second = labels[labels.len() - 2];
    !(tld.len() == 2 && SECOND_LEVEL.contains(&second) && labels.len() < 3)
}

pub fn narrow(pattern: &str) -> bool {
    let p = pattern.trim();
    if !p.contains('*') {
        let fixed = p.trim_matches(|c: char| c == '@' || c == '.' || c.is_whitespace());
        return fixed.chars().count() >= 3;
    }
    if let Some((_, domain)) = p.rsplit_once('@') {
        return !domain.contains('*') && registrable(domain) && !shared_provider(domain);
    }
    let fixed: String = p.chars().filter(|c| *c != '*').collect();
    let fixed = fixed.trim_matches(|c: char| c == '.' || c == '/' || c.is_whitespace());
    !p.starts_with('*') && fixed.chars().count() >= 3
}

pub fn suggest_pattern(target: &str) -> String {
    let t = target.trim();
    match t.rsplit_once('@') {
        Some((_, domain)) if registrable(domain) && !shared_provider(domain) => {
            format!("*@{}", domain.to_lowercase())
        }
        _ => t.to_string(),
    }
}

pub fn new_grant(
    id: &str,
    tool: &str,
    class: Class,
    target: &str,
    until: i64,
    chat: Option<&str>,
    now: i64,
) -> Result<Grant, ActionError> {
    if !class.grantable() {
        return Err(ActionError::NotGrantable);
    }
    if !valid_tool(tool) {
        return Err(ActionError::Tool);
    }
    if target.is_empty() || target.chars().count() > MAX_TARGET_CHARS || !narrow(target) {
        return Err(ActionError::TooWide);
    }
    if until <= now {
        return Err(ActionError::Past);
    }
    if until > now.saturating_add(class.grant_days() * DAY_MS) {
        return Err(ActionError::TooLong);
    }
    Ok(Grant {
        id: id.to_string(),
        tool: tool.to_string(),
        class,
        target: target.to_string(),
        until,
        at: now,
        chat: chat.map(str::to_string),
    })
}

pub fn valid_tool(tool: &str) -> bool {
    !tool.is_empty()
        && tool.len() <= MAX_TOOL_CHARS
        && tool
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Run,
    RunGranted(String),
    Draft(&'static str),
    Card,
    Deny(&'static str),
}

pub struct Ask<'a> {
    pub tool: &'a str,
    pub class: Class,
    pub target: &'a str,
    pub payload: &'a Payload,
    pub initiator: Initiator,
    pub level: Level,
    pub tainted: bool,
    pub private: bool,
    pub chat: Option<&'a str>,
    pub grants: &'a [Grant],
    pub now: i64,
}

pub fn route(ask: &Ask) -> Route {
    if !ask.payload.readable() {
        return Route::Deny("unreadable");
    }
    match route_readable(ask) {
        Route::Card | Route::Draft(_) if !ask.payload.fits_card() => Route::Deny("too_big"),
        r => r,
    }
}

fn route_readable(ask: &Ask) -> Route {
    match ask.class {
        Class::Read
        | Class::ReadPrivate
        | Class::ReadUntrusted
        | Class::WriteOwn
        | Class::Draft
        | Class::Generate => Route::Run,
        Class::Destroy | Class::Spend => {
            if ask.initiator.watched() {
                Route::Card
            } else {
                Route::Draft("unwatched")
            }
        }
        Class::Send => {
            if !ask.initiator.watched() {
                return Route::Draft("unwatched");
            }
            if ask.level == Level::Watch {
                return Route::Draft("shadow");
            }
            if ask.tainted {
                return Route::Card;
            }
            let recipients = ask.payload.recipients();
            match ask.grants.iter().find(|g| {
                g.covers(
                    ask.tool,
                    ask.class,
                    ask.target,
                    &recipients,
                    ask.chat,
                    ask.now,
                )
            }) {
                Some(g) => Route::RunGranted(g.id.clone()),
                None => Route::Card,
            }
        }
    }
}

pub fn plan_ok(class: Class, plan: &str) -> Result<(), ActionError> {
    if plan.chars().count() > MAX_PLAN_CHARS {
        return Err(ActionError::TooLong);
    }
    if class.needs_plan() && plan.trim().is_empty() {
        return Err(ActionError::PlanNeeded);
    }
    Ok(())
}

const FAMILIES: &[(&str, &str)] = &[
    ("claude", "anthropic"),
    ("opus", "anthropic"),
    ("sonnet", "anthropic"),
    ("haiku", "anthropic"),
    ("fable", "anthropic"),
    ("gpt", "openai"),
    ("codex", "openai"),
    ("o1", "openai"),
    ("o3", "openai"),
    ("o4", "openai"),
    ("gemini", "google"),
    ("gemma", "google"),
    ("google", "google"),
    ("agy", "google"),
    ("antigravity", "google"),
    ("openai", "openai"),
    ("anthropic", "anthropic"),
    ("deepseek", "deepseek"),
    ("qwen", "qwen"),
    ("llama", "meta"),
    ("mistral", "mistral"),
    ("codestral", "mistral"),
];

pub fn family_of(model: &str) -> Option<&'static str> {
    let m = model.trim().to_lowercase();
    let m = m.rsplit('/').next().unwrap_or("");
    FAMILIES
        .iter()
        .find(|(prefix, _)| {
            m.strip_prefix(prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '.', ':', '_']))
        })
        .map(|(_, family)| *family)
}

pub fn pick_judge(writer: &str, pool: &[String]) -> Option<String> {
    let mine = family_of(writer);
    pool.iter()
        .find(|m| family_of(m).is_some_and(|f| Some(f) != mine))
        .cloned()
}

pub fn wants_judge(action: &Action) -> bool {
    action.state == State::Draft && action.initiator == Initiator::Routine
}

pub fn denials_pause(decided: &[(i64, bool)], now: i64) -> bool {
    let streak = decided
        .iter()
        .rev()
        .take_while(|(_, denied)| *denied)
        .count();
    let today = now.div_euclid(DAY_MS);
    let day = decided
        .iter()
        .filter(|(at, denied)| *denied && at.div_euclid(DAY_MS) == today)
        .count();
    streak >= DENIALS_IN_A_ROW || day >= DENIALS_A_DAY
}
