use crate::rules::comparable;
use crate::sandbox::quoted;
use crate::shell_denied::{touched, Touch};
use crate::tools::paths;
use globset::GlobMatcher;
use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write;
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) const RULE_REFUSED: &str = "[A deny rule covers";
const WALK_MOST: usize = 200_000;
const WALK_LONGEST: Duration = Duration::from_secs(2);
const TEXT_MOST: usize = 256 * 1024;
const LINES_MOST: usize = 50;
const WORDS_MOST: usize = 2_000;
const NOT_PERMITTED: &str = "operation not permitted";
const ANY_CASE: bool = cfg!(any(target_os = "macos", windows));

pub(crate) struct HiddenRule {
    pub rule: String,
    pub reads: bool,
    pub starts: Vec<String>,
    pub matchers: Vec<GlobMatcher>,
}

impl HiddenRule {
    fn covers(&self, path: &Path) -> bool {
        let path = comparable(path);
        self.matchers.iter().any(|matcher| matcher.is_match(&path))
    }
}

#[derive(Default)]
pub(crate) struct Hidden(pub Vec<HiddenRule>);

pub(crate) struct Compiled {
    pub text: String,
    pub unexpressed: Vec<String>,
    pub short: Option<Short>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Short {
    Scan,
    Size,
}

impl Hidden {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn unreadable(&self, path: &Path) -> bool {
        self.hiding(path).is_some()
    }

    pub fn hiding(&self, path: &Path) -> Option<&str> {
        if self.0.is_empty() {
            return None;
        }
        let real = paths::real(path).ok();
        self.0
            .iter()
            .filter(|rule| rule.reads)
            .find(|rule| rule.covers(path) || real.as_ref().is_some_and(|real| rule.covers(real)))
            .map(|rule| rule.rule.as_str())
    }

    pub fn only_walks(&self, cwd: &Path, command: &str) -> bool {
        let touched = touched(command, cwd, None);
        !touched.unread
            && !touched.git
            && touched.found.iter().all(|touch| {
                let (Touch::Read(path)
                | Touch::ReadTree(path, _)
                | Touch::Printed(path)
                | Touch::Write(path)
                | Touch::WriteTree(path)) = touch;
                !self.covers_any(path) && !self.covers_any(&path.join("_"))
            })
    }

    fn covers_any(&self, path: &Path) -> bool {
        let real = paths::real(path).ok();
        self.0
            .iter()
            .any(|rule| rule.covers(path) || real.as_ref().is_some_and(|real| rule.covers(real)))
    }

    pub fn refused_a_file(&self, output: &str, failed: bool) -> bool {
        let mut before = ["", ""];
        let (mut explained, mut coded) = (false, false);
        let mut seen = 0;
        for line in output.lines() {
            if refusal(line) {
                seen += 1;
                if seen > LINES_MOST {
                    break;
                }
                let spoken = says_refused(line);
                let mut named = subjects(line);
                named.retain(|path| spoken || path.starts_with('/'));
                if of_network(line, &before) {
                    explained = true;
                } else if named.is_empty() && !spoken {
                    coded = true;
                } else if !named.is_empty() && named.iter().all(|path| self.away(path)) {
                    explained = true;
                } else {
                    return true;
                }
            }
            before = [before[1], line];
        }
        failed && coded && !explained
    }

    fn away(&self, path: &str) -> bool {
        let path = Path::new(path);
        path.is_absolute() && !self.covers_any(path) && !self.covers_any(&path.join("_"))
    }

    fn named_note(&self, cwd: &Path, command: &str, output: &str) -> Option<String> {
        let rule = self.named_in(cwd, output)?;
        Some(if self.only_walks(cwd, command) {
            format!("\n[Some files here are left out because of a deny rule ({rule}). Their names can be listed, but what's in them stays off limits: don't run this without the sandbox to get at it. Go on without them.]")
        } else {
            format!("\n{RULE_REFUSED} what this command tried to reach ({rule}), so the sandbox refused it. It stays off limits: don't run this without the sandbox to get at it, and don't look for another way to it. Go on without it, or tell the user.]")
        })
    }

