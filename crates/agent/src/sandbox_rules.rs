use crate::sandbox::quoted;
use crate::tools::paths;
use globset::GlobMatcher;
use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write;
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;

pub(crate) const RULE_REFUSED: &str = "[A deny rule covers";
const WALK_MOST: usize = 200_000;
const LINES_MOST: usize = 50;
const ANY_CASE: bool = cfg!(any(target_os = "macos", windows));

pub(crate) struct HiddenRule {
    pub rule: String,
    pub reads: bool,
    pub starts: Vec<String>,
    pub matchers: Vec<GlobMatcher>,
}

impl HiddenRule {
    fn covers(&self, path: &Path) -> bool {
        self.matchers.iter().any(|matcher| matcher.is_match(path))
    }
}

#[derive(Default)]
pub(crate) struct Hidden(pub Vec<HiddenRule>);

pub(crate) struct Compiled {
    pub text: String,
    pub unexpressed: Vec<String>,
}

impl Hidden {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn unreadable(&self, path: &Path) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let real = paths::real(path).ok();
        self.0
            .iter()
            .filter(|rule| rule.reads)
            .any(|rule| rule.covers(path) || real.as_ref().is_some_and(|real| rule.covers(real)))
    }

    pub fn named_in(&self, cwd: &Path, output: &str) -> Option<&str> {
        let refused = |line: &&str| {
            let line = line.to_ascii_lowercase();
            ["operation not permitted", "eperm", " deny("]
                .iter()
                .any(|mark| line.contains(mark))
        };
        for line in output.lines().filter(refused).take(LINES_MOST) {
            let words = line.split(['\'', '"', '`', ':', ' ', '\t', ',', '(', ')']);
            let spaced = line.split(['\'', '"', ':']).map(str::trim);
            for word in words.chain(spaced).filter(|word| !word.is_empty()) {
                let path = paths::lexical(&cwd.join(word));
                let real = paths::real(&path).ok();
                let found = self.0.iter().find(|rule| {
                    std::iter::once(&path)
                        .chain(real.as_ref())
                        .any(|path| rule.covers(path) || rule.covers(&path.join("_")))
                });
                if let Some(rule) = found {
                    return Some(&rule.rule);
                }
            }
        }
        None
    }
}

