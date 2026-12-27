use notchling_engine::github::token_shape;

pub const HIDDEN: &str = "***";
const WORDS: [&str; 14] = [
    "key",
    "apikey",
    "pass",
    "pat",
    "token",
    "secret",
    "password",
    "passwd",
    "auth",
    "authorization",
    "bearer",
    "cookie",
    "credential",
    "session",
];
const PREFIXES: [&str; 5] = ["glpat-", "sk-", "xox", "AKIA", "AIza"];
const QUERY_KEYS: [&str; 6] = [
    "sig",
    "signature",
    "code",
    "x-amz-signature",
    "x-amz-credential",
    "x-goog-signature",
];
const SUFFIXES: [&str; 4] = ["token", "secret", "password", "apikey"];
const KEY_STEMS: [&str; 10] = [
    "access",
    "secret",
    "private",
    "api",
    "auth",
    "signing",
    "master",
    "client",
    "license",
    "encryption",
];
const MIN_TOKEN: usize = 16;
const MIN_SEGMENT: usize = 24;
const MIN_HEX_SEGMENT: usize = 48;
const MIN_URL_SEGMENT: usize = 32;

fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut after_lower = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current).to_ascii_lowercase());
            }
            after_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && after_lower {
            out.push(std::mem::take(&mut current).to_ascii_lowercase());
        }
        if c.is_ascii_lowercase() && current.len() >= 2 {
            let mut tail = current.chars().rev();
            if let (Some(last), Some(before)) = (tail.next(), tail.next()) {
                if last.is_ascii_uppercase() && before.is_ascii_uppercase() {
                    current.pop();
                    out.push(std::mem::take(&mut current).to_ascii_lowercase());
                    current.push(last);
                }
            }
        }
        after_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        current.push(c);
    }
    if !current.is_empty() {
        out.push(current.to_ascii_lowercase());
    }
    out
}

fn credential_name(name: &str) -> bool {
    words(name).iter().any(|w| {
        WORDS.contains(&w.as_str())
            || SUFFIXES.iter().any(|s| w.ends_with(s))
            || w.strip_suffix("key")
                .is_some_and(|stem| KEY_STEMS.contains(&stem))
    })
}

fn credential_query_key(key: &str) -> bool {
    credential_name(key) || QUERY_KEYS.contains(&key.to_ascii_lowercase().as_str())
}

fn json_pair() -> Option<&'static regex::Regex> {
    static PAIR: std::sync::OnceLock<Option<regex::Regex>> = std::sync::OnceLock::new();
    PAIR.get_or_init(|| {
        regex::Regex::new(r#""([A-Za-z0-9_.\-]+)"(\s*:\s*)"((?:[^"\\]|\\.)*)""#).ok()
    })
    .as_ref()
}

fn json_pairs(text: &str) -> String {
    let Some(pair) = json_pair() else {
        return text.to_string();
    };
    pair.replace_all(text, |c: &regex::Captures| {
        if credential_name(&c[1]) && !filled(&c[3]) {
            format!("\"{}\"{}\"{HIDDEN}\"", &c[1], &c[2])
        } else {
            c[0].to_string()
        }
    })
    .into_owned()
}

fn user_pass(value: &str) -> String {
    match value.split_once(':') {
        Some((user, _)) => format!("{user}:{HIDDEN}"),
        None => value.to_string(),
    }
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
}

fn token_start(run: &str) -> Option<usize> {
    let bytes = run.as_bytes();
    let known = (0..run.len()).find(|&i| {
        run.is_char_boundary(i)
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && run.len() - i >= MIN_TOKEN
            && PREFIXES.iter().any(|p| run[i..].starts_with(p))
    });
    let github = token_shape::find(run).map(|(at, _)| at);
    known.into_iter().chain(github).min()
}

pub fn has_token(text: &str) -> bool {
    tokens(text) != text
}

fn tokens(text: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        match token_start(run) {
            Some(at) => {
                out.push_str(&run[..at]);
                out.push_str(HIDDEN);
            }
            None => out.push_str(run),
        }
        run.clear();
    };
    for c in text.chars() {
        if token_char(c) {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(c);
        }
    }
    flush(&mut run, &mut out);
    out
}