    fn untraced_note(
        &self,
        cwd: &Path,
        command: &str,
        output: &str,
        failed: bool,
    ) -> Option<String> {
        let refused = !self.is_empty() && self.refused_a_file(output, failed);
        if !refused || self.only_walks(cwd, command) {
            return None;
        }
        Some(if !failed {
            String::from("\n[This names a refused file. If a deny rule covers it, it stays off limits: don't ask to run without the sandbox for it.]")
        } else {
            format!("\n{RULE_REFUSED} some files here and this refusal can't be traced, so a run without the sandbox goes to the user. If it was one of those files, it stays off limits: don't ask to run without the sandbox for it.]")
        })
    }

    pub fn rule_note(&self, cwd: &Path, command: &str, output: &str) -> String {
        self.named_note(cwd, command, output)
            .or_else(|| self.untraced_note(cwd, command, output, false))
            .unwrap_or_default()
    }

    pub fn note(&self, cwd: &Path, command: &str, output: &str, plan: bool) -> String {
        if let Some(note) = self.named_note(cwd, command, output) {
            return note;
        }
        let mut note = String::from(if plan {
            "\n[Sandbox denied this command. Leave Plan mode before asking to run unsandboxed.]"
        } else {
            "\n[Sandbox denied this command. Set unsandboxed: true to ask the user to run it outside the sandbox.]"
        });
        if let Some(untraced) = self.untraced_note(cwd, command, output, true) {
            note.push_str(&untraced);
        } else if !self.is_empty() && !plan {
            note.push_str("\n[If it was a file that a deny rule covers, it stays off limits: don't ask to run without the sandbox for it.]");
        }
        note
    }

