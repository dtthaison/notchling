use std::fmt;

use notchling_engine::vault::entry::valid_name;
use notchling_locale as t;
use serde_json::{json, Value};

pub const MAX_NAME: usize = 56;
pub const RESERVED: &str = "local";
pub const SHOWN_MODELS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub url: &'static str,
    pub keyless: bool,
}

pub const PRESETS: [Preset; 6] = [
    Preset {
        name: "ollama",
        url: "http://localhost:11434/v1",
        keyless: true,
    },
    Preset {
        name: "lmstudio",
        url: "http://localhost:1234/v1",
        keyless: true,
    },
    Preset {
        name: "openrouter",
        url: "https://openrouter.ai/api/v1",
        keyless: false,
    },
    Preset {
        name: "deepseek",
        url: "https://api.deepseek.com/v1",
        keyless: false,
    },
    Preset {
        name: "minimax",
        url: "https://api.minimax.io/v1",
        keyless: false,
    },
    Preset {
        name: "custom",
        url: "",
        keyless: false,
    },
];

pub fn preset(name: &str) -> Option<Preset> {
    PRESETS.iter().copied().find(|p| p.name == name)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub ok: bool,
    pub reachable: bool,
    pub model: Option<String>,
    pub tools: Option<String>,
    pub context: Option<u64>,
    pub error: Option<String>,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Endpoint {
    pub name: String,
    pub preset: String,
    pub url: String,
    pub host: String,
    pub keyless: bool,
    pub entry: Option<String>,
    pub owned: bool,
    pub models: Vec<String>,
    pub probe: Option<Probe>,
    pub updated: u64,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|s| !s.is_empty())
}

pub fn parse_probe(v: &Value) -> Option<Probe> {
    if !v.is_object() {
        return None;
    }
    Some(Probe {
        ok: v.get("ok").and_then(Value::as_bool).unwrap_or(false),
        reachable: v.get("reachable").and_then(Value::as_bool).unwrap_or(false),
        model: text(v, "model"),
        tools: text(v, "tools"),
        context: v.get("context").and_then(Value::as_u64),
        error: text(v, "error"),
        at: v.get("at").and_then(Value::as_u64).unwrap_or(0),
    })
}

pub fn parse_endpoint(v: &Value) -> Option<Endpoint> {
    let name = text(v, "name")?;
    Some(Endpoint {
        name,
        preset: text(v, "preset").unwrap_or_else(|| "custom".into()),
        url: text(v, "url").unwrap_or_default(),
        host: text(v, "host").unwrap_or_default(),
        keyless: v.get("keyless").and_then(Value::as_bool).unwrap_or(true),
        entry: text(v, "entry"),
        owned: v.get("owned").and_then(Value::as_bool).unwrap_or(false),
        models: v
            .get("models")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        probe: v.get("probe").and_then(parse_probe),
        updated: v.get("updated").and_then(Value::as_u64).unwrap_or(0),
    })
}

pub fn parse_endpoints(v: &Value) -> Vec<Endpoint> {
    let mut list: Vec<Endpoint> = v
        .get("endpoints")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(parse_endpoint).collect())
        .unwrap_or_default();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub endpoint: Endpoint,
    pub created: bool,
}

