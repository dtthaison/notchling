const HIDDEN: &str = "***";
const WORDS: [&str; 11] = [
    "key",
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
const PREFIXES: [&str; 11] = [
    "github_pat_",
    "ghp_",
    "gho_",
    "ghs_",
    "ghu_",
    "ghr_",
    "glpat-",
    "sk-",
    "xox",
    "AKIA",
    "AIza",
];
const MIN_TOKEN: usize = 16;
const MIN_SEGMENT: usize = 20;

fn credential_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    WORDS.iter().any(|w| name.contains(w))
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')
}

fn token_start(run: &str) -> Option<usize> {
    let bytes = run.as_bytes();
    (0..run.len()).find(|&i| {
        run.is_char_boundary(i)
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            && run.len() - i >= MIN_TOKEN
            && PREFIXES.iter().any(|p| run[i..].starts_with(p))
    })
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

fn opaque_segment(segment: &str) -> bool {
    segment.len() >= MIN_SEGMENT
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        && segment.chars().any(|c| c.is_ascii_alphabetic())
        && segment.chars().any(|c| c.is_ascii_digit())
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
        Some((_, host)) => format!("{scheme}://{HIDDEN}@{host}{tail}"),
        None => format!("{scheme}://{authority}{tail}"),
    }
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
        let pairs: Vec<String> = query
            .split('&')
            .map(|pair| match pair.split_once('=') {
                Some((key, _)) if credential_name(key) => format!("{key}={HIDDEN}"),
                _ => pair.to_string(),
            })
            .collect();
        out.push_str(&pairs.join("&"));
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    tokens(&out)
}

fn header(text: &str) -> String {
    match text.split_once(':') {
        Some((name, _)) if credential_name(name) => format!("{name}: {HIDDEN}"),
        _ => tokens(text),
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
        if self.hide_line {
            return HIDDEN.to_string();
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
        if matches!(bare, "-t" | "-k") {
            self.hide_next = true;
            return word.to_string();
        }
        if let Some(flag) = bare.strip_prefix("--") {
            match flag.split_once('=') {
                Some((name, value)) if matches!(name, "header" | "headers") => {
                    return format!("--{name}={}", header(value));
                }
                Some((name, _)) if credential_name(name) => {
                    return format!("--{name}={HIDDEN}");
                }
                None if credential_name(flag) => {
                    self.hide_next = true;
                    return word.to_string();
                }
                _ => {}
            }
        }
        if let Some((flag, _)) = bare
            .strip_prefix('-')
            .filter(|f| !f.starts_with('-'))
            .and_then(|f| f.split_once('='))
        {
            if matches!(flag, "t" | "k") {
                return format!("-{flag}={HIDDEN}");
            }
        }
        if let Some((name, _)) = bare.split_once('=') {
            if identifier(name) && credential_name(name) {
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
        self.hide_next = false;
        self.header_next = false;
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
