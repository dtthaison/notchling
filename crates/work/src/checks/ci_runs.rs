use super::build_files::uncommented;
use super::detect::{clip, is_ci, Scope};
use super::files::{Files, MAX_READ};
use super::model::Evidence;
use super::packages::base;
use serde_json::Value;

pub(super) const CHECK_SETS: &str = ".notchling/checks.json";
const TEST_LAYER: &str = "L3-tests";
const TEST_WORDS: &[&str] = &[
    "test",
    "tests",
    "nextest",
    "pytest",
    "unittest",
    "vitest",
    "jest",
    "ctest",
    "gotestsum",
    "rspec",
    "phpunit",
    "tox",
    "nox",
];
const RUNNERS: &[&str] = &[
    "cargo",
    "npm",
    "npx",
    "pnpm",
    "yarn",
    "bun",
    "bunx",
    "node",
    "deno",
    "go",
    "flutter",
    "dart",
    "swift",
    "xcodebuild",
    "make",
    "just",
    "task",
    "mvn",
    "mvnw",
    "gradle",
    "gradlew",
    "bazel",
    "python",
    "python3",
    "coverage",
    "uv",
    "poetry",
    "pipenv",
    "bundle",
    "rake",
    "php",
    "composer",
    "mix",
    "dotnet",
    "meson",
    "cypress",
    "sh",
    "bash",
];
const CONTAINERS: &[&str] = &["docker", "docker-compose", "podman"];
const DISPLAY: &str = "xvfb-run";
const TIMERS: &[&str] = &["timeout", "gtimeout"];
const BUILTINS: &[&str] = &["test", "["];
const INSTALLS: &[&str] = &["add", "ci", "i"];
const SIGNAL_FLAGS: &[&str] = &["-s", "--signal"];
const MAX_WORDS: usize = 6;

struct System {
    files: &'static str,
    limit: &'static [&'static str],
    whole_file: Option<(&'static str, &'static str)>,
    half: &'static [&'static str],
    commands: &'static [&'static str],
    pulls_in: &'static [&'static str],
}

const INHERITS: &[&str] = &["extends:", "<<:"];
const SYSTEMS: &[System] = &[
    System {
        files: ".gitlab",
        limit: &["timeout:"],
        whole_file: None,
        half: &[],
        commands: &["script:", "before_script:", "after_script:"],
        pulls_in: &["include:"],
    },
    System {
        files: ".circleci/",
        limit: &[],
        whole_file: None,
        half: &["no_output_timeout:"],
        commands: &["run:", "command:"],
        pulls_in: &[],
    },
    System {
        files: "bitbucket-pipelines",
        limit: &["max-time:"],
        whole_file: Some(("options:", "max-time:")),
        half: &[],
        commands: &["script:"],
        pulls_in: &[],
    },
    System {
        files: "azure-pipelines",
        limit: &["timeoutInMinutes:"],
        whole_file: None,
        half: &[],
        commands: &["script:", "bash:", "pwsh:", "powershell:"],
        pulls_in: &["template:"],
    },
    System {
        files: ".buildkite/",
        limit: &["timeout_in_minutes:"],
        whole_file: None,
        half: &[],
        commands: &["command:", "commands:"],
        pulls_in: &[],
    },
];
const GITLAB_DEFAULT: (&str, &str) = ("default:", "timeout:");
const UPLOAD: &str = "pipeline upload";
const MATRIX: &str = "matrix.";
const ALIASED: &[&str] = &[
    "steps:",
    "run:",
    "command:",
    "commands:",
    "script:",
    "before_script:",
    "after_script:",
    "bash:",
    "pwsh:",
    "powershell:",
];
const MAX_UNALIASED: usize = 10_000;
const MAX_ALIAS_DEPTH: usize = 4;

pub(super) struct Run {
    pub sure: bool,
    pub free: bool,
    pub some: bool,
    pub elsewhere: bool,
    pub at: Evidence,
}

#[derive(Default)]
pub(super) struct Runs {
    pub all: Vec<Run>,
    pub unread: bool,
}

pub(super) fn evidence(file: &str, at: usize, line: &str) -> Evidence {
    Evidence {
        file: file.to_string(),
        line: Some(at as u32 + 1),
        text: Some(clip(line)),
    }
}

#[derive(Clone, Copy)]
struct Line<'a> {
    at: usize,
    indent: usize,
    text: &'a str,
}