pub fn parse_saved(v: &Value) -> Option<Saved> {
    let mut endpoint = parse_endpoint(v.get("endpoint")?)?;
    if endpoint.probe.is_none() {
        endpoint.probe = v.get("probe").and_then(parse_probe);
    }
    Some(Saved {
        endpoint,
        created: v.get("created").and_then(Value::as_bool).unwrap_or(false),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Untested,
    Ok,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub status: Status,
    pub line: String,
}

pub fn context_size(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        let tenths = (tokens + 50_000) / 100_000;
        if tenths.is_multiple_of(10) {
            format!("{}M", tenths / 10)
        } else {
            format!("{}.{}M", tenths / 10, tenths % 10)
        }
    } else if tokens >= 1000 {
        format!("{}k", (tokens + 500) / 1000)
    } else {
        tokens.to_string()
    }
}

pub fn check_of(probe: Option<&Probe>) -> Check {
    let Some(probe) = probe else {
        return Check {
            status: Status::Untested,
            line: t::accounts::agent_untested().to_owned(),
        };
    };
    if !probe.ok {
        let why = probe.error.as_deref().unwrap_or("");
        let head = t::accounts::agent_failed();
        return Check {
            status: Status::Failed,
            line: if why.is_empty() {
                head.to_owned()
            } else {
                format!("{head}. {why}")
            },
        };
    }
    let mut parts = vec![t::accounts::agent_ok().to_owned()];
    if let Some(tools) = &probe.tools {
        parts.push(t::accounts::agent_tools(tools));
    }
    if let Some(context) = probe.context {
        parts.push(t::accounts::agent_context(&context_size(context)));
    }
    if let Some(model) = &probe.model {
        parts.push(t::accounts::agent_checked_with(model));
    }
    Check {
        status: Status::Ok,
        line: parts.join(" · "),
    }
}

pub fn models_line(models: &[String]) -> String {
    if models.is_empty() {
        return t::accounts::agent_no_models().to_owned();
    }
    let shown = models
        .iter()
        .take(SHOWN_MODELS)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    match models.len().saturating_sub(SHOWN_MODELS) {
        0 => t::accounts::agent_models(&shown),
        more => t::accounts::agent_models_more(&shown, &more.to_string()),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EndpointRow {
    pub name: String,
    pub address: String,
    pub vault: String,
    pub status: Status,
    pub check: String,
    pub models: String,
    pub testing: bool,
}

pub fn rows(endpoints: &[Endpoint], testing: Option<&str>) -> Vec<EndpointRow> {
    endpoints
        .iter()
        .map(|e| {
            let check = check_of(e.probe.as_ref());
            let busy = testing == Some(e.name.as_str());
            EndpointRow {
                name: e.name.clone(),
                address: e.url.clone(),
                vault: match &e.entry {
                    Some(entry) => t::accounts::agent_vault_entry(entry),
                    None => t::accounts::agent_no_key().to_owned(),
                },
                status: check.status,
                check: if busy {
                    t::accounts::agent_testing().to_owned()
                } else {
                    check.line
                },
                models: models_line(&e.models),
                testing: busy,
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    Name,
    Url,
    Key,
    Entry,
}

impl Field {
    pub const ALL: [Field; 4] = [Field::Name, Field::Url, Field::Key, Field::Entry];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    None,
    Keep,
    Key,
    Entry,
}

impl Source {
    pub fn id(self) -> &'static str {
        match self {
            Source::None => "none",
            Source::Keep => "keep",
            Source::Key => "key",
            Source::Entry => "entry",
        }
    }

    pub fn parse(id: &str) -> Option<Source> {
        [Source::None, Source::Keep, Source::Key, Source::Entry]
            .into_iter()
            .find(|s| s.id() == id)
    }

    pub fn title(self) -> &'static str {
        match self {
            Source::None => t::accounts::agent_source_none(),
            Source::Keep => t::accounts::agent_source_keep(),
            Source::Key => t::accounts::agent_source_key(),
            Source::Entry => t::accounts::agent_source_entry(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Add,
    Edit,
}

#[derive(Clone, PartialEq)]
pub struct Form {
    pub mode: Mode,
    pub name: String,
    pub preset: String,
    pub url: String,
    pub source: Source,
    pub key: String,
    pub entry: String,
    pub had_key: bool,
    pub taken: Vec<String>,
    pub focus: Field,
    pub error: Option<String>,
    pub result: Option<Saved>,
}

impl fmt::Debug for Form {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Form")
            .field("mode", &self.mode)
            .field("name", &self.name)
            .field("preset", &self.preset)
            .field("url", &self.url)
            .field("source", &self.source)
            .field("key", &if self.key.is_empty() { "" } else { "hidden" })
            .field("entry", &self.entry)
            .finish()
    }
}

impl Form {
    pub fn add(existing: &[Endpoint]) -> Form {
        let first = PRESETS[0];
        Form {
            mode: Mode::Add,
            name: String::new(),
            preset: first.name.into(),
            url: first.url.into(),
            source: Source::None,
            key: String::new(),
            entry: String::new(),
            had_key: false,
            taken: existing.iter().map(|e| e.name.to_lowercase()).collect(),
            focus: Field::Name,
            error: None,
            result: None,
        }
    }

    pub fn edit(row: &Endpoint) -> Form {
        let had_key = row.entry.is_some();
        Form {
            mode: Mode::Edit,
            name: row.name.clone(),
            preset: if preset(&row.preset).is_some() {
                row.preset.clone()
            } else {
                "custom".into()
            },
            url: row.url.clone(),
            source: if had_key { Source::Keep } else { Source::None },
            key: String::new(),
            entry: String::new(),
            had_key,
            taken: Vec::new(),
            focus: Field::Url,
            error: None,
            result: None,
        }
    }

    pub fn title(&self) -> &'static str {
        match self.mode {
            Mode::Add => t::accounts::agent_form_add(),
            Mode::Edit => t::accounts::agent_form_edit(),
        }
    }

    pub fn sources(&self) -> Vec<Source> {
        let first = if self.had_key {
            Source::Keep
        } else {
            Source::None
        };
        vec![first, Source::Key, Source::Entry]
    }

    pub fn text(&self, field: Field) -> &str {
        match field {
            Field::Name => &self.name,
            Field::Url => &self.url,
            Field::Key => &self.key,
            Field::Entry => &self.entry,
        }
    }

    pub fn set_text(&mut self, field: Field, text: &str) -> bool {
        let slot = match field {
            Field::Name => &mut self.name,
            Field::Url => &mut self.url,
            Field::Key => &mut self.key,
            Field::Entry => &mut self.entry,
        };
        if slot == text {
            return false;
        }
        *slot = text.to_owned();
        self.error = None;
        true
    }

    pub fn set_preset(&mut self, name: &str) -> bool {
        let Some(chosen) = preset(name) else {
            return false;
        };
        let was = preset(&self.preset);
        let default_url = was.map(|p| p.url).unwrap_or("");
        let url_is_default = self.url.trim().is_empty() || self.url.trim() == default_url;
        self.preset = chosen.name.into();
        if url_is_default {
            self.url = chosen.url.into();
        }
        if self.mode == Mode::Add && self.source != Source::Key && self.source != Source::Entry {
            self.source = if chosen.keyless {
                Source::None
            } else {
                Source::Key
            };
        }
        self.error = None;
        true
    }

    pub fn set_source(&mut self, source: Source) -> bool {
        if !self.sources().contains(&source) || self.source == source {
            return false;
        }
        self.source = source;
        if source != Source::Key {
            self.wipe_key();
        }
        self.focus = match source {
            Source::Key => Field::Key,
            Source::Entry => Field::Entry,
            _ => self.focus,
        };
        self.error = None;
        true
    }

    pub fn shows(&self, field: Field) -> bool {
        match field {
            Field::Name => self.mode == Mode::Add,
            Field::Url => true,
            Field::Key => self.source == Source::Key,
            Field::Entry => self.source == Source::Entry,
        }
    }

    pub fn visible(&self) -> Vec<Field> {
        Field::ALL.into_iter().filter(|f| self.shows(*f)).collect()
    }

    pub fn focus_previous(&mut self) {
        let list = self.visible();
        let at = list.iter().position(|f| *f == self.focus).unwrap_or(0);
        self.focus = list[(at + list.len() - 1) % list.len()];
    }

    pub fn focus_next(&mut self) {
        let list = self.visible();
        let at = list.iter().position(|f| *f == self.focus).unwrap_or(0);
        self.focus = list[(at + 1) % list.len()];
    }

    pub fn problem(&self) -> Option<String> {
        if self.mode == Mode::Add {
            let name = self.name.trim();
            if name.is_empty() {
                return Some(t::accounts::agent_need_name().to_owned());
            }
            if name.len() > MAX_NAME {
                return Some(t::accounts::agent_name_long(&MAX_NAME.to_string()));
            }
            if !valid_name(name) {
                return Some(t::accounts::agent_name_chars().to_owned());
            }
            if name.eq_ignore_ascii_case(RESERVED) {
                return Some(t::accounts::agent_name_reserved().to_owned());
            }
            if self.taken.contains(&name.to_lowercase()) {
                return Some(t::accounts::agent_name_taken().to_owned());
            }
        }
        let url = self.url.trim();
        if url.is_empty() {
            return Some(t::accounts::agent_need_url().to_owned());
        }
        if !web_address(url) {
            return Some(t::accounts::agent_url_bad().to_owned());
        }
        match self.source {
            Source::Key if self.key.trim().is_empty() => {
                Some(t::accounts::agent_need_key().to_owned())
            }
            Source::Entry if self.entry.trim().is_empty() => {
                Some(t::accounts::agent_need_entry().to_owned())
            }
            Source::Entry if !valid_name(self.entry.trim()) => {
                Some(t::accounts::agent_name_chars().to_owned())
            }
            _ => None,
        }
    }

    pub fn can_save(&self) -> bool {
        self.result.is_none() && self.problem().is_none()
    }

    pub fn args(&self) -> Value {
        let mut args = json!({
            "name": self.name.trim(),
            "preset": self.preset,
            "url": self.url.trim(),
        });
        match self.source {
            Source::Key => args["key"] = json!(self.key.trim()),
            Source::Entry => args["vaultEntry"] = json!(self.entry.trim()),
            Source::None | Source::Keep => {}
        }
        args
    }

    pub fn wipe_key(&mut self) {
        self.key.clear();
    }
}

pub fn web_address(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    match rest {
        Some(rest) => {
            let host = rest.split(['/', '?', '#']).next().unwrap_or("");
            !host.is_empty() && !host.contains(char::is_whitespace)
        }
        None => false,
    }
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
