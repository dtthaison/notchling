use super::ci_runs::{after_runner, installs, parts, program};
use super::detect::{commands, matches};
use super::files::{Files, MAX_READ};
use super::linters::Linter;
use super::packages::{base, parent};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const PACKAGE: &[&str] = &["package.json"];
const MAKE: &[&str] = &["GNUmakefile", "makefile", "Makefile"];
const JUST: &[&str] = &["justfile", "Justfile", ".justfile"];
const KEYWORDS: &[&str] = &["if", "then", "else", "elif", "do", "while", "!", "{"];
const NPM_RUNS: &[&str] = &["run", "run-script", "test", "t", "start"];
const NPM_QUIET: &[&str] = &["-s", "--silent", "--if-present"];
const NO_SCRIPT: &[&str] = &["exec", "dlx", "x"];
const TASKS: &str = "next|ng|turbo|nx|lerna|tox|nox|hatch|pdm|mise|task|rake|gradle|gradlew|bazel|moon|wireit|run-s|run-p|npm-run-all|concurrently|sh|bash|zsh|source";
const READERS: &str = "python|python3|node|deno|ruby|perl|php|tsx|ts-node";
const SCRIPTS: &str = "*.py|*.js|*.mjs|*.cjs|*.ts|*.mts|*.rb|*.pl|*.php";
const CONTAINERS: &str = "docker|docker-compose|podman";
const LAUNCHERS: &str = "npx|pnpx|bunx|npm|pnpm|yarn|bun|node|uv|uvx|pipx|poetry|pipenv|pdm|hatch|mise|mint|python|python3|bundle|xcrun|timeout|gtimeout|sh|bash";
const GLUE: &[&str] = &["exec", "dlx", "x", "run", "tool"];
const OTHER_LINTERS: &[&str] = &["golangci-lint", "ansible-lint", "cfn-lint"];
const LINT: &str = "lint";
const MAX_TARGETS: usize = 20;
const MAX_FOLLOWED: usize = 1 << 20;

