use regex::{Captures, Regex};
use std::sync::OnceLock;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

pub const ZWSP: char = '\u{200b}';
pub const DEFAULT_LIMIT: usize = 500;

fn regex(cell: &'static OnceLock<Option<Regex>>, pattern: &str) -> Option<&'static Regex> {
    cell.get_or_init(|| Regex::new(pattern).ok()).as_ref()
}

fn plain(text: &str) -> String {
    text.chars()
        .filter_map(|c| {
            if matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}') {
                return None;
            }
            match c.general_category() {
                GeneralCategory::Format
                | GeneralCategory::Surrogate
                | GeneralCategory::PrivateUse => None,
                GeneralCategory::Control
                | GeneralCategory::LineSeparator
                | GeneralCategory::ParagraphSeparator
                | GeneralCategory::SpaceSeparator => Some(' '),
                _ => Some(c),
            }
        })
        .collect()
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn neutralize_refs(text: &str, own: Option<u64>) -> String {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    let Some(re) = regex(
        &CELL,
        r"(?i)(?P<repo>[a-z0-9_.-]+/[a-z0-9_.-]+)?(?P<kind>#|GH-)(?P<n>[0-9]+)",
    ) else {
        return text.to_string();
    };
    re.replace_all(text, |m: &Captures| {
        let whole = m.get(0).map_or("", |w| w.as_str());
        let kind = m.name("kind").map_or("", |k| k.as_str());
        let repo = m.name("repo").map_or("", |r| r.as_str());
        let number = m.name("n").map_or("", |n| n.as_str());
        if kind != "#" {
            let before = m
                .name("kind")
                .and_then(|k| text[..k.start()].chars().next_back());
            if before.is_some_and(word_char) {
                return whole.to_string();
            }
        }
        if repo.is_empty() && own.is_some_and(|o| o.to_string() == number) {
            return whole.to_string();
        }
        format!("{repo}{kind}{ZWSP}{number}")
    })
    .into_owned()
}

fn neutralize_www(text: &str) -> String {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    let Some(re) = regex(&CELL, r"(?i)\bwww\.") else {
        return text.to_string();
    };
    re.replace_all(text, |m: &Captures| {
        let found = m.get(0).map_or("", |w| w.as_str());
        format!("{}{ZWSP}.", &found[..found.len() - 1])
    })
    .into_owned()
}

fn starts_with_number(text: &str) -> Option<(usize, char)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if !(1..=9).contains(&digits) {
        return None;
    }
    let mark = text[digits..].chars().next()?;
    matches!(mark, '.' | ')').then_some((digits, mark))
}

pub fn scrub(text: &str, limit: usize, own: Option<u64>) -> String {
    let mut s = plain(text)
        .replace('&', "&amp;")
        .replace('@', &format!("@{ZWSP}"))
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('[', "(")
        .replace(']', ")")
        .replace('`', "'")
        .replace("://", &format!(":{ZWSP}//"));
    s = neutralize_www(&s);
    s = neutralize_refs(&s, own);
    let mut collapsed = String::with_capacity(s.len());
    let mut last_space = false;
    for c in s.chars() {
        if c == ' ' {
            if !last_space {
                collapsed.push(c);
            }
            last_space = true;
        } else {
            collapsed.push(c);
            last_space = false;
        }
    }
    let mut s = collapsed.trim_matches(' ').to_string();
    if let Some((digits, mark)) = starts_with_number(&s) {
        s = format!("{}\\{mark}{}", &s[..digits], &s[digits + 1..]);
    }
    if s.starts_with(['#', '*', '+', '=', '_', '~', '-']) {
        s.insert(0, '\\');
    }
    s.chars().take(limit).collect()
}
