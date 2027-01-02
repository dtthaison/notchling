use super::ci_runs::{after_runner, installs, program, words};
use super::detect::{clip, commands, matches};
use super::files::{Files, MAX_READ};
use super::linters::Linter;
use super::model::Evidence;
use super::packages::{base, parent};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const PACKAGE: &[&str] = &["package.json"];
const MAKE: &[&str] = &["GNUmakefile", "makefile", "Makefile"];
const JUST: &[&str] = &["justfile", "Justfile", ".justfile"];
const CUTS: [char; 3] = [';', '|', '&'];
const KEYWORDS: &[&str] = &["if", "then", "else", "elif", "do", "while", "!", "{"];
const ASKS: &[&str] = &["if", "elif", "while", "!"];
const OR_STOP: &str = "; then exit 1";
const NPM_RUNS: &[&str] = &["run", "run-script", "test", "t", "start"];
const NPM_QUIET: &[&str] = &["-s", "--silent", "--if-present"];
const NO_SCRIPT: &[&str] = &["exec", "dlx", "x"];
const AROUND: &[&str] = &["", "pre", "post"];
const TASKS: &str = "next|ng|turbo|nx|lerna|tox|nox|hatch|pdm|mise|task|rake|gradle|gradlew|bazel|moon|wireit|run-s|run-p|npm-run-all|concurrently|sh|bash|zsh|source";
const READERS: &str = "python|python3|node|deno|ruby|perl|php|tsx|ts-node";
const SCRIPTS: &str = "*.py|*.js|*.mjs|*.cjs|*.ts|*.mts|*.rb|*.pl|*.php";
const CONTAINERS: &str = "docker|docker-compose|podman";
const LISTED: [&str; 2] = ["$(git", "ls-files"];
const JUST_ARGS: &str = "{{args}}";
const EXTENSIONS: &str = "--ext";
const RECURSIVE: &str = "--recursive";
pub(super) const HOOKED: &str = "$files-of-the-hook";
const MARKS: [char; 3] = ['@', '-', '+'];
const LAUNCHERS: &str = "npx|pnpx|bunx|npm|pnpm|yarn|bun|node|uv|uvx|pipx|poetry|pipenv|pdm|hatch|mise|mint|python|python3|bundle|xcrun|timeout|gtimeout|sh|bash";
const GLUE: &[&str] = &["exec", "dlx", "x", "run", "tool"];
const OTHER_LINTERS: &[&str] = &["golangci-lint", "ansible-lint", "cfn-lint"];
const LINT: &str = "lint";
const MAX_TARGETS: usize = 20;
const MAX_FOLLOWED: usize = 1 << 20;
const MAX_FOLDER: usize = 1024;
pub(super) const MAX_NAMED: usize = 50;

pub(super) type Folder = Option<String>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Shell {
    pub soft: bool,
    pub stops: bool,
    pub pipes: bool,
    pub last: bool,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Step {
    pub file: String,
    pub folder: Folder,
    pub line: String,
    pub shell: Shell,
}

struct Part<'s, 'p> {
    folder: &'p Folder,
    words: &'p [&'s str],
    rest: &'s str,
    asked: bool,
    either: bool,
}

#[derive(Default)]
pub(super) struct Run {
    pub named: bool,
    pub paths: Vec<String>,
    pub only: Option<String>,
    pub ends: Option<String>,
    pub deep: bool,
}

impl Run {
    pub fn cost(&self) -> usize {
        let size = |all: &Option<String>| all.as_ref().map_or(0, String::len);
        1 + self.paths.len() + size(&self.only) + size(&self.ends)
    }
}

pub(super) enum Use {
    Runs(Vec<(Run, Evidence)>),
    Unsure(String),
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
    Some(all.join("/")).filter(|folder| folder.len() <= MAX_FOLDER)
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

fn walk<'s>(from: Folder, line: &'s str, seen: &mut dyn FnMut(&Part<'s, '_>)) -> Folder {
    let shell_inside = line.contains('(') && line.contains("cd ");
    let either = line.contains("||");
    let mut folder = from.filter(|_| !shell_inside);
    let mut rest = line;
    for piece in line.split(CUTS) {
        rest = &rest[piece.len()..];
        let words = words(piece);
        let lead = words.iter().take_while(|word| KEYWORDS.contains(word));
        let (lead, words) = words.split_at(lead.count());
        seen(&Part {
            folder: &folder,
            words,
            rest,
            asked: lead.iter().any(|word| ASKS.contains(word)),
            either,
        });
        folder = moved(folder, words);
        rest = rest.get(1..).unwrap_or_default();
    }
    folder
}