pub(super) type Folder = Option<String>;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Step {
    pub folder: Folder,
    pub line: String,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Use {
    Runs { named: bool },
    Unsure,
    No,
}

pub(super) fn joined(folder: &str, way: &str) -> Folder {
    if way.starts_with(['/', '~', '-']) || way.contains(['$', '*', '<', '{', '`']) {
        return None;
    }
    let mut all: Vec<&str> = folder.split('/').filter(|dir| !dir.is_empty()).collect();
    for dir in way.split('/') {
        match dir {
            "" | "." => {}
            ".." => drop(all.pop()?),
            _ => all.push(dir),
        }
    }
    Some(all.join("/"))
}

pub(super) fn under(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder);
    folder.is_empty() || rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn moved(folder: Folder, words: &[&str]) -> Folder {
    match words {
        ["cd", way] => joined(&folder?, way),
        ["cd" | "pushd" | "popd", ..] => None,
        _ => folder,
    }
}

fn walk<'s>(from: Folder, line: &'s str, seen: &mut dyn FnMut(&Folder, &[&'s str])) -> Folder {
    let shell_inside = line.contains('(') && line.contains("cd ");
    let mut folder = from.filter(|_| !shell_inside);
    for words in parts(line) {
        let lead = words.iter().take_while(|word| KEYWORDS.contains(word));
        let words = &words[lead.count()..];
        seen(&folder, words);
        folder = moved(folder, words);
    }
    folder
}

pub(super) fn ends_in(from: Folder, line: &str) -> Folder {
    walk(from, line, &mut |_, _| {})
}

impl Step {
    pub fn at_root(line: String) -> Step {
        Step {
            folder: Some(String::new()),
            line,
        }
    }

    fn walk<'s>(&'s self, seen: &mut dyn FnMut(&Folder, &[&'s str])) {
        walk(self.folder.clone(), &self.line, seen);
    }
}

enum Call<'w> {
    Nothing,
    Named {
        files: &'static [&'static str],
        names: Vec<&'w str>,
        more: String,
        sure: bool,
    },
    Lost,
}

fn lint_script(word: &str) -> bool {
    let name = base(word).split('@').next().unwrap_or_default();
    let mut parts = name.split(|c: char| !c.is_ascii_alphanumeric());
    !OTHER_LINTERS.contains(&name) && parts.any(|part| part == LINT)
}

fn hides(words: &[&str]) -> bool {
    let Some((first, rest)) = program(words) else {
        return false;
    };
    let after = after_runner(words);
    let task = |word: &str| matches(TASKS, base(word));
    let local = (first.contains('/') && !first.starts_with('/') && !first.contains(".bin/"))
        || first.starts_with('$');
    let boxed =
        matches(CONTAINERS, base(first)) && rest.iter().any(|w| ["run", "exec"].contains(w));
    let by_name = after.iter().any(|word| lint_script(word));
    let by_file = matches(READERS, base(first)) && rest.iter().any(|w| matches(SCRIPTS, w));
    let installs = installs(&after) || installs(rest);
    let tasks = task(first) || after.first().is_some_and(|word| task(word));
    !installs && (tasks || local || boxed || by_file || by_name)
}

fn script<'w>(tool: &str, words: &[&'w str]) -> Call<'w> {
    let cut = words.iter().position(|word| *word == "--");
    let (own, more) = words.split_at(cut.unwrap_or(words.len()));
    let own: Vec<&str> = own
        .iter()
        .copied()
        .filter(|word| !NPM_QUIET.contains(word))
        .collect();
    let named = |name: &'w str, args: &[&str], sure: bool| Call::Named {
        files: PACKAGE,
        names: vec![name],
        more: [args, more.get(1..).unwrap_or_default()].concat().join(" "),
        sure,
    };
    let is_flag = |word: &&str| word.starts_with('-');
    match (tool, &own[..]) {
        ("npm", ["run" | "run-script", name]) if !is_flag(name) => named(name, &[], true),
        ("npm", ["t"]) => named("test", &[], true),
        ("npm", [name @ ("test" | "start")]) => named(name, &[], true),
        ("npm", own) if installs(own) => Call::Nothing,
        ("npm", own) if own.iter().any(|word| NPM_RUNS.contains(word)) => Call::Lost,
        ("npm", _) | ("pnpm" | "bun", ["ci", ..]) => Call::Nothing,
        (_, ["run", name, args @ ..]) if !is_flag(name) => named(name, args, true),
        (_, ["run", ..]) => Call::Lost,
        ("yarn", ["ci", args @ ..]) => named("ci", args, true),
        (_, own) if installs(own) || own.iter().all(is_flag) => Call::Nothing,
        (_, [first, ..]) if NO_SCRIPT.contains(first) => Call::Nothing,
        (_, [first, ..]) if is_flag(first) || first.starts_with("workspace") => Call::Lost,
        (_, [name, args @ ..]) => named(name, args, false),
        _ => Call::Nothing,
    }
}

fn targets<'w>(files: &'static [&'static str], words: &[&'w str]) -> Call<'w> {
    let moves = |word: &&str| {
        [
            "-C",
            "-f",
            "-d",
            "--directory",
            "--file",
            "--makefile",
            "--justfile",
            "--working",
        ]
        .iter()
        .any(|flag| word.starts_with(flag))
    };
    let is_target = |word: &&&str| {
        !word.starts_with(|c: char| c == '-' || c.is_ascii_digit()) && !word.contains('=')
    };
    let names: Vec<&str> = words.iter().filter(is_target).copied().collect();
    match names.is_empty() || words.iter().any(moves) {
        true => Call::Lost,
        false => Call::Named {
            files,
            names,
            more: String::new(),
            sure: true,
        },
    }
}

