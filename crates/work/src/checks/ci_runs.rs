use super::ci_walk::{Ci, Held, What};
use super::detect::{clip, Scope};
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

pub(super) type Run = (Held, Evidence);

pub(super) fn evidence(file: &str, at: usize, line: &str) -> Evidence {
    Evidence {
        file: file.to_string(),
        line: Some(at as u32 + 1),
        text: Some(clip(line)),
    }
}

pub(super) fn no_time(value: &str) -> bool {
    let value = value.trim_matches(['"', '\'']);
    let nothing = |c: char| matches!(c, '0' | '.' | 's' | 'm' | 'h' | 'd');
    value.contains('0') && value.chars().all(nothing)
}

pub(super) fn test_word(word: &str) -> bool {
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

fn held_set(path: &str, text: &str) -> Option<Run> {
    let config: Value = serde_json::from_str(text).ok()?;
    let sets = config["sets"].as_object()?;
    let mut steps = sets.values().filter_map(|set| set["steps"].as_array());
    steps
        .any(|steps| steps.iter().any(|step| step["layer"] == TEST_LAYER))
        .then(|| {
            let layer = |(_, line): &(usize, &str)| line.contains(TEST_LAYER);
            let (at, line) = text.lines().enumerate().find(layer).unwrap_or((0, ""));
            (Held::Yes, evidence(path, at, line))
        })
}

pub(super) fn test_runs(ci: &Ci, scope: &Scope, files: &dyn Files) -> Vec<Run> {
    let unknown = |at: &Evidence| (Held::Unknown, at.clone());
    let mut runs = Vec::new();
    let mut hidden = Vec::new();
    for said in &ci.said {
        let limited = said.held == Held::Yes;
        let text = match &said.what {
            What::Command(step) => &step.line,
            What::Tests => {
                runs.push((said.held, said.at.clone()));
                continue;
            }
            What::Hidden => {
                let to = if limited { &mut hidden } else { &mut runs };
                to.push(unknown(&said.at));
                continue;
            }
        };
        let held = |limited: bool| if limited { Held::Yes } else { said.held };
        let found = parts(text).filter_map(|words| test_run(&words, limited));
        runs.extend(found.map(|limited| (held(limited), said.at.clone())));
    }
    let mut paths = scope.entries.iter().map(|(path, _)| *path);
    if let Some(path) = paths.find(|path| *path == CHECK_SETS) {
        match files.read(path, MAX_READ) {
            Some(text) => runs.extend(held_set(path, &text)),
            None => runs.push(unknown(&evidence(path, 0, ""))),
        }
    }
    if runs.is_empty() {
        runs = hidden;
    }
    if runs.iter().all(|(held, _)| *held == Held::Unknown) {
        runs.extend(ci.outside.iter().map(unknown));
    }
    runs
}