impl<'a> Line<'a> {
    fn is_entry(&self) -> bool {
        self.text == "-" || self.text.starts_with("- ")
    }

    fn bare(&self) -> &'a str {
        self.text.strip_prefix("- ").unwrap_or(self.text).trim()
    }

    fn inside(&self) -> usize {
        let key = self.text.strip_prefix("- ").map(str::trim_start);
        self.indent + key.map_or(0, |key| self.text.len() - key.len())
    }

    fn value(&self, key: &str) -> Option<&'a str> {
        self.bare().strip_prefix(key).map(str::trim)
    }

    fn sets(&self, keys: &[&str]) -> bool {
        let set = |key: &&str| {
            let value = self.value(key);
            value.is_some_and(|v| !v.is_empty() && !no_time(v))
        };
        keys.iter().any(set)
    }

    fn key(&self) -> Option<&'a str> {
        let (key, _) = self.bare().split_once(':')?;
        Some(key.trim_matches('"'))
    }
}

fn unanchored(value: &str) -> &str {
    let Some(anchored) = value.strip_prefix('&') else {
        return value;
    };
    let after = anchored.split_once(char::is_whitespace);
    after.map_or("", |(_, value)| value.trim_start())
}

fn flow(value: &str) -> Vec<&str> {
    let list = value.strip_prefix('[').and_then(|v| v.strip_suffix(']'));
    list.map_or_else(
        || vec![value],
        |list| list.split(',').map(str::trim).collect(),
    )
}

fn alias(item: &str) -> Option<&str> {
    let name = item.strip_prefix('*')?;
    (!name.is_empty() && !name.contains(char::is_whitespace)).then_some(name)
}

fn anchor<'a>(line: &Line<'a>, name: &str) -> Option<&'a str> {
    let bare = line.bare();
    let value = match bare.starts_with('&') {
        true => bare,
        false => bare.split_once(": ").map_or("", |(_, v)| v.trim_start()),
    };
    let rest = value.strip_prefix('&')?.strip_prefix(name)?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim_start())
}

struct Unaliased<'a, 'b> {
    all: &'b [Line<'a>],
    out: Vec<Line<'a>>,
    lost: Vec<Line<'a>>,
    copies: usize,
}

impl<'a> Unaliased<'a, '_> {
    fn put(&mut self, line: Line<'a>, depth: usize) {
        let keyed = ALIASED.iter().find_map(|key| line.value(key));
        let value = keyed.or_else(|| line.is_entry().then(|| line.bare()));
        let value = value.unwrap_or_default();
        let items = flow(value);
        if !items.iter().any(|item| alias(item).is_some()) {
            return self.out.push(line);
        }
        let head = line.text[..line.text.len() - value.len()].trim_end();
        self.out.push(Line { text: head, ..line });
        let indent = line.inside() + 2;
        for text in items {
            match alias(text) {
                Some(name) => self.copy(line, name, indent, depth),
                None => self.out.push(Line {
                    indent,
                    text,
                    ..line
                }),
            }
        }
    }

    fn copy(&mut self, from: Line<'a>, name: &str, indent: usize, depth: usize) {
        self.copies += 1;
        if depth >= MAX_ALIAS_DEPTH || self.out.len() + self.copies > MAX_UNALIASED {
            return self.lost.push(from);
        }
        let all = self.all;
        let mut above = all.iter().enumerate().rev();
        let found = above.find_map(|(at, line)| {
            let rest = anchor(line, name).filter(|_| line.at < from.at)?;
            Some((at, *line, rest))
        });
        let Some((at, found, rest)) = found else {
            return self.lost.push(from);
        };
        for text in flow(rest) {
            if !text.is_empty() && !text.starts_with(['|', '>']) {
                let line = Line {
                    indent,
                    text,
                    ..found
                };
                self.put(line, depth + 1);
            }
        }
        let body = match found.is_entry() && found.bare().starts_with('&') {
            true => {
                let below = all[at + 1..].iter();
                let count = below.take_while(|l| l.indent > found.indent).count();
                &all[at + 1..at + 1 + count]
            }
            false => children(all, at),
        };
        for line in body {
            let indent = indent + line.indent.saturating_sub(found.inside());
            self.put(Line { indent, ..*line }, depth + 1);
        }
    }
}