pub(super) fn ends_in(from: Folder, line: &str) -> Folder {
    walk(from, line, &mut |_| {})
}

impl Shell {
    pub const ALONE: Shell = Shell {
        soft: false,
        stops: false,
        pipes: false,
        last: true,
    };

    pub fn after(mut self, line: &str) -> Shell {
        let words = words(line.split(CUTS).next().unwrap_or_default());
        let Some((&"set", flags)) = words.split_first() else {
            return self;
        };
        let short = |sign: char| {
            let mut flags = flags.iter();
            flags.any(|flag| flag.starts_with(sign) && flag.contains('e'))
        };
        let (off, stops) = (flags.contains(&"+o"), flags.contains(&"errexit"));
        let pipes = flags.contains(&"pipefail");
        self.stops = (self.stops || stops || short('-')) && !short('+') && !(off && stops);
        self.pipes = (self.pipes || pipes) && !(off && pipes);
        self
    }
}

impl Step {
    pub fn at_root(file: &str, line: String) -> Step {
        Step {
            file: file.to_string(),
            folder: Some(String::new()),
            line,
            shell: Shell::ALONE,
        }
    }

    pub fn evidence(&self) -> Evidence {
        Evidence {
            file: self.file.clone(),
            line: None,
            text: Some(clip(&self.line)),
        }
    }

