use super::build_files::uncommented;
use super::detect::{clip, is_ci, matches, Scope, MAX_READS_PER_RULE};
use super::files::{Files, MAX_READ};
use super::model::Evidence;
use super::packages::{base, parent};
use serde_json::Value;

const LISTS: &str =
    "*baseline*.json|*baseline*.txt|*baseline*.toml|*baseline*.yml|*baseline*.yaml|*baseline*.csv";
const ESLINT_LIST: &str = "eslint-suppressions.json";
const CHECKERS: &str = "*.py|*.sh|*.js|*.mjs|*.cjs|*.ts|*.rb|*.rs|*.go|*.pl|*.ps1|*.toml|*.yml|*.yaml|Makefile|justfile";
const CHECKER_DIRS: &[&str] = &["tools", "scripts", "script", "ci", "bin", ".github"];
const LINE_LIMITS: &[&str] = &[
    "max_lines",
    "max-lines",
    "file_length",
    "max-module-lines",
    "max_file_lines",
    "lines_per_file",
];
const MAX_LISTS: usize = 20;

const CHECK_SETS: &str = ".notchling/checks.json";
const TEST_LAYER: &str = "L3-tests";
const OTHER_CI_LIMITS: &[&str] = &[
    "timeout:",
    "timeoutInMinutes:",
    "timeout_in_minutes:",
    "max-time:",
];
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
    "sh",
    "bash",
];
const BUILTINS: &[&str] = &["test", "["];
const INSTALLS: &[&str] = &["add", "ci", "i"];
const MAX_WORDS: usize = 6;

fn evidence(file: &str, at: usize, line: &str) -> Evidence {
    Evidence {
        file: file.to_string(),
        line: Some(at as u32 + 1),
        text: Some(clip(line)),
    }
}

fn line_limit(text: &str) -> Option<(usize, &str)> {
    text.lines().enumerate().find(|(_, line)| {
        let low = line.to_lowercase();
        let worded = low.contains("file") && low.contains(" lines");
        LINE_LIMITS.iter().any(|limit| low.contains(limit))
            || (worded && low.contains(|c: char| c.is_ascii_digit()))
    })
}

fn shrinks(text: &str) -> bool {
    text.to_lowercase().contains("shrink")
}

pub fn ratchet(scope: &Scope, files: &dyn Files) -> Option<Evidence> {
    let paths = || scope.entries.iter().map(|(path, _)| *path);
    let mut lists: Vec<(&str, bool)> = Vec::new();
    for path in paths().filter(|p| base(p) == ESLINT_LIST || matches(LISTS, p)) {
        let Some(text) = files.read(path, MAX_READ) else {
            continue;
        };
        if base(path) == ESLINT_LIST {
            let mut lines = text.lines().enumerate();
            if let Some((at, line)) = lines.find(|(_, line)| line.contains("\"max-lines\"")) {
                return Some(evidence(path, at, line));
            }
        } else if lists.len() < MAX_LISTS {
            lists.push((path, shrinks(&text)));
        }
    }
    if lists.is_empty() {
        return None;
    }
    let near = |path: &str| {
        let top = path.split('/').next().unwrap_or(path);
        let beside = |(list, _): &(&str, bool)| {
            let dir = parent(list);
            !dir.is_empty() && path.starts_with(&format!("{dir}/"))
        };
        parent(path).is_empty() || CHECKER_DIRS.contains(&top) || lists.iter().any(beside)
    };
    let checkers = paths().filter(|p| matches(CHECKERS, p) && near(p));
    checkers.take(MAX_READS_PER_RULE).find_map(|path| {
        let text = files.read(path, MAX_READ)?;
        let (at, line) = line_limit(&text)?;
        let held = |(list, shrink): &(&str, bool)| {
            *list != path && text.contains(base(list)) && (*shrink || shrinks(&text))
        };
        lists.iter().any(held).then(|| evidence(path, at, line))
    })
}

struct Line<'a> {
    at: usize,
    indent: usize,
    text: &'a str,
}

impl Line<'_> {
    fn bare(&self) -> &str {
        self.text.strip_prefix("- ").unwrap_or(self.text).trim()
    }

    fn inside(&self) -> usize {
        let key = self.text.strip_prefix("- ").map(str::trim_start);
        self.indent + key.map_or(0, |key| self.text.len() - key.len())
    }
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

struct Run {
    sure: bool,
    some: bool,
    at: Evidence,
}

fn test_word(word: &str) -> bool {
    word.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| TEST_WORDS.contains(&part.to_ascii_lowercase().as_str()))
}