fn no_time(value: &str) -> bool {
    let value = value.trim_matches(['"', '\'']);
    let nothing = |c: char| matches!(c, '0' | '.' | 's' | 'm' | 'h' | 'd');
    value.contains('0') && value.chars().all(nothing)
}

fn lines(text: &str) -> Vec<Line<'_>> {
    text.lines()
        .enumerate()
        .map(|(at, line)| (at, uncommented(line, "#").trim_end()))
        .filter(|(_, line)| !line.trim().is_empty())
        .map(|(at, line)| Line {
            at,
            indent: line.len() - line.trim_start().len(),
            text: line.trim_start(),
        })
        .collect()
}

fn blocks<'a, 'b>(lines: &'b [Line<'a>]) -> Vec<&'b [Line<'a>]> {
    let Some(top) = lines.first().map(|line| line.indent) else {
        return Vec::new();
    };
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i].indent <= top)
        .collect();
    let ends = starts.iter().skip(1).copied().chain([lines.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&from, to)| &lines[from..to])
        .collect()
}

fn joined<'a>(lines: &[Line<'a>]) -> Vec<(Line<'a>, String)> {
    let mut out: Vec<(Line, String)> = Vec::new();
    let mut open = false;
    for line in lines {
        let text = line.text.strip_suffix('\\');
        let part = text.unwrap_or(line.text);
        match out.last_mut().filter(|_| open) {
            Some((_, command)) => {
                command.push(' ');
                command.push_str(part);
            }
            None => out.push((*line, part.to_string())),
        }
        open = text.is_some();
    }
    out
}

fn test_word(word: &str) -> bool {
    word.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| TEST_WORDS.contains(&part.to_ascii_lowercase().as_str()))
}

fn limit_flag(word: &str, next: Option<&&str>) -> bool {
    let name = word.trim_start_matches('-');
    let (name, value) = match name.split_once('=') {
        Some((name, value)) => (name, Some(value)),
        None => (name, next.copied()),
    };
    let flag = word.starts_with('-') && name.ends_with("timeout") && !name.starts_with("no-");
    flag && !value.is_some_and(no_time)
}

pub(super) fn words(command: &str) -> Vec<&str> {
    command
        .split_whitespace()
        .map(|word| word.trim_matches(['"', '\'', '(', ')']))
        .filter(|word| !word.is_empty())
        .collect()
}

pub(super) fn program<'a, 'b>(words: &'b [&'a str]) -> Option<(&'b &'a str, &'b [&'a str])> {
    let lead = |word: &&&str| {
        matches!(**word, "sudo" | "time" | "exec" | "env")
            || (word.contains('=') && !word.starts_with('-'))
    };
    words[words.iter().take_while(lead).count()..].split_first()
}

pub(super) fn installs<T: AsRef<str>>(plain: &[T]) -> bool {
    let first = plain.first().map(AsRef::as_ref);
    plain.iter().any(|w| w.as_ref() == "install") || first.is_some_and(|w| INSTALLS.contains(&w))
}

fn test_run(words: &[&str], limited: bool) -> Option<bool> {
    let (first, rest) = program(words)?;
    if TIMERS.contains(first) {
        let number =
            |w: &str| w.starts_with(['-', '$']) || w.starts_with(|c: char| c.is_ascii_digit());
        let mut args = 0;
        while let Some(word) = rest.get(args) {
            if SIGNAL_FLAGS.contains(word) {
                args += 2;
            } else if number(word) {
                args += 1;
            } else {
                break;
            }
        }
        let args = args.min(rest.len());
        let limit = rest[..args].last().is_some_and(|time| !no_time(time));
        return test_run(&rest[args..], limited || limit);
    }
    if first.ends_with(':') || BUILTINS.contains(first) {
        return None;
    }
    let program = base(first);
    let starts = |w: &&str| {
        let name = base(w);
        RUNNERS.contains(&name) || TIMERS.contains(&name) || TEST_WORDS.contains(&name)
    };
    if program == DISPLAY {
        let at = rest.iter().position(|w| starts(w) || test_word(base(w)))?;
        return test_run(&rest[at..], limited);
    }
    if CONTAINERS.contains(&program) {
        let runs = rest.iter().position(|w| matches!(*w, "run" | "exec"))? + 1;
        let at = rest[runs..].iter().position(starts)?;
        return test_run(&rest[runs + at..], limited);
    }
    let plain: Vec<&str> = rest
        .iter()
        .copied()
        .filter(|w| !w.starts_with('-'))
        .take(MAX_WORDS)
        .collect();
    let checks = program == "make" && plain.contains(&"check");
    let cypress = plain.windows(2).any(|pair| pair == ["cypress", "run"])
        || (program == "cypress" && plain.first() == Some(&"run"));
    let named = checks || cypress || plain.iter().any(|w| test_word(w));
    let by_runner = RUNNERS.contains(&program) && !installs(&plain) && named;
    let flag = |(i, word): (usize, &&str)| limit_flag(word, rest.get(i + 1));
    (test_word(program) || by_runner).then(|| limited || rest.iter().enumerate().any(flag))
}

