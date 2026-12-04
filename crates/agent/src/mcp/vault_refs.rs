use notchling_engine::vault::{default_vars, valid_name, Kind};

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
            .ok_or_else(|| format!("{text} has an unclosed ${{vault:...}} reference"))?;
        let (entry, field) = match after[..end].split_once(':') {
            Some((entry, "token")) => (entry, Field::Token),
            Some((entry, "password")) => (entry, Field::Password),
            Some((entry, "username")) => (entry, Field::Username),
            Some((_, other)) => {
                return Err(format!(
                    "the Vault field {other} isn't known: use token, password or username"
                ))
            }
            None => (&after[..end], Field::Token),
        };
        if !valid_name(entry) {
            return Err(format!("{entry} isn't a usable Vault entry name"));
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

pub fn variable(entry: &str, field: Field) -> String {
    match field {
        Field::Token => default_vars(entry, Kind::Token).1,
        Field::Password => default_vars(entry, Kind::Login).1,
        Field::Username => default_vars(entry, Kind::Login).0,
    }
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

pub fn shell_value(parts: &[Part]) -> String {
    let mut out = String::new();
    for part in parts {
        match part {
            Part::Text(text) => out.push_str(&quoted(text)),
            Part::Secret { entry, field } => {
                out.push_str("\"${");
                out.push_str(&variable(entry, *field));
                out.push_str("}\"");
            }
        }
    }
    if out.is_empty() {
        out.push_str("\"\"");
    }
    out
}