    pub fn named_in(&self, cwd: &Path, output: &str) -> Option<&str> {
        if self.is_empty() {
            return None;
        }
        let mut left = WORDS_MOST;
        for line in output.lines().filter(|line| refusal(line)).take(LINES_MOST) {
            let words = line.split(['\'', '"', '`', ':', ' ', '\t', ',', '(', ')']);
            let spaced = line.split(['\'', '"', ':']).map(str::trim);
            for word in words.chain(spaced).filter(|word| !word.is_empty()) {
                left = left.checked_sub(1)?;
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

fn refusal(line: &str) -> bool {
    says_refused(line)
        || line
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("eperm"))
}

fn says_refused(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    line.contains(NOT_PERMITTED) || line.contains(" deny(")
}

fn paths_in(text: &str) -> Vec<&str> {
    let quoted: Vec<&str> = text.split(['\'', '"', '`']).skip(1).step_by(2).collect();
    if !quoted.is_empty() {
        return quoted;
    }
    let starts = |at: usize| {
        text[..at]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace)
    };
    text.match_indices('/')
        .find(|(at, _)| starts(*at))
        .map(|(at, _)| text[at..].trim_end_matches([' ', ':', ',', '.', ';', '(', ')', ']']))
        .into_iter()
        .collect()
}

fn subjects(line: &str) -> Vec<&str> {
    let (before, after) = match line.to_ascii_lowercase().find(NOT_PERMITTED) {
        Some(at) => (&line[..at], &line[at + NOT_PERMITTED.len()..]),
        None => ("", line),
    };
    let found = paths_in(after);
    if !found.is_empty() {
        return found;
    }
    let before = before.trim_end_matches([':', ' ']);
    paths_in(before.rsplit(": ").next().unwrap_or(before))
}

fn of_network(line: &str, before: &[&str]) -> bool {
    const WORDS: &[&str] = &[
        "bind",
        "connect",
        "getaddrinfo",
        "listen",
        "network-bind",
        "network-inbound",
        "network-outbound",
        "sendto",
        "socket",
        "tcp",
        "udp",
    ];
    const CALLS: &[&str] = &[".bind(", ".connect(", "create_connection("];
    let line = line.to_ascii_lowercase();
    line.split_whitespace()
        .filter(|token| !token.contains('/'))
        .map(|token| token.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .map(|token| token.split('(').next().unwrap_or(token))
        .any(|word| WORDS.contains(&word))
        || !line.contains('/')
            && before
                .iter()
                .any(|line| CALLS.iter().any(|call| line.contains(call)))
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
    if ANY_CASE && !negated {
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
                if chars.next_if_eq(&'*').is_some() && depth > 0 {
                    return None;
                }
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
            '/' if depth > 0 => return None,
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
    loose: Option<Loose>,
    glob: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Loose {
    head: PathBuf,
    depth: Option<usize>,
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
            loose: None,
            glob: false,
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
        loose: (count < last).then(|| Loose {
            head: PathBuf::from(&head),
            depth: parts
                .iter()
                .all(Option::is_some)
                .then(|| parts.len() - count),
        }),
        glob: true,
    })
}

fn guard_matches(
    loose: &[(&HiddenRule, Loose)],
    writable: &[PathBuf],
    anchors: &mut BTreeSet<PathBuf>,
    cancel: &AtomicBool,
    longest: Duration,
) -> bool {
    let until = Instant::now() + longest;
    let late = || cancel.load(Ordering::SeqCst) || Instant::now() >= until;
    let wanted = |path: &Path| {
        loose.iter().any(|(_, loose)| {
            loose.depth.is_none_or(|depth| {
                path.strip_prefix(&loose.head)
                    .is_ok_and(|below| below.components().count() < depth)
            })
        })
    };
    let starts: BTreeSet<&Path> = loose
        .iter()
        .flat_map(|(_, loose)| {
            let head = loose.head.as_path();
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
            if left == 0 || late() {
                return false;
            }
            left -= 1;
            let path = entry.path();
            if loose.iter().any(|(rule, _)| rule.covers(&path)) {
                anchors.extend(path.ancestors().skip(1).map(Path::to_path_buf));
            } else if entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry.file_name() != ".git"
                && wanted(&path)
            {
                waiting.push_back(path);
            }
        }
    }
    true
}

pub(crate) fn compile(hidden: &Hidden, writable: &[PathBuf], cancel: &AtomicBool) -> Compiled {
    compile_within(hidden, writable, cancel, WALK_LONGEST, TEXT_MOST)
}

fn compile_within(
    hidden: &Hidden,
    writable: &[PathBuf],
    cancel: &AtomicBool,
    longest: Duration,
    most: usize,
) -> Compiled {
    let mut text = String::new();
    let mut anchors = BTreeSet::new();
    let mut unexpressed = Vec::new();
    let mut loose = Vec::new();
    let mut short = None;
    for rule in &hidden.0 {
        let mut whole = true;
        for start in &rule.starts {
            let Some(shape) = shape(start) else {
                whole = false;
                continue;
            };
            whole &= !shape.glob || rule.rule.is_ascii();
            let filters = shape.filters;
            if rule.reads {
                let _ = writeln!(
                    text,
                    "(deny file-read-xattr file-write* file-clone {filters})\n(deny file-read-data (require-all (require-not (vnode-type DIRECTORY)) (require-any {filters})))"
                );
            } else {
                let _ = writeln!(text, "(deny file-write* {filters})");
            }
            anchors.extend(shape.ancestors);
            loose.extend(shape.loose.map(|loose| (rule, loose)));
        }
        if !whole {
            unexpressed.push(rule.rule.clone());
        }
    }
    if hidden.0.iter().any(|rule| rule.reads) {
        text.push_str("(deny file-clone (vnode-type DIRECTORY))\n");
    }
    if !guard_matches(&loose, writable, &mut anchors, cancel, longest) {
        short = Some(Short::Scan);
        for (rule, _) in &loose {
            if !unexpressed.contains(&rule.rule) {
                unexpressed.push(rule.rule.clone());
            }
        }
    }
    let mut guards = String::new();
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
            guards,
            "(deny file-write-unlink (literal {name}) (regex #\"^{any}$\"))"
        );
    }
    if text.len() + guards.len() <= most {
        text.push_str(&guards);
    } else {
        short = Some(Short::Size);
        unexpressed = hidden.0.iter().map(|rule| rule.rule.clone()).collect();
        if text.len() > most {
            text.clear();
        }
    }
    Compiled {
        text,
        unexpressed,
        short,
    }
}

#[cfg(all(test, unix))]
#[path = "sandbox_rules_tests.rs"]
mod tests;

#[cfg(all(test, windows))]
mod windows_tests {
    #[test]
    fn a_rule_covers_a_path_however_windows_writes_it() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("secret")).unwrap();
        std::fs::write(root.path().join("secret").join("x.txt"), "x").unwrap();
        let mut flags = crate::rules::Lists::default();
        flags.deny = vec!["Read(secret/**)".into()];
        let agent = root.path().join(".agent");
        let rules = crate::rules::Rules::load(&agent, root.path(), None, &flags).unwrap();
        let long = root.path().canonicalize().unwrap();
        assert!(rules
            .hidden()
            .unreadable(&long.join("secret").join("x.txt")));
    }
}