pub(super) fn parts(command: &str) -> impl Iterator<Item = Vec<&str>> {
    command.split([';', '|', '&']).map(words)
}

pub(super) fn after_runner(command: &[&str]) -> Vec<String> {
    let Some(at) = command.iter().position(|w| RUNNERS.contains(&base(w))) else {
        return Vec::new();
    };
    let plain = command[at + 1..].iter().filter(|w| !w.starts_with('-'));
    plain.map(|w| w.to_string()).collect()
}

fn runs_in(path: &str, line: &Line, command: &str, limited: bool) -> Vec<Run> {
    parts(command)
        .filter_map(|words| test_run(&words, limited))
        .map(|limited| Run {
            sure: limited,
            free: !limited,
            some: limited,
            elsewhere: false,
            at: evidence(path, line.at, line.text),
        })
        .collect()
}

fn told(path: &str, line: &Line) -> Run {
    Run {
        sure: false,
        free: false,
        some: false,
        elsewhere: true,
        at: evidence(path, line.at, line.text),
    }
}

fn github_runs(path: &str, lines: &[Line], scope: &Scope, outside: &mut Vec<Run>) -> Vec<Run> {
    let read_here = |file: &str| is_ci(file) && scope.entries.iter().any(|(path, _)| *path == file);
    let Some(from) = lines
        .iter()
        .position(|line| line.indent == 0 && line.text == "jobs:")
    else {
        return Vec::new();
    };
    let jobs = &lines[from + 1..];
    let end = jobs.iter().position(|line| line.indent == 0);
    let limit = |line: &Line| line.sets(&["timeout-minutes:"]);
    let mut runs = Vec::new();
    for job in blocks(&jobs[..end.unwrap_or(jobs.len())]) {
        let keys = job.get(1).map_or(0, |line| line.indent);
        let own = || {
            let inner = job[1..].iter();
            inner.filter(|line| line.indent == keys && !line.is_entry())
        };
        let whole = own().any(limit);
        let called = own().find_map(|line| Some((line, line.value("uses:")?)));
        if let Some((line, file)) = called {
            match file.trim_matches(['"', '\'']).strip_prefix("./") {
                Some(file) if read_here(file) => {}
                Some(_) => runs.push(told(path, line)),
                None => outside.push(told(path, line)),
            }
        }
        let heads = |line: &Line| line.value("steps:").map(unanchored) == Some("");
        let Some(steps) = job.iter().position(heads) else {
            continue;
        };
        for step in blocks(&job[steps + 1..]) {
            let limited = whole || step.iter().any(limit);
            for (i, line) in step.iter().enumerate() {
                let Some(inline) = line.value("run:") else {
                    continue;
                };
                runs.extend(runs_in(path, line, unanchored(inline), limited));
                let inner = &step[i + 1..];
                let to = inner.iter().take_while(|l| l.indent > line.inside());
                for (line, command) in joined(&inner[..to.count()]) {
                    runs.extend(runs_in(path, &line, &command, limited));
                }
            }
        }
    }
    runs
}

fn mapping_start(lines: &[Line], key: usize) -> usize {
    let column = lines[key].inside();
    let mut at = key;
    while !lines[at].is_entry() {
        let above = (0..at).rev().find(|&i| lines[i].inside() <= column);
        match above.filter(|&i| lines[i].inside() == column) {
            Some(above) => at = above,
            None => break,
        }
    }
    at
}

fn siblings<'b>(lines: &'b [Line<'b>], key: usize) -> impl Iterator<Item = &'b Line<'b>> {
    let column = lines[key].inside();
    let start = mapping_start(lines, key);
    let below = lines[start + 1..]
        .iter()
        .take_while(move |line| line.indent >= column)
        .filter(move |line| line.indent == column && !line.is_entry());
    std::iter::once(&lines[start]).chain(below)
}

