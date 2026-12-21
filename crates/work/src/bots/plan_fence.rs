use super::write_fence;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

pub const FENCE_V: u64 = 1;
pub const FENCE_DIR: &str = "bot-fences";
pub const MAX_FENCE_BYTES: usize = 16 * 1024;
pub const MAX_COMMAND: usize = 64 * 1024;
pub const MAX_LINE: usize = 4096;
pub const MAX_WORDS: usize = 64;
pub const MAX_SESSION: usize = 80;
pub const HEREDOC_COMMAND: [&str; 3] = ["notchling", "work", "report"];

pub const EXPIRED: &str = "This planning run's time is over. Nothing more is allowed.";
pub const NOT_LISTED: &str =
    "That tool is not allowed in a planning run. Read, Grep, Glob and a few listed commands are.";
pub const NO_FENCE: &str = "This planning run has no fence, so nothing is allowed.";
pub const ALLOWED: &str = "Allowed by the planning fence.";
pub const BAD_INPUT: &str = "That call could not be read, so it is refused.";
pub const OUTSIDE: &str = "That path is outside the project. Use a path inside it.";
pub const NO_ROOT: &str = "The project folder could not be found, so nothing is allowed.";
pub const NOT_ALLOWED: &str = "That shell line is not allowed. Use one listed command on one line: `git log`, `rg`, or `notchling work task|note|report|propose`.";
pub const OPERATORS: &str = "Shell operators, quotes that expand, redirects, pipes and globs are not allowed. Run one plain command.";
pub const HEREDOC: &str = "A here-document is allowed only for `notchling work report`, written as <<'EOF' ... EOF with nothing after it.";
pub const FLAG: &str = "That option can run a program or write a file, so it is refused.";
pub const TOO_LONG: &str = "That call is too long.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotFence {
    pub session: String,
    pub run: String,
    pub root: String,
    pub tools: Vec<String>,
    pub commands: Vec<String>,
    pub expires: i64,
    pub write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Deny(String),
}

fn deny(reason: &str) -> Verdict {
    Verdict::Deny(reason.to_string())
}

