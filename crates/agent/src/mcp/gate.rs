use super::config::{self, Origin, Server, Wire};
use super::mask;
use super::vault_refs::{self, Part};
use serde_json::Value;
use std::collections::BTreeMap;

pub const SECRET: &str = "A secret never goes in an MCP server's settings: keep it in the Vault and write ${vault:<entry>} in an env or header value.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot<'a> {
    Name,
    Key,
    Env(&'a str),
    Header(&'a str),
    Arg(Option<&'a str>),
    Url,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    Secret,
    Bad(String),
}

impl Refused {
    pub fn message(&self) -> &str {
        match self {
            Refused::Secret => SECRET,
            Refused::Bad(message) => message,
        }
    }
}

fn shows_secret(text: &str, url: bool) -> bool {
    mask::text(text) != text || (url && mask::url(text) != text)
}

fn masked_after(before: Option<&str>, text: &str) -> bool {
    let pair: Vec<String> = before
        .into_iter()
        .chain(Some(text))
        .map(str::to_string)
        .collect();
    mask::args(&pair).last() != pair.last()
}

pub fn passes(slot: Slot, text: &str) -> bool {
    let Ok(parts) = vault_refs::parse(text) else {
        return false;
    };
    let url = slot == Slot::Url;
    let mut plain = String::new();
    let mut shown = String::new();
    let mut refs = 0;
    for part in &parts {
        match part {
            Part::Text(piece) => {
                if mask::has_token(piece) {
                    return false;
                }
                plain.push_str(piece);
                shown.push_str(piece);
            }
            Part::Secret { entry, .. } => {
                if shows_secret(entry, false) {
                    return false;
                }
                shown.push_str(mask::HIDDEN);
                refs += 1;
            }
        }
    }
    if mask::has_token(&plain) || shows_secret(&shown, url) {
        return false;
    }
    match slot {
        Slot::Name | Slot::Key => refs == 0,
        Slot::Env(key) | Slot::Header(key) => {
            refs > 0 || text.is_empty() || !mask::name_is_credential(key)
        }
        Slot::Arg(before) => !masked_after(before, &shown),
        Slot::Url => true,
    }
}

fn pairs(map: &BTreeMap<String, String>, header: bool) -> bool {
    map.iter().all(|(key, value)| {
        let slot = if header {
            Slot::Header(key)
        } else {
            Slot::Env(key)
        };
        passes(Slot::Key, key) && passes(slot, value)
    })
}

pub fn server_passes(server: &Server) -> bool {
    let wire = match &server.wire {
        Wire::Stdio { command, args, env } => {
            passes(Slot::Arg(None), command)
                && args.iter().enumerate().all(|(at, arg)| {
                    let before = if at == 0 { command } else { &args[at - 1] };
                    passes(Slot::Arg(Some(before)), arg)
                })
                && pairs(env, false)
        }
        Wire::Http {
            url,
            headers,
            helper,
        } => {
            passes(Slot::Url, url)
                && pairs(headers, true)
                && helper.as_deref().is_none_or(helper_passes)
        }
    };
    passes(Slot::Name, &server.name)
        && wire
        && server
            .allow_tools
            .iter()
            .chain(&server.deny_tools)
            .all(|tool| passes(Slot::Arg(None), tool))
}

pub fn shown_words(command: &str, args: &[String]) -> Vec<String> {
    let all: Vec<String> = std::iter::once(command)
        .chain(args.iter().map(String::as_str))
        .map(str::to_string)
        .collect();
    all.iter()
        .zip(mask::args(&all))
        .enumerate()
        .map(|(at, (raw, masked))| {
            let before = at.checked_sub(1).map(|i| all[i].as_str());
            if passes(Slot::Arg(before), raw) || passes(Slot::Arg(before), &masked) {
                masked
            } else {
                mask::HIDDEN.to_string()
            }
        })
        .collect()
}

fn helper_passes(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    passes(Slot::Arg(None), command)
        && words.iter().enumerate().all(|(at, word)| {
            let before = at.checked_sub(1).map(|i| words[i]);
            passes(Slot::Arg(before), word)
        })
}

pub fn shown_helper(command: &str) -> String {
    if helper_passes(command) {
        return command.to_string();
    }
    let mut words = command.split_whitespace().map(str::to_string);
    let first = words.next().unwrap_or_default();
    let rest: Vec<String> = words.collect();
    shown_words(&first, &rest).join(" ")
}

pub fn shown_pairs(map: &BTreeMap<String, String>, header: bool) -> BTreeMap<String, String> {
    map.iter()
        .map(|(key, value)| {
            let slot = if header {
                Slot::Header(key)
            } else {
                Slot::Env(key)
            };
            let shown = if passes(slot, value) {
                value.clone()
            } else {
                mask::HIDDEN.to_string()
            };
            (mask::text(key), shown)
        })
        .collect()
}

pub fn shown_url(url: &str) -> String {
    let masked = mask::url(url);
    if passes(Slot::Url, url) || passes(Slot::Url, &masked) {
        return masked;
    }
    let site = url.split_once("://").map(|(scheme, rest)| {
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        format!("{scheme}://{}", host.rsplit('@').next().unwrap_or_default())
    });
    match site {
        Some(site) if passes(Slot::Url, &site) => format!("{site}/{}", mask::HIDDEN),
        _ => mask::HIDDEN.to_string(),
    }
}

pub fn texts(value: &Value) -> bool {
    match value {
        Value::String(text) => passes(Slot::Arg(None), text),
        Value::Array(list) => list.iter().all(texts),
        Value::Object(map) => map
            .iter()
            .all(|(key, value)| passes(Slot::Key, key) && texts(value)),
        _ => true,
    }
}

pub fn checked(name: &str, body: &Value) -> Result<Server, Refused> {
    if !passes(Slot::Name, name) || !texts(body) {
        return Err(Refused::Secret);
    }
    let server = config::shape(name, body, Origin::Home).map_err(Refused::Bad)?;
    if server_passes(&server) {
        Ok(server)
    } else {
        Err(Refused::Secret)
    }
}