fn parent_key(lines: &[Line], key: usize) -> Option<usize> {
    let start = mapping_start(lines, key);
    let first = &lines[start];
    let above = |i: &usize| {
        let line = &lines[*i];
        line.indent < first.indent
            || (first.is_entry() && line.indent == first.indent && !line.is_entry())
    };
    (0..start).rev().find(above)
}

fn chain(lines: &[Line], key: usize) -> Vec<usize> {
    std::iter::successors(Some(key), |&key| parent_key(lines, key)).collect()
}

fn children<'a, 'b>(lines: &'b [Line<'a>], key: usize) -> &'b [Line<'a>] {
    let column = lines[key].inside();
    let under = |line: &&Line| line.indent > column || (line.indent == column && line.is_entry());
    let count = lines[key + 1..].iter().take_while(under).count();
    &lines[key + 1..key + 1 + count]
}

fn sets_under(lines: &[Line], (top, key): (&str, &str)) -> Option<usize> {
    let at = lines
        .iter()
        .position(|line| line.indent == 0 && line.text == top)?;
    let inner = children(lines, at).iter();
    inner.filter(|line| line.sets(&[key])).map(|l| l.at).next()
}

fn orb_tests<'b>(lines: &'b [Line<'b>]) -> impl Iterator<Item = &'b Line<'b>> {
    let orbs = lines.iter().position(|line| line.text == "orbs:");
    let names: Vec<&str> = orbs
        .map(|at| children(lines, at))
        .unwrap_or_default()
        .iter()
        .filter_map(|line| line.text.split_once(':'))
        .map(|(name, _)| name)
        .collect();
    lines.iter().filter(move |line| {
        let job = line.bare().trim_end_matches(':');
        let of_orb = |(orb, job): (&str, &str)| names.contains(&orb) && test_word(job);
        line.is_entry() && !job.contains(' ') && job.split_once('/').is_some_and(of_orb)
    })
}

pub(super) fn listed(text: &str, keys: &[&str]) -> Vec<(String, bool)> {
    let lines = lines(text);
    let under = |line: &Line| {
        let at = lines.iter().position(|other| other.at == line.at);
        let above = at.map(|at| chain(&lines, at)).unwrap_or_default();
        let named = |&at: &usize| lines[at].key().is_some_and(|key| keys.contains(&key));
        above.iter().skip(1).any(named)
    };
    let found = joined(&lines).into_iter();
    found
        .map(|(line, command)| {
            let under = under(&line);
            (command, under)
        })
        .collect()
}

fn matrix_values(lines: &[Line], name: &str) -> String {
    let in_matrix = |at: usize| {
        let mut above = chain(lines, at).into_iter().skip(1);
        above.any(|at| lines[at].key() == Some("matrix"))
    };
    let mut values = String::new();
    for (at, line) in lines.iter().enumerate() {
        if line.key() != Some(name) || !in_matrix(at) {
            continue;
        }
        let inline = line.bare().split_once(':').map_or("", |(_, value)| value);
        let below = children(lines, at).iter().map(Line::bare);
        for value in std::iter::once(inline).chain(below) {
            values.push(' ');
            values.push_str(&value.replace(['[', ']', ','], " "));
        }
    }
    values
}

pub(super) fn with_matrix(text: &str, command: &str) -> String {
    if !command.contains(MATRIX) {
        return command.to_string();
    }
    let lines = lines(text);
    let named = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    let mut out = String::new();
    let mut rest = command;
    while let Some((before, after)) = rest.split_once(MATRIX) {
        let end = after.find(|c| !named(c)).unwrap_or(after.len());
        let (name, left) = after.split_at(end);
        out.extend([before, MATRIX, name, &matrix_values(&lines, name), " "]);
        rest = left;
    }
    out + rest
}