fn call<'w>(words: &[&'w str]) -> Call<'w> {
    let Some((first, rest)) = program(words) else {
        return Call::Nothing;
    };
    match base(first) {
        tool @ ("npm" | "pnpm" | "yarn" | "bun") => script(tool, rest),
        "make" | "gmake" => targets(MAKE, rest),
        "just" => targets(JUST, rest),
        _ if hides(words) => Call::Lost,
        _ => Call::Nothing,
    }
}

type Book = BTreeMap<String, Vec<String>>;

fn package_book(text: &str) -> Option<Book> {
    let package: Value = serde_json::from_str(text).ok()?;
    let scripts = package["scripts"].as_object().into_iter().flatten();
    let line = |(name, script): (&String, &Value)| {
        Some((name.clone(), vec![script.as_str()?.to_string()]))
    };
    Some(scripts.filter_map(line).collect())
}

fn target_book(text: &str) -> Book {
    let mut book = Book::new();
    let mut open: Vec<String> = Vec::new();
    for (_, line) in commands(text) {
        let line = line.get(1..).unwrap_or_default();
        if line.starts_with(char::is_whitespace) {
            let recipe = line.trim().trim_start_matches(['@', '-', '+']);
            for name in open.iter().filter(|_| !recipe.is_empty()) {
                let lines = book.entry(name.clone()).or_default();
                lines.push(recipe.to_string());
            }
            continue;
        }
        let rule = line.split_once(':').filter(|(names, needs)| {
            let sets = names.contains('=') || needs.trim_start_matches(':').starts_with('=');
            !sets
        });
        let Some((names, needs)) = rule else {
            open.retain(|_| line.is_empty());
            continue;
        };
        let names = names.trim_start_matches('@').split_whitespace();
        open = names.take(MAX_TARGETS).map(str::to_string).collect();
        for name in &open {
            let needs = needs.split_whitespace().map(|need| format!("make {need}"));
            book.entry(name.clone()).or_default().extend(needs);
        }
    }
    book
}

pub(super) struct Books<'a> {
    own: &'a BTreeSet<&'a str>,
    files: &'a dyn Files,
    read: BTreeMap<String, Option<Book>>,
    left: usize,
}