pub fn session_name_ok(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= MAX_SESSION
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn file_name(session: &str) -> Option<String> {
    session_name_ok(session).then(|| format!("{session}.json"))
}

impl BotFence {
    pub fn to_json(&self) -> Value {
        json!({
            "v": FENCE_V,
            "session": self.session,
            "run": self.run,
            "root": self.root,
            "tools": self.tools,
            "commands": self.commands,
            "expires": self.expires,
            "write": self.write,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_json().to_string().into_bytes()
    }

    pub fn parse(bytes: &[u8]) -> Option<BotFence> {
        if bytes.len() > MAX_FENCE_BYTES {
            return None;
        }
        let v: Value = serde_json::from_slice(bytes).ok()?;
        if v.get("v")?.as_u64()? != FENCE_V {
            return None;
        }
        let text = |key: &str| v.get(key)?.as_str().map(String::from);
        let list = |key: &str| -> Option<Vec<String>> {
            v.get(key)?
                .as_array()?
                .iter()
                .map(|x| x.as_str().map(String::from))
                .collect()
        };
        let fence = BotFence {
            session: text("session")?,
            run: text("run")?,
            root: text("root")?,
            tools: list("tools")?,
            commands: list("commands")?,
            expires: v.get("expires")?.as_i64()?,
            write: v.get("write").and_then(Value::as_bool).unwrap_or(false),
        };
        (session_name_ok(&fence.session) && Path::new(&fence.root).is_absolute()).then_some(fence)
    }
}

pub type Resolve<'a> = &'a dyn Fn(&Path) -> Option<PathBuf>;

pub fn decide(fence: &BotFence, event: &Value, now: i64, resolve: Resolve<'_>) -> Verdict {
    if now >= fence.expires {
        return deny(EXPIRED);
    }
    let Some(tool) = event.get("tool_name").and_then(Value::as_str) else {
        return deny(BAD_INPUT);
    };
    if !fence.tools.iter().any(|t| t == tool) {
        return deny(NOT_LISTED);
    }
    let Some(root) = resolve(Path::new(&fence.root)) else {
        return deny(NO_ROOT);
    };
    let input = match event.get("tool_input") {
        Some(Value::Object(map)) => map,
        _ => return deny(BAD_INPUT),
    };
    let text = |key: &str| -> Result<Option<&str>, Verdict> {
        match input.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if !s.contains('\0') => Ok(Some(s.as_str())),
            Some(_) => Err(deny(BAD_INPUT)),
        }
    };
    let verdict = match tool {
        "Read" => text("file_path").and_then(|p| match p {
            Some(p) if !p.is_empty() => inside(&root, p, resolve),
            _ => Err(deny(BAD_INPUT)),
        }),
        "Grep" => text("path")
            .and_then(|p| p.map_or(Ok(()), |p| inside(&root, p, resolve)))
            .and_then(|_| text("glob"))
            .and_then(|g| g.map_or(Ok(()), pattern_ok)),
        "Glob" => text("path")
            .and_then(|p| p.map_or(Ok(()), |p| inside(&root, p, resolve)))
            .and_then(|_| text("pattern"))
            .and_then(|g| g.map_or(Ok(()), pattern_ok)),
        "Edit" | "Write" | "MultiEdit" if fence.write => text("file_path").and_then(|p| match p {
            Some(p) => write_fence::check(&root, p)
                .map(|_| ())
                .map_err(|r| deny(write_fence::explain(r))),
            None => Err(deny(BAD_INPUT)),
        }),
        "Bash" => text("command").and_then(|c| match c {
            Some(c) => bash(fence, &root, c, resolve),
            None => Err(deny(BAD_INPUT)),
        }),
        _ => Err(deny(NOT_LISTED)),
    };
    match verdict {
        Ok(()) => Verdict::Allow,
        Err(v) => v,
    }
}

fn has_drive(s: &str) -> bool {
    s.as_bytes().get(1) == Some(&b':') && s.as_bytes()[0].is_ascii_alphabetic()
}

fn drive_root(s: &str) -> bool {
    has_drive(s) && matches!(s.as_bytes().get(2), None | Some(b'/' | b'\\'))
}

fn strip_verbatim(path: &Path) -> &Path {
    path.to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .filter(|s| drive_root(s))
        .map_or(path, Path::new)
}

fn under_root(path: &Path, root: &Path) -> bool {
    strip_verbatim(path).starts_with(strip_verbatim(root))
}

fn pattern_ok(pattern: &str) -> Result<(), Verdict> {
    if pattern.starts_with(['/', '\\', '~'])
        || has_drive(pattern)
        || pattern.split(['/', '\\']).any(|part| part == "..")
    {
        return Err(deny(OUTSIDE));
    }
    Ok(())
}

fn inside(root: &Path, raw: &str, resolve: Resolve<'_>) -> Result<(), Verdict> {
    let given = Path::new(raw);
    if !given.is_absolute() && (raw.starts_with(['/', '\\']) || has_drive(raw)) {
        return Err(deny(OUTSIDE));
    }
    let absolute = if given.is_absolute() {
        given.to_path_buf()
    } else {
        root.join(given)
    };
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    let mut at = absolute.as_path();
    let resolved = loop {
        if let Some(found) = resolve(at) {
            break found;
        }
        let (Some(parent), Some(name)) = (at.parent(), at.file_name()) else {
            return Err(deny(OUTSIDE));
        };
        rest.push(name.to_os_string());
        at = parent;
        if rest.len() > 64 {
            return Err(deny(OUTSIDE));
        }
    };
    let has_parent = absolute
        .components()
        .any(|c| matches!(c, Component::ParentDir))
        || raw.split(['/', '\\']).any(|part| part == "..");
    if has_parent && !rest.is_empty() {
        return Err(deny(OUTSIDE));
    }
    if under_root(&resolved, root) {
        Ok(())
    } else {
        Err(deny(OUTSIDE))
    }
}

fn bash(fence: &BotFence, root: &Path, command: &str, resolve: Resolve<'_>) -> Result<(), Verdict> {
    if command.len() > MAX_COMMAND {
        return Err(deny(TOO_LONG));
    }
    let (line, heredoc) = split_heredoc(command)?;
    if line.len() > MAX_LINE {
        return Err(deny(TOO_LONG));
    }
    let words = lex(line)?;
    if words.is_empty() || words.len() > MAX_WORDS {
        return Err(deny(NOT_ALLOWED));
    }
    let used = fence
        .commands
        .iter()
        .map(|c| c.split_whitespace().collect::<Vec<_>>())
        .filter(|p| !p.is_empty() && words.len() >= p.len())
        .find(|p| p.iter().zip(&words).all(|(a, b)| *a == b.as_str()))
        .ok_or_else(|| deny(NOT_ALLOWED))?;
    if heredoc && !(used.len() >= HEREDOC_COMMAND.len() && used[..3] == HEREDOC_COMMAND) {
        return Err(deny(HEREDOC));
    }
    for word in &words[used.len()..] {
        word_ok(root, &words[0], word, resolve)?;
    }
    Ok(())
}

fn split_heredoc(command: &str) -> Result<(&str, bool), Verdict> {
    let Some(newline) = command.find('\n') else {
        return Ok((command, false));
    };
    let first = command[..newline].trim_end_matches('\r');
    let body = &command[newline + 1..];
    let Some(at) = first.rfind("<<'") else {
        return Err(deny(OPERATORS));
    };
    let tag = first[at + 3..]
        .strip_suffix('\'')
        .filter(|t| {
            (1..=16).contains(&t.len()) && t.chars().all(|c| c.is_ascii_uppercase() || c == '_')
        })
        .ok_or_else(|| deny(HEREDOC))?;
    let line = first[..at].trim_end();
    let mut lines = body.split('\n');
    let mut closed = false;
    for l in lines.by_ref() {
        if l.trim_end_matches('\r') == tag {
            closed = true;
            break;
        }
    }
    if !closed || lines.any(|l| !l.trim().is_empty()) {
        return Err(deny(HEREDOC));
    }
    Ok((line, true))
}

fn lex(line: &str) -> Result<Vec<String>, Verdict> {
    #[derive(PartialEq)]
    enum Q {
        None,
        Single,
        Double,
    }
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quote = Q::None;
    for c in line.chars() {
        match quote {
            Q::Single => {
                if c == '\'' {
                    quote = Q::None;
                } else {
                    word.push(c);
                }
            }
            Q::Double => match c {
                '"' => quote = Q::None,
                '$' | '`' | '\\' | '!' | '\n' | '\r' => return Err(deny(OPERATORS)),
                _ => word.push(c),
            },
            Q::None => match c {
                ' ' | '\t' => {
                    if in_word {
                        words.push(std::mem::take(&mut word));
                        in_word = false;
                    }
                }
                '\'' => {
                    quote = Q::Single;
                    in_word = true;
                }
                '"' => {
                    quote = Q::Double;
                    in_word = true;
                }
                ';' | '&' | '|' | '<' | '>' | '(' | ')' | '{' | '}' | '`' | '$' | '\\' | '\n'
                | '\r' | '*' | '?' | '[' | ']' | '~' | '!' | '#' => return Err(deny(OPERATORS)),
                _ if c.is_control() => return Err(deny(OPERATORS)),
                _ => {
                    word.push(c);
                    in_word = true;
                }
            },
        }
    }
    if quote != Q::None {
        return Err(deny(OPERATORS));
    }
    if in_word {
        words.push(word);
    }
    Ok(words)
}

struct Banned {
    program: &'static str,
    flags: &'static [&'static str],
    abbreviated: bool,
}

const BAD_FLAGS: &[Banned] = &[
    Banned {
        program: "rg",
        flags: &["--pre", "--pre-glob", "--hostname-bin", "--config-path"],
        abbreviated: false,
    },
    Banned {
        program: "git",
        flags: &["--output", "--ext-diff", "--textconv", "--no-index"],
        abbreviated: true,
    },
];

fn banned_flag(program: &str, name: &str) -> bool {
    BAD_FLAGS.iter().filter(|b| b.program == program).any(|b| {
        b.flags
            .iter()
            .any(|f| *f == name || (b.abbreviated && name.len() > 2 && f.starts_with(name)))
    })
}

fn path_like(root: &Path, candidate: &str, resolve: Resolve<'_>) -> Result<(), Verdict> {
    let candidate = candidate.strip_prefix('@').unwrap_or(candidate);
    if candidate.is_empty() {
        return Ok(());
    }
    if candidate.starts_with(['/', '\\', '~'])
        || drive_root(candidate)
        || candidate.split(['/', '\\']).any(|part| part == "..")
    {
        return Err(deny(OUTSIDE));
    }
    match resolve(&root.join(candidate)) {
        Some(found) if !under_root(&found, root) => Err(deny(OUTSIDE)),
        _ => Ok(()),
    }
}

fn word_ok(root: &Path, program: &str, word: &str, resolve: Resolve<'_>) -> Result<(), Verdict> {
    if !word.starts_with('-') {
        return path_like(root, word, resolve);
    }
    if word.starts_with("--") {
        let (name, value) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word, None),
        };
        if banned_flag(program, name) {
            return Err(deny(FLAG));
        }
        return value.map_or(Ok(()), |v| path_like(root, v, resolve));
    }
    for (at, _) in word.char_indices().skip(1) {
        path_like(root, &word[at..], resolve)?;
    }
    Ok(())
}
