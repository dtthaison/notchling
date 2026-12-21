use super::{MAX_LINE, MAX_TOKEN};

const SECRET_STARTS: &[&str] = &[
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
];

const SECRET_MARKS: &[&str] = &["bearer", "-----begin"];

const SECRET_NAMES: &[&str] = &[
    "key",
    "token",
    "secret",
    "password",
    "passwd",
    "pwd",
    "passphrase",
];

const EXACT_NAMES: &[&str] = &["pin"];

const SECRET_VERBS: &[&str] = &["is", "was", "are", "were", "for"];

const SIGNS: &[&str] = &[":", "="];

const AUTH_SCHEMES: &[&str] = &["bearer", "basic"];

const USE_VERBS: &[&str] = &["use"];

pub const NAME_REACH: usize = 4;

const COMMON: &[&str] = &[
    "a",
    "an",
    "the",
    "this",
    "that",
    "these",
    "those",
    "it",
    "its",
    "is",
    "was",
    "are",
    "were",
    "be",
    "been",
    "being",
    "not",
    "no",
    "yes",
    "too",
    "very",
    "so",
    "and",
    "or",
    "but",
    "if",
    "in",
    "on",
    "at",
    "to",
    "of",
    "for",
    "from",
    "with",
    "by",
    "as",
    "here",
    "there",
    "now",
    "then",
    "still",
    "also",
    "just",
    "only",
    "my",
    "your",
    "our",
    "their",
    "his",
    "her",
    "we",
    "you",
    "they",
    "i",
    "me",
    "do",
    "does",
    "did",
    "has",
    "have",
    "had",
    "can",
    "will",
    "would",
    "should",
    "must",
    "could",
    "may",
    "might",
    "broken",
    "wrong",
    "missing",
    "invalid",
    "expired",
    "fine",
    "ok",
    "okay",
    "good",
    "bad",
    "set",
    "unset",
    "needed",
    "required",
    "empty",
    "gone",
    "ready",
    "same",
    "different",
    "correct",
    "right",
    "used",
    "unused",
    "new",
    "old",
    "test",
    "tests",
    "point",
    "part",
    "idea",
    "issue",
    "problem",
    "file",
    "files",
    "name",
    "field",
    "value",
    "budget",
    "limit",
    "size",
    "length",
    "format",
    "type",
    "case",
    "one",
    "all",
    "none",
    "every",
    "each",
    "some",
    "any",
    "more",
    "less",
    "small",
    "large",
    "big",
    "long",
    "short",
    "stale",
    "valid",
    "rotated",
    "revoked",
    "changed",
    "where",
    "what",
    "why",
    "how",
    "when",
    "which",
    "who",
];

pub const MIN_MIXED: usize = 20;
pub const MIN_JWT_PART: usize = 10;

fn bare(word: &str) -> &str {
    word.trim_matches(|c: char| !c.is_alphanumeric())
}

fn lower(word: &str) -> String {
    bare(word).to_lowercase()
}

fn names_secret(name: &str) -> bool {
    let name = lower(name);
    SECRET_NAMES.iter().any(|n| name.ends_with(n)) || EXACT_NAMES.contains(&name.as_str())
}

fn common(word: &str) -> bool {
    COMMON.contains(&lower(word).as_str())
}

fn caps_key(word: &str) -> bool {
    let word = bare(word);
    word.chars().count() >= MIN_MIXED
        && word
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_uppercase())
}

fn named_value(word: &str) -> bool {
    word.char_indices()
        .filter(|&(_, c)| matches!(c, '=' | ':'))
        .any(|(at, _)| names_secret(&word[..at]) && !bare(&word[at + 1..]).is_empty())
}

fn jwt_like(word: &str) -> bool {
    let parts: Vec<&str> = bare(word).split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        })
        && parts[0].len() >= MIN_JWT_PART
        && parts[1].len() >= MIN_JWT_PART
}

fn mixed_like(word: &str) -> bool {
    let word = bare(word);
    word.chars().count() >= MIN_MIXED
        && word.contains([':', '.'])
        && word.chars().any(|c| c.is_ascii_alphabetic())
        && word.chars().any(|c| c.is_ascii_digit())
}

fn token_like(word: &str) -> bool {
    let word = bare(word);
    word.chars().count() >= MAX_TOKEN
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-'))
}

fn userinfo_at(word: &str) -> Option<(usize, usize)> {
    let start = word.find("://")? + 3;
    let rest = &word[start..];
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let at = rest[..host_end].rfind('@')?;
    (at > 0).then_some((start, start + at))
}

pub fn masked_url(word: &str) -> Option<String> {
    let (start, end) = userinfo_at(word)?;
    Some(format!("{}…{}", &word[..start], &word[end..]))
}

fn secret_word(word: &str) -> bool {
    let lower = word
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    SECRET_STARTS.iter().any(|m| lower.starts_with(m))
        || SECRET_MARKS.iter().any(|m| lower.contains(m))
        || userinfo_at(word).is_some()
        || named_value(word)
        || token_like(word)
        || jwt_like(word)
        || mixed_like(word)
        || caps_key(word)
}

fn ends_a_name(word: &str) -> bool {
    word.len() > 1 && word.ends_with([':', '=']) && names_secret(&word[..word.len() - 1])
}

fn marks_a_value(word: &str) -> bool {
    SIGNS.contains(&word) || SECRET_VERBS.contains(&lower(word).as_str())
}

fn plain_lowercase(word: &str) -> bool {
    let word = bare(word);
    !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase())
}

fn after_scheme(words: &[&str], i: usize) -> bool {
    let scheme = lower(words[i - 1]);
    AUTH_SCHEMES.contains(&scheme.as_str()) && (scheme == "bearer" || !plain_lowercase(words[i]))
}

fn named_before(words: &[&str], i: usize) -> bool {
    i >= 2
        && marks_a_value(words[i - 1])
        && (i.saturating_sub(2 + NAME_REACH)..i - 1).any(|j| names_secret(words[j]))
}

fn used_name(words: &[&str], i: usize) -> bool {
    i >= 2 && USE_VERBS.contains(&lower(words[i - 2]).as_str()) && names_secret(words[i - 1])
}

fn secret_at(words: &[&str], i: usize) -> bool {
    if secret_word(words[i]) {
        return true;
    }
    if i == 0 || bare(words[i]).is_empty() || common(words[i]) {
        return false;
    }
    ends_a_name(words[i - 1])
        || after_scheme(words, i)
        || named_before(words, i)
        || used_name(words, i)
}

fn secret_words(text: &str) -> Vec<bool> {
    let words: Vec<&str> = text.split_whitespace().collect();
    (0..words.len()).map(|i| secret_at(&words, i)).collect()
}

pub fn looks_like_paste(text: &str) -> bool {
    text.contains("```")
        || text.lines().any(|l| l.chars().count() > MAX_LINE)
        || secret_words(text).contains(&true)
}

pub fn redact(text: &str) -> String {
    if !looks_like_paste(text) {
        return text.to_string();
    }
    let secret = secret_words(text);
    text.split_whitespace()
        .zip(secret)
        .map(|(w, s)| match (s, masked_url(w)) {
            (true, Some(url)) => url,
            (true, None) => "…".to_string(),
            (false, _) => w.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
        .replace("```", "")
}