fn test_command(command: &str) -> Option<bool> {
    let mut words = command
        .split_whitespace()
        .map(|word| word.trim_matches(['"', '\'', '(', ')']))
        .filter(|word| !word.is_empty())
        .skip_while(|word| matches!(*word, "sudo" | "time" | "exec" | "env") || word.contains('='))
        .peekable();
    let wrapped = words
        .next_if(|word| matches!(*word, "timeout" | "gtimeout"))
        .is_some();
    while wrapped
        && words
            .next_if(|w| w.starts_with(['-', '$']) || w.starts_with(|c: char| c.is_ascii_digit()))
            .is_some()
    {}
    let first = words.next()?;
    let program = base(first);
    if BUILTINS.contains(&first) {
        return None;
    }
    let plain: Vec<&str> = words
        .filter(|w| !w.starts_with('-'))
        .take(MAX_WORDS)
        .collect();
    let installs =
        plain.contains(&"install") || plain.first().is_some_and(|w| INSTALLS.contains(w));
    let by_runner = RUNNERS.contains(&program) && !installs && plain.iter().any(|w| test_word(w));
    (test_word(program) || by_runner).then(|| wrapped || command.contains("-timeout"))
}

fn runs_in(path: &str, line: &Line, command: &str, limited: bool, hint: bool) -> Vec<Run> {
    command
        .split([';', '|', '&'])
        .filter_map(test_command)
        .map(|own| Run {
            sure: limited || own,
            some: limited || own || hint,
            at: evidence(path, line.at, line.text),
        })
        .collect()
}

fn github_runs(path: &str, lines: &[Line]) -> Vec<Run> {
    let Some(from) = lines
        .iter()
        .position(|line| line.indent == 0 && line.text == "jobs:")
    else {
        return Vec::new();
    };
    let jobs = &lines[from + 1..];
    let end = jobs.iter().position(|line| line.indent == 0);
    let limit = |line: &Line| line.bare().starts_with("timeout-minutes:");
    let mut runs = Vec::new();
    for job in blocks(&jobs[..end.unwrap_or(jobs.len())]) {
        let keys = job.get(1).map_or(0, |line| line.indent);
        let whole = job[1..]
            .iter()
            .any(|line| line.indent == keys && line.text == line.bare() && limit(line));
        let Some(steps) = job.iter().position(|line| line.text == "steps:") else {
            continue;
        };
        for step in blocks(&job[steps + 1..]) {
            let limited = whole || step.iter().any(limit);
            for (i, line) in step.iter().enumerate() {
                let Some(inline) = line.bare().strip_prefix("run:") else {
                    continue;
                };
                runs.extend(runs_in(path, line, inline, limited, false));
                let inner = step[i + 1..]
                    .iter()
                    .take_while(|next| next.indent > line.inside());
                runs.extend(inner.flat_map(|next| runs_in(path, next, next.text, limited, false)));
            }
        }
    }
    runs
}

fn other_runs(path: &str, lines: &[Line]) -> Vec<Run> {
    let limit = |line: &Line| {
        OTHER_CI_LIMITS
            .iter()
            .any(|key| line.bare().starts_with(key))
    };
    let hint = lines.iter().any(limit);
    let command = |line: &Line| {
        let bare = line.bare().to_string();
        let keys = ["script:", "run:", "command:"];
        let cut = keys.iter().find_map(|key| bare.strip_prefix(key));
        cut.map(str::to_string).unwrap_or(bare)
    };
    lines
        .iter()
        .flat_map(|line| runs_in(path, line, &command(line), false, hint))
        .collect()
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
                some: true,
                at: evidence(path, at, line),
            }
        })
}

pub fn test_limit(scope: &Scope, files: &dyn Files, every: bool) -> Option<Evidence> {
    let mut runs = Vec::new();
    let mut unread = false;
    for (path, _) in &scope.entries {
        if *path != CHECK_SETS && !is_ci(path) {
            continue;
        }
        let Some(text) = files.read(path, MAX_READ) else {
            unread = true;
            continue;
        };
        if *path == CHECK_SETS {
            runs.extend(set_runs(path, &text));
            continue;
        }
        let whole = text.len() < MAX_READ;
        let lines = lines(&text);
        let found = match path.starts_with(".github/") {
            true => github_runs(path, &lines),
            false => other_runs(path, &lines),
        };
        runs.extend(found.into_iter().map(|run| Run {
            sure: run.sure && whole,
            ..run
        }));
    }
    if every && (unread || !runs.iter().all(|run| run.sure)) {
        return None;
    }
    runs.into_iter().find(|run| run.some).map(|run| run.at)
}
