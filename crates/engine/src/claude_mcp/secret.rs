const PREFIXES: [&str; 21] = [
    "sk-",
    "sk_",
    "pk_live",
    "rk_live",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xoxs-",
    "AKIA",
    "ASIA",
    "AIza",
    "eyJ",
    "npm_",
    "shpat_",
];

const WORDS: [&str; 13] = [
    "key",
    "token",
    "secret",
    "password",
    "passwd",
    "pwd",
    "auth",
    "credential",
    "bearer",
    "cookie",
    "session",
    "signature",
    "sig",
];

pub fn looks_secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    WORDS.iter().any(|w| lower.contains(w))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| {
        c.is_whitespace() || matches!(c, '=' | ':' | ',' | ';' | '"' | '\'' | '?' | '&' | '/')
    })
    .filter(|w| !w.is_empty())
}

fn long_mixed(word: &str) -> bool {
    word.len() >= 32
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

pub fn looks_secret_text(text: &str) -> bool {
    if text.starts_with("Bearer ") || text.starts_with("Basic ") {
        return true;
    }
    words(text).any(|w| PREFIXES.iter().any(|p| w.starts_with(p)) || long_mixed(w))
}