    fn walk<'s>(&'s self, seen: &mut dyn FnMut(&Part<'s, '_>)) {
        walk(self.folder.clone(), &self.line, seen);
    }

    fn may_pass(&self, part: &Part) -> bool {
        let shell = self.shell;
        let to_file = part.words.last().is_some_and(|word| word.ends_with('>'));
        let rest = part.rest.get(if to_file { 2 } else { 0 }..);
        let rest = rest.unwrap_or_default().trim_start();
        let ends = shell.last && !rest.contains(';');
        let goes_on = match rest.chars().next() {
            None => !shell.stops && !shell.last,
            Some(';') => !shell.stops,
            Some('|') => !shell.pipes || !(ends || shell.stops && !rest.contains('&')),
            _ => !ends || !rest.starts_with("&&"),
        };
        let asked = part.asked && !rest.starts_with(OR_STOP);
        shell.soft || part.either || asked || goes_on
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

pub(super) fn lint_script(word: &str) -> bool {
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
    let behind = |after: &[&str]| {
        let after = [after, more].concat();
        let flags = after.iter().take_while(|word| is_flag(word)).count();
        match hides(&after[flags..]) {
            true => Call::Lost,
            false => Call::Nothing,
        }
    };
    match (tool, &own[..]) {
        (_, [first, after @ ..]) if NO_SCRIPT.contains(first) => behind(after),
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
            "-i",
            "--ignore-errors",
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
            let recipe = line.trim();
            let empty = recipe.trim_start_matches(MARKS).is_empty();
            for name in open.iter().filter(|_| !empty) {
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

    fn lines(&mut self, files: &[&str], folder: &str, name: &str) -> Option<(String, Vec<String>)> {
        if self.left == 0 {
            return None;
        }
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
        (self.left > 0).then(|| (path, lines.clone()))
    }

    fn reach(&mut self, step: &Step, part: &Part) -> (Vec<Step>, bool) {
        let (files, names, more, sure) = match call(part.words) {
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
        let may_pass = step.may_pass(part);
        let around: &[&str] = if files == PACKAGE { AROUND } else { &[""] };
        for (name, when) in names
            .iter()
            .flat_map(|name| around.iter().map(move |when| (name, when)))
        {
            let at = part.folder.as_deref();
            let found = at.and_then(|at| self.lines(files, at, &format!("{when}{name}")));
            lost |= found.is_none() && when.is_empty() && (sure || hides(part.words));
            let (file, lines) = found.unwrap_or_default();
            steps.extend(lines.into_iter().map(|line| {
                let recipe = line.trim_start_matches(MARKS);
                let marks = &line[..line.len() - recipe.len()];
                let soft = may_pass || !when.is_empty() || marks.contains('-');
                Step {
                    file: file.clone(),
                    folder: part.folder.clone(),
                    line: format!("{recipe} {more}"),
                    shell: Shell {
                        soft,
                        ..Shell::ALONE.after(recipe)
                    },
                }
            }));
        }
        (steps, lost || self.left == 0)
    }

    pub fn follow(&mut self, steps: &mut Vec<Step>) -> bool {
        let (mut lost, mut deeper) = (false, Vec::new());
        for step in steps.iter() {
            step.walk(&mut |part| {
                let (more, hidden) = self.reach(step, part);
                lost |= hidden;
                deeper.extend(more);
            });
        }
        for step in &deeper {
            step.walk(&mut |part| {
                let (more, hidden) = self.reach(step, part);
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
    let glue = |word: &&str| {
        word.starts_with(|c: char| c == '-' || c.is_ascii_digit())
            || GLUE.contains(word)
            || matches(LAUNCHERS, base(word))
    };
    let script = matches!(base(first), "npm" | "pnpm" | "yarn" | "bun") && rest.contains(&"run");
    matches(LAUNCHERS, base(first)) && !script && rest.iter().all(glue)
}

fn arguments(args: &[&str], linter: &Linter, folder: &str, config: &str) -> Option<Run> {
    let (mut run, mut ends) = (Run::default(), BTreeSet::new());
    let mut args = args.iter().copied().filter(|arg| *arg != JUST_ARGS);
    while let Some(arg) = args.next() {
        let (flag, value) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg, None),
        };
        let short = flag.get(..2).filter(|_| !flag.starts_with("--"));
        let (flag, value) = match short.filter(|short| short.len() < flag.len()) {
            Some(short) => (short, Some(&flag[2..])),
            None => (flag, value),
        };
        let among = |all: &str| all.split('|').any(|one| one == flag);
        if arg.contains("${{") {
            return None;
        } else if arg.contains('>') {
            args.by_ref().take(usize::from(arg.ends_with('>'))).count();
        } else if arg.starts_with('-') && among(linter.takes) {
            let value = value.or_else(|| args.next())?;
            if linter.takes_config.contains(&flag) {
                joined(folder, value).filter(|path| path == config)?;
                run.named = true;
            } else if flag == EXTENSIONS {
                (!value.contains('*')).then_some(())?;
                ends.extend(value.split(',').map(|end| end.trim_start_matches('.')));
            } else if flag == RECURSIVE {
                run.deep = matches!(value, "y" | "yes" | "true");
            }
        } else if arg.starts_with('-') {
            among(linter.flags).then_some(())?;
        } else if arg == HOOKED {
            run.paths.push(folder.to_string());
            run.only = Some(linter.hooked.to_string());
        } else if arg == LISTED[0] && args.next() == Some(LISTED[1]) {
            let globs: BTreeSet<&str> = args.by_ref().collect();
            let plain = |glob: &&str| glob.starts_with("*.") && !glob.contains('/');
            globs.iter().all(plain).then_some(())?;
            run.paths.push(folder.to_string());
            run.only = Some(if globs.is_empty() {
                "*".into()
            } else {
                Vec::from_iter(globs).join("|")
            });
        } else if linter.verb != Some(arg) {
            (!linter.not_runs.contains(&arg)).then_some(())?;
            run.paths.push(joined(folder, arg)?);
        }
    }
    if run.paths.is_empty() {
        linter.bare.filter(|bare| matches(bare, config))?;
        run.paths.push(folder.to_string());
    }
    let ends = Vec::from_iter(ends.iter().map(|end| format!("*.{end}")));
    run.ends = (!ends.is_empty()).then(|| ends.join("|"));
    run.paths.sort();
    run.paths.dedup();
    run.paths.truncate(MAX_NAMED);
    Some(run)
}

fn spelled(part: &Part, linter: &Linter, config: &str) -> Option<Option<Run>> {
    let words = part.words;
    let at = words.iter().position(|word| is_linter(word, linter.name))?;
    if installs(&after_runner(words)) || installs(words) {
        return None;
    }
    let (head, args) = (&words[..at], &words[at + 1..]);
    let set = linter.name.to_ascii_uppercase();
    let changed = words.iter().any(|word| word.starts_with(&set));
    let folder = part.folder.as_deref();
    let folder = folder.filter(|_| launched(head) && !changed);
    let run = folder.and_then(|folder| {
        let run = arguments(args, linter, folder, config)?;
        (run.named || under(folder, parent(config))).then_some(run)
    });
    Some(run)
}

pub(super) fn lints(steps: &[Step], linter: &Linter, config: &str) -> Use {
    let (mut runs, mut unsure) = (Vec::new(), None);
    for step in steps {
        step.walk(&mut |part| match spelled(part, linter, config) {
            None => {}
            Some(Some(run)) if runs.len() < MAX_NAMED && !step.may_pass(part) => {
                runs.push((run, step.evidence()));
            }
            Some(_) => unsure = unsure.take().or_else(|| Some(step.file.clone())),
        });
    }
    match unsure {
        _ if !runs.is_empty() => Use::Runs(runs),
        Some(file) => Use::Unsure(file),
        None => Use::No,
    }
}
