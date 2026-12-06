use super::vault::variable;
use notchling_engine::vault::{valid_name, VaultEntry};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Secret { entry: String, field: Field },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Token,
    Password,
    Username,
}

const OPEN: &str = "${vault:";

pub fn parse(text: &str) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(OPEN) {
        if at > 0 {
            parts.push(Part::Text(rest[..at].to_string()));
        }
        let after = &rest[at + OPEN.len()..];
        let end = after
            .find('}')
            .ok_or_else(|| "a value has an unclosed ${vault:...} reference".to_string())?;
        let (entry, field) = match after[..end].split_once(':') {
            Some((entry, "token")) => (entry, Field::Token),
            Some((entry, "password")) => (entry, Field::Password),
            Some((entry, "username")) => (entry, Field::Username),
            Some(_) => {
                return Err(
                    "a ${vault:...} reference names a field that isn't known: use token, password or username"
                        .to_string(),
                )
            }
            None => (&after[..end], Field::Token),
        };
        if !valid_name(entry) {
            return Err("a ${vault:...} reference doesn't name a usable Vault entry".to_string());
        }
        parts.push(Part::Secret {
            entry: entry.to_string(),
            field,
        });
        rest = &after[end + 1..];
    }
    if !rest.is_empty() || parts.is_empty() {
        parts.push(Part::Text(rest.to_string()));
    }
    Ok(parts)
}

pub fn entries(text: &str) -> Vec<String> {
    parse(text)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|part| match part {
            Part::Secret { entry, .. } => Some(entry),
            Part::Text(_) => None,
        })
        .collect()
}

pub fn has_refs(text: &str) -> bool {
    !entries(text).is_empty()
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        if matches!(c, '"' | '\\' | '$' | '`') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

pub fn shell_value(parts: &[Part], vars: &BTreeMap<String, VaultEntry>) -> Result<String, String> {
    let mut out = String::new();
    for part in parts {
        match part {
            Part::Text(text) => out.push_str(&quoted(text)),
            Part::Secret { entry, field } => {
                let var = variable(vars, entry, *field)?;
                out.push_str(&format!(
                    "\"${{{var}:?is empty or unset: check {entry} in the Vault}}\""
                ));
            }
        }
    }
    if out.is_empty() {
        out.push_str("\"\"");
    }
    Ok(out)
}
