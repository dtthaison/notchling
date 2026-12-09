use super::secret::{looks_secret_key, looks_secret_text};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Stdio,
    Http,
    Sse,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Stdio => "stdio",
            Kind::Http => "http",
            Kind::Sse => "sse",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    Local,
    User,
    Project,
}

impl Scope {
    pub fn word(self) -> &'static str {
        match self {
            Scope::Local => "local",
            Scope::User => "user",
            Scope::Project => "project",
        }
    }

    pub fn from_word(word: &str) -> Option<Scope> {
        match word {
            "local" => Some(Scope::Local),
            "user" => Some(Scope::User),
            "project" => Some(Scope::Project),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub name: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<Pair>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Pair>,
    #[serde(default)]
    pub scope: Scope,
}

pub const BAD_NAME: &str =
    "A server name starts with a letter or digit and uses letters, digits, - and _ (up to 64).";
pub const SECRET: &str = "That looks like a secret. Pick it from the Vault instead of typing it.";

pub fn valid_name(name: &str) -> bool {
    name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn valid_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && key.len() <= 128
}

fn valid_header_name(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn valid_vault_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
}

fn host_of(rest: &str) -> &str {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if let Some(inner) = authority.strip_prefix('[') {
        return inner.split(']').next().unwrap_or_default();
    }
    authority.split(':').next().unwrap_or_default()
}

pub fn check_url(url: &str) -> Result<(), String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| "The address starts with https://.".to_string())?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("That isn't a web address.".to_string());
    }
    if authority.contains('@') {
        return Err(SECRET.to_string());
    }
    let local = matches!(host_of(rest), "localhost" | "127.0.0.1" | "::1");
    match scheme {
        "https" => {}
        "http" if local => {}
        _ => {
            return Err(
                "The address starts with https:// (http:// only for localhost).".to_string(),
            )
        }
    }
    if let Some((_, tail)) = url.split_once('?') {
        let query = tail.split('#').next().unwrap_or_default();
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if !value.is_empty() && looks_secret_key(key) {
                return Err(SECRET.to_string());
            }
        }
    }
    if let Some((_, fragment)) = url.split_once('#') {
        if !fragment.is_empty() && (looks_secret_text(fragment) || fragment.contains('=')) {
            return Err(SECRET.to_string());
        }
    }
    if looks_secret_text(rest) {
        return Err(SECRET.to_string());
    }
    Ok(())
}

fn check_pairs(pairs: &[Pair], header: bool) -> Result<(), String> {
    for (i, pair) in pairs.iter().enumerate() {
        let ok = if header {
            valid_header_name(&pair.key)
        } else {
            valid_env_key(&pair.key)
        };
        if !ok {
            return Err(if header {
                "A header name uses letters, digits, - and _.".to_string()
            } else {
                "A variable name uses letters, digits and _, and doesn't start with a digit."
                    .to_string()
            });
        }
        if pairs[..i]
            .iter()
            .any(|p| p.key.eq_ignore_ascii_case(&pair.key))
        {
            return Err(format!("{} is listed twice.", pair.key));
        }
        match (&pair.value, &pair.vault) {
            (Some(_), Some(_)) | (None, None) => {
                return Err(format!("{} needs a value or a Vault entry.", pair.key))
            }
            (None, Some(entry)) => {
                if !valid_vault_name(entry) {
                    return Err(format!("{} names no Vault entry.", pair.key));
                }
            }
            (Some(value), None) => {
                if value.chars().any(|c| c == '\n' || c == '\r' || c == '\0') {
                    return Err(format!("{} holds a line break.", pair.key));
                }
                if (looks_secret_key(&pair.key) && !value.is_empty()) || looks_secret_text(value) {
                    return Err(SECRET.to_string());
                }
            }
        }
    }
    Ok(())
}

fn check_args(args: &[String]) -> Result<(), String> {
    let mut after_flag = false;
    for arg in args {
        if arg.contains('\0') {
            return Err("An argument can't hold a NUL.".to_string());
        }
        let flag = arg.starts_with('-');
        let credential_flag = flag && looks_secret_key(arg);
        if looks_secret_text(arg) || (credential_flag && arg.contains('=')) || (after_flag && !flag)
        {
            return Err(SECRET.to_string());
        }
        after_flag = credential_flag;
    }
    Ok(())
}

impl Spec {
    pub fn vault_entries(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for pair in self.env.iter().chain(&self.headers) {
            if let Some(entry) = &pair.vault {
                if !names.contains(entry) {
                    names.push(entry.clone());
                }
            }
        }
        names
    }

    pub fn check(&self) -> Result<(), String> {
        if !valid_name(&self.name) {
            return Err(BAD_NAME.to_string());
        }
        match self.kind {
            Kind::Stdio => {
                let command = self.command.as_deref().unwrap_or_default().trim();
                if command.is_empty() || command.starts_with('-') || self.url.is_some() {
                    return Err("A command server needs a command, and no address.".to_string());
                }
                if command.chars().any(char::is_control) || looks_secret_text(command) {
                    return Err("That command can't be used.".to_string());
                }
                if !self.headers.is_empty() {
                    return Err("A command server has variables, not headers.".to_string());
                }
                check_args(&self.args)?;
                check_pairs(&self.env, false)
            }
            Kind::Http | Kind::Sse => {
                let url = self.url.as_deref().unwrap_or_default().trim();
                if url.is_empty() || self.command.is_some() || !self.args.is_empty() {
                    return Err("An address server needs an address, and no command.".to_string());
                }
                if !self.env.is_empty() {
                    return Err("An address server has headers, not variables.".to_string());
                }
                check_url(url)?;
                check_pairs(&self.headers, true)
            }
        }
    }
}