fn commands_of<'a>(lines: &[Line<'a>], key: usize, name: &str) -> Vec<(Line<'a>, String)> {
    let line = lines[key];
    let inline = unanchored(line.value(name).unwrap_or_default());
    if inline.is_empty() && name == "run:" {
        return Vec::new();
    }
    let list = inline.strip_prefix('[').and_then(|v| v.strip_suffix(']'));
    if let Some(list) = list {
        return vec![(line, list.replace(',', ";"))];
    }
    if !inline.is_empty() && !inline.starts_with(['|', '>']) {
        return vec![(line, inline.to_string())];
    }
    let bare = |line: &Line<'a>| Line {
        text: unanchored(line.bare()),
        ..*line
    };
    let inner: Vec<Line> = children(lines, key).iter().map(bare).collect();
    joined(&inner)
}

fn system_runs(path: &str, system: &System, lines: &[Line]) -> Vec<Run> {
    let gitlab = system.files == ".gitlab";
    let whole = system
        .whole_file
        .is_some_and(|whole| sets_under(lines, whole).is_some());
    let half = gitlab && sets_under(lines, GITLAB_DEFAULT).is_some();
    let told = |line: &Line| told(path, line);
    let pulled = |line: &&Line| {
        let key = |key: &&str| line.value(key).is_some();
        system.pulls_in.iter().any(key)
            || (system.files == ".buildkite/" && line.text.contains(UPLOAD))
    };
    let mut runs: Vec<Run> = lines.iter().filter(pulled).map(told).collect();
    if system.files == ".circleci/" {
        runs.extend(orb_tests(lines).map(told));
    }
    for (at, line) in lines.iter().enumerate() {
        let Some(name) = system.commands.iter().find(|key| line.value(key).is_some()) else {
            continue;
        };
        let above = chain(lines, at);
        let any = |of: &dyn Fn(&Line) -> bool| {
            let among = |&key: &usize| siblings(lines, key).any(of);
            above.iter().any(among)
        };
        let limited = whole || any(&|line| line.sets(system.limit));
        let hidden = gitlab
            && above
                .last()
                .is_some_and(|&top| lines[top].text.starts_with('.'));
        let inherits = |line: &Line| INHERITS.iter().any(|key| line.value(key).is_some());
        let elsewhere = !limited && (hidden || any(&inherits));
        let half = half || any(&|line| line.sets(system.half));
        for (line, command) in commands_of(lines, at, name) {
            let found = runs_in(path, &line, &command, limited);
            runs.extend(found.into_iter().map(|run| Run {
                some: run.some || half,
                elsewhere: elsewhere && !run.sure,
                free: run.free && !elsewhere,
                ..run
            }));
        }
    }
    runs
}

fn set_runs(path: &str, text: &str) -> Option<Run> {
    let config: Value = serde_json::from_str(text).ok()?;
    let sets = config["sets"].as_object()?;
    let mut steps = sets.values().filter_map(|set| set["steps"].as_array());
    steps
        .any(|steps| steps.iter().any(|step| step["layer"] == TEST_LAYER))
        .then(|| {
            let layer = |(_, line): &(usize, &str)| line.contains(TEST_LAYER);
            let (at, line) = text.lines().enumerate().find(layer).unwrap_or((0, ""));
            Run {
                sure: true,
                free: false,
                some: true,
                elsewhere: false,
                at: evidence(path, at, line),
            }
        })
}

pub(super) fn test_runs(scope: &Scope, files: &dyn Files) -> Runs {
    let mut runs = Runs::default();
    let mut outside = Vec::new();
    for (path, _) in &scope.entries {
        if *path != CHECK_SETS && !is_ci(path) {
            continue;
        }
        let Some(text) = files.read(path, MAX_READ) else {
            runs.unread = true;
            continue;
        };
        if *path == CHECK_SETS {
            runs.all.extend(set_runs(path, &text));
            continue;
        }
        let whole = text.len() < MAX_READ;
        let all = lines(&text);
        let mut read = Unaliased {
            all: &all,
            out: Vec::new(),
            lost: Vec::new(),
            copies: 0,
        };
        all.iter().for_each(|line| read.put(*line, 0));
        let lines = read.out;
        runs.all
            .extend(read.lost.iter().map(|line| told(path, line)));
        let system = SYSTEMS.iter().find(|system| path.starts_with(system.files));
        let found = match system {
            Some(system) => system_runs(path, system, &lines),
            None => github_runs(path, &lines, scope, &mut outside),
        };
        runs.all.extend(found.into_iter().map(|run| Run {
            sure: run.sure && whole,
            free: run.free && whole,
            ..run
        }));
    }
    if runs.all.iter().all(|run| run.elsewhere) {
        runs.all.extend(outside);
    }
    runs
}
