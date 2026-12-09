use sha2::{Digest, Sha256};

pub const MAX_NAME_CHARS: usize = 24;
pub const MAX_ROLE_CHARS: usize = 80;
pub const MAX_VOICE_CHARS: usize = 120;
pub const MAX_TONES: usize = 4;
pub const MAX_LANGUAGES: usize = 4;
pub const MAX_BODY_CHARS: usize = 8000;
pub const MAX_FILE_BYTES: usize = 24_000;
pub const AVATAR_PATH: &str = "soul/avatar.png";
pub const RESERVED: &[&str] = &["notchling", "system", "inbox", "notchling agent"];
pub const COLOURS: &[&str] = &[
    "teal", "blue", "indigo", "purple", "pink", "red", "orange", "yellow", "green", "gray",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Soul {
    pub name: String,
    pub role: String,
    pub voice: String,
    pub tone: Vec<String>,
    pub languages: Vec<String>,
    pub avatar: Option<String>,
    pub colour: String,
    pub body: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoulError {
    FrontMatter,
    TooLarge,
    Name,
    Reserved,
    Role,
    Voice,
    Tone,
    Language,
    Avatar,
    Colour,
    Hidden,
    Link,
    Html,
    Secret,
}

impl SoulError {
    pub fn code(self) -> &'static str {
        match self {
            SoulError::FrontMatter => "soul_front_matter",
            SoulError::TooLarge => "soul_too_large",
            SoulError::Name => "soul_name",
            SoulError::Reserved => "soul_reserved_name",
            SoulError::Role => "soul_role",
            SoulError::Voice => "soul_voice",
            SoulError::Tone => "soul_tone",
            SoulError::Language => "soul_language",
            SoulError::Avatar => "soul_avatar",
            SoulError::Colour => "soul_colour",
            SoulError::Hidden => "soul_hidden_characters",
            SoulError::Link => "soul_link",
            SoulError::Html => "soul_html",
            SoulError::Secret => "soul_secret",
        }
    }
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

fn has_link(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "http://", "https://", "www.", "mailto:", "ftp://", "file://", "](",
    ]
    .iter()
    .any(|m| lower.contains(m))
}

fn has_html(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(2).any(|w| {
        w[0] == b'<' && (w[1].is_ascii_alphabetic() || w[1] == b'/' || w[1] == b'!' || w[1] == b'?')
    })
}

fn list(value: &str) -> Vec<String> {
    let inner = value.trim().trim_start_matches('[').trim_end_matches(']');
    inner
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn scalar(value: &str) -> String {
    value
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .to_string()
}

fn language(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let Some(first) = parts.next() else {
        return false;
    };
    (2..=3).contains(&first.len())
        && first.chars().all(|c| c.is_ascii_lowercase())
        && parts.all(|p| (2..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
}

pub fn reserved(name: &str, extra: &[String]) -> bool {
    let lower = name.trim().to_lowercase();
    RESERVED.contains(&lower.as_str()) || extra.iter().any(|e| e.trim().to_lowercase() == lower)
}

pub fn parse(text: &str, extra_reserved: &[String]) -> Result<Soul, SoulError> {
    if text.len() > MAX_FILE_BYTES {
        return Err(SoulError::TooLarge);
    }
    if text.chars().any(hidden) {
        return Err(SoulError::Hidden);
    }
    let rest = text.strip_prefix("---\n").ok_or(SoulError::FrontMatter)?;
    let end = rest.find("\n---").ok_or(SoulError::FrontMatter)?;
    let head = &rest[..end];
    let body = rest[end + 4..].trim_start_matches('\n').to_string();
    if body.chars().count() > MAX_BODY_CHARS {
        return Err(SoulError::TooLarge);
    }
    let mut soul = Soul {
        name: String::new(),
        role: String::new(),
        voice: String::new(),
        tone: Vec::new(),
        languages: Vec::new(),
        avatar: None,
        colour: String::new(),
        body,
    };
    for line in head.lines().filter(|l| !l.trim().is_empty()) {
        let (key, value) = line.split_once(':').ok_or(SoulError::FrontMatter)?;
        match key.trim() {
            "name" => soul.name = scalar(value),
            "role" => soul.role = scalar(value),
            "voice" => soul.voice = scalar(value),
            "tone" => soul.tone = list(value),
            "languages" => soul.languages = list(value),
            "avatar" => soul.avatar = Some(scalar(value)).filter(|s| !s.is_empty()),
            "colour" => soul.colour = scalar(value),
            _ => return Err(SoulError::FrontMatter),
        }
    }
    let n = soul.name.chars().count();
    if n == 0 || n > MAX_NAME_CHARS {
        return Err(SoulError::Name);
    }
    if reserved(&soul.name, extra_reserved) {
        return Err(SoulError::Reserved);
    }
    if soul.role.is_empty() || soul.role.chars().count() > MAX_ROLE_CHARS {
        return Err(SoulError::Role);
    }
    if soul.voice.chars().count() > MAX_VOICE_CHARS {
        return Err(SoulError::Voice);
    }
    if soul.tone.len() > MAX_TONES || soul.tone.iter().any(|t| t.chars().count() > 24) {
        return Err(SoulError::Tone);
    }
    if soul.languages.is_empty()
        || soul.languages.len() > MAX_LANGUAGES
        || !soul.languages.iter().all(|l| language(l))
    {
        return Err(SoulError::Language);
    }
    if let Some(a) = &soul.avatar {
        let glyph = a.strip_prefix("glyph:").is_some_and(|g| {
            !g.is_empty() && g.len() <= 24 && g.chars().all(|c| c.is_ascii_lowercase() || c == '-')
        });
        if !glyph {
            return Err(SoulError::Avatar);
        }
    }
    if !COLOURS.contains(&soul.colour.as_str()) {
        return Err(SoulError::Colour);
    }
    if has_link(text) {
        return Err(SoulError::Link);
    }
    if has_html(text) {
        return Err(SoulError::Html);
    }
    if crate::bots::outputs_scan::mask(text).1 > 0 {
        return Err(SoulError::Secret);
    }
    Ok(soul)
}

pub fn sha256(text: &str, avatar: Option<&[u8]>) -> String {
    let mut h = Sha256::new();
    h.update(b"soul\0");
    h.update(text.as_bytes());
    h.update(b"\0avatar\0");
    if let Some(a) = avatar {
        h.update(a);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

pub const CARD_LINE: &str = "This changes how the bot talks. It does not change what it may do.";

pub fn diff(old: &Soul, new: &Soul) -> Vec<(&'static str, String, String)> {
    let fields = |s: &Soul| {
        [
            ("name", s.name.clone()),
            ("role", s.role.clone()),
            ("voice", s.voice.clone()),
            ("tone", s.tone.join(", ")),
            ("languages", s.languages.join(", ")),
            ("colour", s.colour.clone()),
            ("avatar", s.avatar.clone().unwrap_or_default()),
            ("body", s.body.trim().to_string()),
        ]
    };
    fields(old)
        .into_iter()
        .zip(fields(new))
        .filter(|((_, a), (_, b))| a != b)
        .map(|((k, a), (_, b))| (k, a, b))
        .collect()
}

pub const ASSISTANT_SOUL: &str = include_str!("../../../data/bots/assistant/SOUL.md");
pub const ASSISTANT_DEF: &str = include_str!("../../../data/bots/assistant/bot.toml");