fn uuid(segment: &str) -> bool {
    let parts: Vec<&str> = segment.split('-').collect();
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(p, n)| p.len() == n && p.chars().all(|c| c.is_ascii_hexdigit()))
}

fn opaque_segment(segment: &str) -> bool {
    let kinds = [
        segment.chars().any(|c| c.is_ascii_uppercase()),
        segment.chars().any(|c| c.is_ascii_lowercase()),
        segment.chars().any(|c| c.is_ascii_digit()),
    ];
    let mixed = kinds.iter().filter(|k| **k).count() >= 2;
    if segment.chars().all(|c| c.is_ascii_hexdigit()) {
        return segment.len() >= MIN_HEX_SEGMENT;
    }
    if segment.chars().all(|c| c.is_ascii_alphanumeric()) && segment.len() >= MIN_SEGMENT {
        return mixed;
    }
    segment.len() >= MIN_URL_SEGMENT
        && !uuid(segment)
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        && kinds[0]
        && mixed
}

fn path(text: &str) -> String {
    text.split('/')
        .map(|segment| {
            if opaque_segment(segment) {
                HIDDEN
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn userinfo(text: &str) -> String {
    let Some((scheme, rest)) = text.split_once("://") else {
        return text.to_string();
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let tail = path(tail);
    match authority.rsplit_once('@') {
        Some((user, host)) => {
            let kept =
                user == HIDDEN || user.split_once(':').is_some_and(|(_, pass)| pass == HIDDEN);
            let user = if kept { user } else { HIDDEN };
            format!("{scheme}://{user}@{host}{tail}")
        }
        None => format!("{scheme}://{authority}{tail}"),
    }
}

fn pairs(text: &str) -> String {
    text.split('&')
        .map(|pair| match pair.split_once('=') {
            Some((key, _)) if credential_query_key(key) => format!("{key}={HIDDEN}"),
            _ => pair.to_string(),
        })
        .collect::<Vec<_>>()
        .join("&")
}

pub fn url(text: &str) -> String {
    let (head, fragment) = match text.split_once('#') {
        Some((head, fragment)) => (head, Some(fragment)),
        None => (text, None),
    };
    let (base, query) = match head.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (head, None),
    };
    let mut out = userinfo(base);
    if let Some(query) = query {
        out.push('?');
        out.push_str(&pairs(query));
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(&pairs(fragment));
    }
    tokens(&out)
}

fn scheme_word(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "bearer" | "basic" | "token"
    )
}

fn filled(value: &str) -> bool {
    let words: Vec<&str> = value.split_whitespace().collect();
    match words.as_slice() {
        [only] => *only == HIDDEN,
        [first, last] => scheme_word(first) && *last == HIDDEN,
        _ => false,
    }
}

fn header(text: &str) -> String {
    match text.split_once(':') {
        Some((name, value)) if credential_name(name) => {
            if filled(value) {
                text.to_string()
            } else {
                format!("{name}: {HIDDEN}")
            }
        }
        Some((name, value)) => format!("{name}:{}", self::text(value)),
        None => self::text(text),
    }
}

fn identifier(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

#[derive(Default)]
struct Scrub {
    hide_next: bool,
    header_next: bool,
    user_next: bool,
    hide_line: bool,
}

impl Scrub {
    fn word(&mut self, word: &str) -> String {
        if self.hide_next {
            self.hide_next = false;
            return HIDDEN.to_string();
        }
        if self.header_next {
            self.header_next = false;
            return header(word);
        }
        if self.user_next {
            self.user_next = false;
            return user_pass(word);
        }
        if self.hide_line {
            if scheme_word(word) {
                return word.to_string();
            }
            return HIDDEN.to_string();
        }
        if word.contains("\":") || word.contains("\" :") {
            let masked = json_pairs(word);
            if masked != word {
                if masked.contains("://") {
                    return url(&masked);
                }
                return tokens(&masked);
            }
        }
        let bare = word.trim_matches(['"', '\'', ',', '{', '}']);
        if bare.eq_ignore_ascii_case("bearer") {
            self.hide_next = true;
            return word.to_string();
        }
        if let Some(name) = bare.strip_suffix(':') {
            if credential_name(name) && !name.contains("://") {
                self.hide_line = true;
                return word.to_string();
            }
        }
        if matches!(bare, "-H" | "--header" | "--headers") {
            self.header_next = true;
            return word.to_string();
        }
        if matches!(bare, "-u" | "--user") {
            self.user_next = true;
            return word.to_string();
        }
        if let Some(flag) = bare.strip_prefix("--") {
            match flag.split_once('=') {
                Some((name, value)) if matches!(name, "header" | "headers") => {
                    return format!("--{name}={}", header(value));
                }
                Some(("user", value)) => return format!("--user={}", user_pass(value)),
                Some((name, value)) if credential_name(name) && !value.is_empty() => {
                    return format!("--{name}={HIDDEN}");
                }
                None if credential_name(flag) => {
                    self.hide_next = true;
                    return word.to_string();
                }
                _ => {}
            }
        }
        if let Some(value) = bare
            .strip_prefix("-u")
            .filter(|v| !v.is_empty() && v.contains(':'))
        {
            return format!("-u{}", user_pass(value));
        }
        if let Some((name, value)) = bare.split_once('=') {
            let plain = name.strip_prefix('-').unwrap_or(name);
            if identifier(plain) && credential_name(plain) && !value.is_empty() {
                return format!("{name}={HIDDEN}");
            }
        }
        if word.contains("://") {
            return url(word);
        }
        tokens(word)
    }

    fn line(&mut self, line: &str) -> String {
        self.hide_line = false;
        let mut out = String::new();
        let mut last = 0;
        if let Some(pair) = json_pair() {
            for found in pair.captures_iter(line) {
                let Some(whole) = found.get(0) else {
                    continue;
                };
                if !credential_name(&found[1]) {
                    continue;
                }
                out.push_str(&self.words(&line[last..whole.start()]));
                out.push_str(&json_pairs(whole.as_str()));
                self.hide_next = false;
                self.header_next = false;
                self.user_next = false;
                last = whole.end();
            }
        }
        out.push_str(&self.words(&line[last..]));
        self.hide_next = false;
        self.header_next = false;
        self.user_next = false;
        out
    }

    fn words(&mut self, line: &str) -> String {
        let mut out = String::new();
        let mut rest = line;
        while !rest.is_empty() {
            let space = rest.len() - rest.trim_start().len();
            out.push_str(&rest[..space]);
            rest = &rest[space..];
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            if end > 0 {
                out.push_str(&self.word(&rest[..end]));
            }
            rest = &rest[end..];
        }
        out
    }
}

pub fn text(input: &str) -> String {
    let mut scrub = Scrub::default();
    input
        .split('\n')
        .map(|line| scrub.line(line))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn args(list: &[String]) -> Vec<String> {
    let mut scrub = Scrub::default();
    list.iter()
        .map(|arg| {
            if let Some((flag, value)) = arg
                .strip_prefix("--")
                .and_then(|rest| rest.split_once('='))
                .filter(|(flag, _)| matches!(*flag, "header" | "headers"))
            {
                return format!("--{flag}={}", header(value));
            }
            if arg.contains(char::is_whitespace) {
                let saved = (scrub.hide_next, scrub.header_next);
                if saved.0 {
                    scrub.hide_next = false;
                    return HIDDEN.to_string();
                }
                if saved.1 {
                    scrub.header_next = false;
                    return header(arg);
                }
                let out = scrub.line(arg);
                scrub.hide_line = false;
                out
            } else {
                let out = scrub.word(arg);
                if scrub.hide_line {
                    scrub.hide_line = false;
                    scrub.hide_next = true;
                }
                out
            }
        })
        .collect()
}

pub fn name_is_credential(name: &str) -> bool {
    credential_name(name)
}