fn plain(c: char, out: &mut String) -> Option<()> {
    if c == '"' || c.is_control() {
        return None;
    }
    let (low, up): (String, String) = (c.to_lowercase().collect(), c.to_uppercase().collect());
    if ANY_CASE && low != up {
        let (open, between, close) = if c.is_ascii() {
            ('[', "", ']')
        } else {
            ('(', "|", ')')
        };
        out.push(open);
        out.push_str(&low);
        out.push_str(between);
        out.push_str(&up);
        out.push(close);
    } else {
        if ".[](){}*+?|^$\\".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    Some(())
}

fn exactly(text: &str) -> Option<String> {
    let mut out = String::new();
    for c in text.chars() {
        plain(c, &mut out)?;
    }
    Some(out)
}

fn class(chars: &mut Peekable<Chars>) -> Option<String> {
    let negated = chars.next_if(|c| matches!(c, '!' | '^')).is_some();
    let mut members = BTreeSet::new();
    let mut first = true;
    loop {
        let start = chars.next()?;
        if start == ']' && !first {
            break;
        }
        first = false;
        let mut end = start;
        if chars.next_if_eq(&'-').is_some() {
            match chars.next()? {
                ']' => {
                    members.extend([start, '-']);
                    break;
                }
                next => end = next,
            }
        }
        let odd = |c: char| !c.is_ascii() || c.is_ascii_control() || c == '"' || c == '\\';
        if odd(start) || odd(end) {
            return None;
        }
        members.extend(start..=end);
    }
    if ANY_CASE {
        let other: Vec<char> = members
            .iter()
            .flat_map(|c| [c.to_ascii_lowercase(), c.to_ascii_uppercase()])
            .collect();
        members.extend(other);
    }
    if negated {
        let special = [']', '^', '[', '-'];
        let mut out = String::from("[^");
        if members.contains(&']') {
            out.push(']');
        }
        out.extend(members.iter().filter(|c| !special.contains(c)));
        out.extend(special[1..].iter().filter(|c| members.contains(c)));
        out.push(']');
        return Some(out);
    }
    let each: Vec<String> = members
        .iter()
        .map(|c| {
            let escape = if ".[](){}*+?|^$".contains(*c) {
                "\\"
            } else {
                ""
            };
            format!("{escape}{c}")
        })
        .collect();
    (!each.is_empty()).then(|| format!("({})", each.join("|")))
}

struct Part {
    regex: String,
    literal: Option<String>,
}

fn part(text: &str) -> Option<Part> {
    let mut regex = String::new();
    let mut literal = Some(String::new());
    let mut chars = text.chars().peekable();
    let mut depth = 0;
    while let Some(c) = chars.next() {
        let empty = regex.ends_with('(') || regex.ends_with('|');
        match c {
            '*' => {
                while chars.next_if_eq(&'*').is_some() {}
                regex.push_str("[^/]*");
                literal = None;
            }
            '?' => {
                regex.push_str("[^/]");
                literal = None;
            }
            '[' => {
                regex.push_str(&class(&mut chars)?);
                literal = None;
            }
            '{' => {
                depth += 1;
                regex.push('(');
                literal = None;
            }
            ',' | '}' if depth > 0 && empty => return None,
            ',' if depth > 0 => regex.push('|'),
            '}' if depth > 0 => {
                depth -= 1;
                regex.push(')');
            }
            c => {
                let c = if c == '\\' { chars.next()? } else { c };
                plain(c, &mut regex)?;
                if let Some(literal) = literal.as_mut() {
                    literal.push(c);
                }
            }
        }
    }
    (depth == 0).then_some(Part { regex, literal })
}

fn split(pattern: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut from, mut depth, mut class, mut escaped) = (0, 0u32, false, false);
    for (at, c) in pattern.char_indices() {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match c {
            '\\' => escaped = true,
            ']' if class => class = false,
            _ if class => {}
            '[' => class = true,
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '/' if depth == 0 => {
                out.push(&pattern[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    out.push(&pattern[from..]);
    out
}

fn joined(parts: &[Option<Part>]) -> String {
    let mut out = String::new();
    let mut slash = false;
    for (at, part) in parts.iter().enumerate() {
        if slash {
            out.push('/');
        }
        match part {
            Some(part) => out.push_str(&part.regex),
            None if at + 1 == parts.len() => out.push_str(".*"),
            None => out.push_str("(.*/)?"),
        }
        slash = part.is_some();
    }
    out
}

struct Shape {
    filters: String,
    ancestors: Vec<PathBuf>,
    parents: Vec<String>,
    loose: Option<PathBuf>,
}

fn literal(path: &str) -> Option<String> {
    quoted(Path::new(path)).ok()
}

fn shape(start: &str) -> Option<Shape> {
    let names = split(start);
    let parts = names
        .iter()
        .map(|name| match *name {
            "**" => Some(None),
            name => part(name).map(Some),
        })
        .collect::<Option<Vec<_>>>()?;
    let fixed: Vec<&str> = parts
        .iter()
        .map_while(|part| part.as_ref()?.literal.as_deref())
        .collect();
    let count = fixed.len();
    let head = Some(fixed.join("/"))
        .filter(|head| !head.is_empty())
        .unwrap_or_else(|| "/".into());
    let folder = count == parts.len() || count + 1 == parts.len() && names[count] == "**";
    if folder {
        let mut filters = format!("(subpath {})", literal(&head)?);
        if ANY_CASE && head.chars().any(char::is_alphabetic) {
            let _ = write!(filters, " (regex #\"^{}(/.*)?$\")", exactly(&head)?);
        }
        return Some(Shape {
            filters,
            ancestors: Path::new(&head)
                .ancestors()
                .skip(1)
                .map(Path::to_path_buf)
                .collect(),
            parents: Vec::new(),
            loose: None,
        });
    }
    let below = if names.last() == Some(&"*") {
        ""
    } else {
        "(/.*)?"
    };
    let last = parts.len() - 1;
    Some(Shape {
        filters: format!("(regex #\"^{}{below}$\")", joined(&parts)),
        ancestors: Path::new(&head)
            .ancestors()
            .map(Path::to_path_buf)
            .collect(),
        parents: (count..last)
            .filter(|at| parts[*at].is_some())
            .map(|at| joined(&parts[..=at]))
            .collect(),
        loose: parts[..last]
            .iter()
            .any(Option::is_none)
            .then(|| PathBuf::from(&head)),
    })
}

fn guard_matches(
    loose: &[(&HiddenRule, PathBuf)],
    writable: &[PathBuf],
    anchors: &mut BTreeSet<PathBuf>,
) -> bool {
    let starts: BTreeSet<&Path> = loose
        .iter()
        .flat_map(|(_, head)| {
            let head = head.as_path();
            writable.iter().filter_map(move |root| {
                if head.starts_with(root) {
                    Some(head)
                } else {
                    root.starts_with(head).then_some(root.as_path())
                }
            })
        })
        .collect();
    let mut waiting: VecDeque<PathBuf> = starts.into_iter().map(Path::to_path_buf).collect();
    let mut left = WALK_MOST;
    while let Some(dir) = waiting.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            if left == 0 {
                return false;
            }
            left -= 1;
            let path = entry.path();
            if loose.iter().any(|(rule, _)| rule.covers(&path)) {
                anchors.extend(path.ancestors().skip(1).map(Path::to_path_buf));
            } else if entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry.file_name() != ".git"
            {
                waiting.push_back(path);
            }
        }
    }
    true
}

pub(crate) fn compile(hidden: &Hidden, writable: &[PathBuf]) -> Compiled {
    let mut text = String::new();
    let mut anchors = BTreeSet::new();
    let mut parents = BTreeSet::new();
    let mut unexpressed = Vec::new();
    let mut loose = Vec::new();
    for rule in &hidden.0 {
        let action = if rule.reads {
            "file-read* file-write*"
        } else {
            "file-write*"
        };
        let mut whole = true;
        for start in &rule.starts {
            let Some(shape) = shape(start) else {
                whole = false;
                continue;
            };
            let _ = writeln!(text, "(deny {action} {})", shape.filters);
            anchors.extend(shape.ancestors);
            parents.extend(shape.parents);
            loose.extend(shape.loose.map(|head| (rule, head)));
        }
        if !whole {
            unexpressed.push(rule.rule.clone());
        }
    }
    if !guard_matches(&loose, writable, &mut anchors) {
        for (rule, _) in &loose {
            if !unexpressed.contains(&rule.rule) {
                unexpressed.push(rule.rule.clone());
            }
        }
    }
    for path in anchors {
        if !writable.iter().any(|root| path.starts_with(root)) {
            continue;
        }
        let Some((name, any)) = path
            .to_str()
            .and_then(|path| Some((literal(path)?, exactly(path)?)))
        else {
            continue;
        };
        let _ = writeln!(
            text,
            "(deny file-write-unlink (literal {name}) (regex #\"^{any}$\"))"
        );
    }
    for parent in parents {
        let _ = writeln!(
            text,
            "(deny file-write-unlink (require-all (vnode-type DIRECTORY) (regex #\"^{parent}$\")))"
        );
    }
    Compiled { text, unexpressed }
}

#[cfg(all(test, unix))]
#[path = "sandbox_rules_tests.rs"]
mod tests;
