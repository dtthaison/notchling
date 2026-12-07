use notchling_engine::transcript::text::paste_label;
use std::borrow::Cow;

pub const OPEN: &str = "[Pasted text";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part<'a> {
    Words(&'a str),
    Paste { index: usize, label: &'a str },
}

fn placeholder_len(rest: &str) -> Option<usize> {
    let after = rest.strip_prefix(OPEN)?;
    if after.starts_with(']') {
        return Some(OPEN.len() + 1);
    }
    let counted = after.strip_prefix(" +")?;
    let digits = counted.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let tail = counted[digits..].strip_prefix(" lines]")?;
    Some(rest.len() - tail.len())
}

fn matches<'a>(text: &'a str, pastes: &[String]) -> Vec<(usize, &'a str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(body) = pastes.get(found.len()) {
        let Some(at) = text[from..].find(OPEN).map(|i| from + i) else {
            break;
        };
        match placeholder_len(&text[at..]) {
            Some(len) if text[at..at + len] == paste_label(body) => {
                found.push((at, &text[at..at + len]));
                from = at + len;
            }
            _ => from = at + OPEN.len(),
        }
    }
    found
}

pub fn parts<'a>(text: &'a str, pastes: &[String]) -> Vec<Part<'a>> {
    let found = matches(text, pastes);
    if found.is_empty() {
        return vec![Part::Words(text)];
    }
    let mut out = Vec::new();
    let mut last = 0;
    for (index, (at, label)) in found.into_iter().enumerate() {
        let words = text[last..at].trim();
        if !words.is_empty() {
            out.push(Part::Words(words));
        }
        out.push(Part::Paste { index, label });
        last = at + label.len();
    }
    let words = text[last..].trim();
    if !words.is_empty() {
        out.push(Part::Words(words));
    }
    out
}

pub fn has_pastes(text: &str, pastes: &[String]) -> bool {
    !matches(text, pastes).is_empty()
}

pub fn full_text<'a>(text: &'a str, pastes: &[String]) -> Cow<'a, str> {
    let found = matches(text, pastes);
    if found.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (index, (at, label)) in found.into_iter().enumerate() {
        out.push_str(&text[last..at]);
        out.push_str(&pastes[index]);
        last = at + label.len();
    }
    out.push_str(&text[last..]);
    Cow::Owned(out)
}

pub fn key(row: &str, index: usize) -> String {
    format!("{row}-paste-{index}")
}

#[cfg(test)]
#[path = "pastes_tests.rs"]
mod tests;