impl<'a> Books<'a> {
    pub fn new(own: &'a BTreeSet<&'a str>, files: &'a dyn Files) -> Books<'a> {
        Books {
            own,
            files,
            read: BTreeMap::new(),
            left: MAX_FOLLOWED,
        }
    }

    fn lines(&mut self, files: &[&str], folder: &str, name: &str) -> Option<Vec<String>> {
        let mut paths = files.iter().filter_map(|file| joined(folder, file));
        let path = paths.find(|path| self.own.contains(path.as_str()))?;
        let read = || {
            let text = self.files.read(&path, MAX_READ)?;
            match files == PACKAGE {
                true => package_book(&text),
                false => Some(target_book(&text)),
            }
        };
        let book = self.read.entry(path.clone()).or_insert_with(read);
        let lines = book.as_ref()?.get(name)?;
        let cost: usize = lines.iter().map(String::len).sum();
        self.left = self.left.saturating_sub(cost + 1);
        (self.left > 0).then(|| lines.clone())
    }

    fn reach(&mut self, folder: &Folder, words: &[&str]) -> (Vec<Step>, bool) {
        let (files, names, more, sure) = match call(words) {
            Call::Nothing => return (Vec::new(), false),
            Call::Lost => return (Vec::new(), true),
            Call::Named {
                files,
                names,
                more,
                sure,
            } => (files, names, more, sure),
        };
        let (mut steps, mut lost) = (Vec::new(), false);
        for name in names {
            let at = folder.as_deref();
            let lines = at.and_then(|at| self.lines(files, at, name));
            lost |= lines.is_none() && (sure || hides(words) || self.left == 0);
            steps.extend(lines.into_iter().flatten().map(|line| Step {
                folder: folder.clone(),
                line: format!("{line} {more}"),
            }));
        }
        (steps, lost)
    }

    pub fn follow(&mut self, steps: &mut Vec<Step>) -> bool {
        let (mut lost, mut deeper) = (false, Vec::new());
        for step in steps.iter() {
            step.walk(&mut |folder, words| {
                let (more, hidden) = self.reach(folder, words);
                lost |= hidden;
                deeper.extend(more);
            });
        }
        for step in &deeper {
            step.walk(&mut |folder, words| {
                let (more, hidden) = self.reach(folder, words);
                lost |= hidden || !more.is_empty();
            });
        }
        steps.extend(deeper);
        lost
    }
}

fn is_linter(word: &str, linter: &str) -> bool {
    base(word).split(['@', ':', '=']).next() == Some(linter)
}

fn launched(head: &[&str]) -> bool {
    let Some((first, rest)) = program(head) else {
        return true;
    };
    if matches(CONTAINERS, base(first)) {
        return rest.iter().any(|word| ["run", "exec"].contains(word));
    }
    let glue = |word: &&str| {
        word.starts_with(|c: char| c == '-' || c.is_ascii_digit())
            || GLUE.contains(word)
            || matches(LAUNCHERS, base(word))
    };
    let script = matches!(base(first), "npm" | "pnpm" | "yarn" | "bun") && rest.contains(&"run");
    matches(LAUNCHERS, base(first)) && !script && rest.iter().all(glue)
}

fn arguments(args: &[&str], linter: &Linter, folder: &Folder, config: &str) -> Option<bool> {
    let strange = |arg: &&str, flag: &str| {
        let known = linter.flags.split('|').any(|known| known == flag);
        let odd = arg.starts_with('-') && !known;
        odd || arg.contains("${{") || linter.not_runs.contains(arg)
    };
    let mut named = false;
    for (at, arg) in args.iter().enumerate() {
        let (flag, value) = arg.split_once('=').unwrap_or((arg, ""));
        let short = flag.get(..2).filter(|_| !flag.starts_with("--"));
        let short = short.unwrap_or(flag);
        if linter.takes_config.contains(&flag) {
            let next = args.get(at + 1).copied().unwrap_or_default();
            let way = if value.is_empty() { next } else { value };
            let path = folder.as_ref().and_then(|folder| joined(folder, way));
            path.filter(|path| path == config)?;
            named = true;
        } else if strange(arg, short) {
            return None;
        }
    }
    Some(named)
}

fn spelled(words: &[&str], linter: &Linter, folder: &Folder, config: &str) -> Use {
    let Some(at) = words.iter().position(|word| is_linter(word, linter.name)) else {
        return Use::No;
    };
    if installs(&after_runner(words)) || installs(words) {
        return Use::No;
    }
    let (head, args) = (&words[..at], &words[at + 1..]);
    let set = linter.name.to_ascii_uppercase();
    let changed = words.iter().any(|word| word.starts_with(&set));
    let named = arguments(args, linter, folder, config);
    let home = parent(config);
    let found = home.is_empty() || folder.as_ref().is_some_and(|folder| under(folder, home));
    match named.filter(|named| launched(head) && !changed && (*named || found)) {
        Some(named) => Use::Runs { named },
        None => Use::Unsure,
    }
}

pub(super) fn lints(steps: &[Step], linter: &Linter, config: &str) -> Use {
    let mut found = Use::No;
    for step in steps {
        let may_pass = step.line.contains("||");
        step.walk(&mut |folder, words| {
            let now = match spelled(words, linter, folder, config) {
                Use::Runs { .. } if may_pass => Use::Unsure,
                now => now,
            };
            found = match (found, now) {
                (sure @ Use::Runs { named: true }, _) | (sure, Use::No) => sure,
                (sure @ Use::Runs { .. }, Use::Unsure) => sure,
                (_, now) => now,
            };
        });
    }
    found
}
