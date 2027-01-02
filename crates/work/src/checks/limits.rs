use super::ci_runs::{after_runner, evidence, parts, CHECK_SETS};
use super::ci_walk::{Ci, Held, What};
use super::detect::{is_ci, matches, Scope};
use super::files::{kept_path, Files, MAX_READ};
use super::lint_runs::{lints, Books, Step, Use};
use super::linters::Linter;
use super::model::Evidence;
use super::packages::{base, parent, vendored};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;
use serde_json::Value;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

const LISTS: &str =
    "*baseline*.json|*baseline*.txt|*baseline*.toml|*baseline*.yml|*baseline*.yaml|*baseline*.csv";
const CHECKERS: &str = "*.py|*.sh|*.js|*.mjs|*.cjs|*.ts|*.rb|*.rs|*.go|*.pl|*.ps1|*.toml|*.yml|*.yaml|Makefile|justfile";
const CHECKER_DIRS: &[&str] = &[
    "tools", "scripts", "script", "ci", "bin", ".github", "xtask", "tests",
];
const PLAIN_DIRS: &[&str] = &[
    "tools", "scripts", "script", "ci", "bin", ".github", "tests", "src",
];
const PLAIN_STEMS: &[&str] = &["main", "mod", "lib", "index", "__main__", "__init__"];
const HOOKS: &str = "/.husky/*|/githooks/*|/.pre-commit-config.yaml|/lefthook.yml|/lefthook.yaml|/.lefthook.yml|/.lefthook.yaml|/.claude/settings.json";
const ASSISTANT: &str = ".claude/settings.json";
const EVERY_LINTER: &[&str] = &["super-linter", "megalinter"];
const LINE_LIMITS: &[&str] = &[
    "max_lines",
    "max-lines",
    "file_length",
    "max-module-lines",
    "max_file_lines",
    "lines_per_file",
];
const PACKAGE_FLAGS: &[&str] = &["-m", "-p", "--package", "--bin"];
const LIKELY: &[&str] = &["size", "line", "length", "loc"];
const MAX_LISTS: usize = 20;
pub(super) const MAX_CHECKERS: usize = 400;
pub(super) const MAX_TRIED: usize = 1 << 24;
const IGNORE_FILE: &str = ".gitignore";

fn line_limit(text: &str) -> Option<(usize, &str)> {
    text.lines().enumerate().find(|(_, line)| {
        let low = line.to_lowercase();
        let worded = low.contains("file") && low.contains(" lines") && !low.contains("cover");
        LINE_LIMITS.iter().any(|limit| low.contains(limit))
            || (worded && low.contains(|c: char| c.is_ascii_digit()))
    })
}

fn shrinks(text: &str) -> bool {
    text.to_lowercase().contains("shrink")
}

fn likely_first<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut paths: Vec<&str> = paths.collect();
    let likely = |path: &&str| {
        let name = base(path).to_lowercase().replace("baseline", "");
        !LIKELY.iter().any(|word| name.contains(word))
    };
    paths.sort_by_key(likely);
    paths
}

fn packages_run<'a>(words: &[&'a str]) -> Vec<&'a str> {
    let after = |(i, word): (usize, &&'a str)| match word.split_once('=') {
        Some((flag, name)) => PACKAGE_FLAGS.contains(&flag).then_some(name),
        None => {
            let next = words.get(i + 1).copied();
            next.filter(|_| PACKAGE_FLAGS.contains(word))
        }
    };
    let cargo = words.iter().position(|word| base(word) == "cargo");
    let alias = cargo.and_then(|at| {
        let mut rest = words[at + 1..].iter();
        rest.find(|word| !word.starts_with(['-', '+'])).copied()
    });
    let named = words.iter().enumerate().filter_map(after);
    named.chain(alias).collect()
}

pub(super) fn ignoring<'t>(lines: impl Iterator<Item = &'t str>) -> Gitignore {
    let mut builder = GitignoreBuilder::new("");
    for line in lines {
        builder.add_line(None, line).ok();
    }
    builder.build().unwrap_or_else(|_| Gitignore::empty())
}

pub(super) struct Own<'a> {
    ignores: BTreeMap<&'a str, Gitignore>,
}

impl<'a> Own<'a> {
    fn read(scope: &Scope<'a>, files: &dyn Files) -> Own<'a> {
        let walked = !files.tracked();
        let paths = scope.entries.iter().map(|(path, _)| *path);
        let found = paths.filter(|path| {
            walked && base(path) == IGNORE_FILE && kept_path(path) && !vendored(path)
        });
        let rules = found.take(MAX_CHECKERS).filter_map(|path| {
            let text = files.read(path, MAX_READ)?;
            Some((parent(path), ignoring(text.lines())))
        });
        Own {
            ignores: rules.collect(),
        }
    }

    pub fn paths(scope: &Scope<'a>, files: &dyn Files) -> BTreeSet<&'a str> {
        let own = Own::read(scope, files);
        let paths = scope.entries.iter().map(|(path, _)| *path);
        paths.filter(|path| own.holds(path)).collect()
    }

    fn holds(&self, path: &str) -> bool {
        kept_path(path) && !vendored(path) && !self.ignored(path)
    }

    fn ignored(&self, path: &str) -> bool {
        let mut folders = std::iter::successors(Some(parent(path)), |folder| {
            (!folder.is_empty()).then(|| parent(folder))
        });
        let said = folders.find_map(|folder| {
            let rules = self.ignores.get(folder)?;
            let rest = path[folder.len()..].trim_start_matches('/');
            match rules.matched_path_or_any_parents(rest, false) {
                Match::Ignore(_) => Some(true),
                Match::Whitelist(_) => Some(false),
                Match::None => None,
            }
        });
        said.unwrap_or(false)
    }
}

fn ends_at(path: &str, end: &str) -> bool {
    let head = path.strip_suffix(end);
    head.is_some_and(|head| head.is_empty() || head.ends_with('/'))
}

fn same_file(word: &str, path: &str) -> bool {
    let word = word.trim_start_matches("./");
    word.contains('/') && (ends_at(path, word) || (path.contains('/') && ends_at(word, path)))
}

pub(super) struct Named {
    steps: Vec<Step>,
    assistant: Vec<Step>,
    pub left: Cell<usize>,
    lost: bool,
    actions: Vec<String>,
    pub unseen: Option<String>,
    ci: String,
    tests: bool,
}

fn set_commands(text: &str) -> Vec<String> {
    let config: Value = serde_json::from_str(text).unwrap_or_default();
    let sets = config["sets"].as_object();
    let steps = sets.into_iter().flat_map(|sets| sets.values());
    let steps = steps.filter_map(|set| set["steps"].as_array()).flatten();
    let run = |step: &Value| {
        let words = step["run"].as_array()?.iter().filter_map(Value::as_str);
        Some(words.collect::<Vec<_>>().join(" "))
    };
    steps.filter_map(run).collect()
}

impl Named {
    pub fn of<'s>(scope: &'s Scope, files: &dyn Files) -> &'s Named {
        scope.named.get_or_init(|| Named::read(scope, files))
    }

    fn read(scope: &Scope, files: &dyn Files) -> Named {
        let ci = Ci::of(scope, files);
        let mut hooks = Ci::after(ci);
        let tests = ci.runs.iter().any(|(held, _)| *held != Held::Unknown);
        let mut steps = Vec::new();
        for path in scope.entries.iter().map(|(path, _)| *path) {
            let hook = hooks.left > 0 && matches(HOOKS, path);
            if path != CHECK_SETS && !hook {
                continue;
            }
            let Some(text) = files.read(path, MAX_READ) else {
                continue;
            };
            match hook {
                true => hooks.add(path, &text, scope),
                false => {
                    let lines = set_commands(&text).into_iter();
                    steps.extend(lines.map(|line| Step::at_root(path, line)));
                }
            }
        }
        let said = || ci.said.iter().chain(&hooks.said);
        let hidden = said().filter(|said| matches!(said.what, What::Hidden));
        let hidden = hidden.map(|said| &said.at).chain(&ci.outside).next();
        let unseen = hidden.map(|at| at.file.clone());
        let found = said().filter_map(|said| match &said.what {
            What::Command(step) => Some(step),
            _ => None,
        });
        let mut seen = BTreeSet::new();
        let found = found.chain(&ci.given).filter(|step| seen.insert(*step));
        let found = found.cloned();
        let (mut assistant, found): (Vec<Step>, Vec<Step>) =
            found.partition(|step| step.file == ASSISTANT);
        steps.extend(found);
        let own = Own::paths(scope, files);
        let mut books = Books::new(&own, files);
        let lost = books.follow(&mut steps);
        books.follow(&mut assistant);
        Named {
            steps,
            assistant,
            left: Cell::new(MAX_TRIED),
            lost,
            actions: [&ci.actions[..], &hooks.actions].concat(),
            unseen,
            ci: scope.ci.first().cloned().unwrap_or_default(),
            tests,
        }
    }

    fn runs(&self, checker: &str, alone: bool) -> bool {
        if is_ci(checker) || matches(HOOKS, checker) {
            return true;
        }
        if checker.starts_with("tests/") && self.tests {
            return true;
        }
        let file = base(checker);
        let stem = file.split('.').next().unwrap_or(file);
        let folders = parent(checker).split('/');
        let folders: Vec<&str> = folders
            .filter(|dir| !dir.is_empty() && !PLAIN_DIRS.contains(dir))
            .collect();
        let plain = PLAIN_STEMS.contains(&stem);
        let script = match plain {
            true => folders.last().copied(),
            false => Some(stem),
        };
        let is_it = |word: &&str| match plain {
            true => same_file(word, checker) || (alone && word.trim_start_matches("./") == file),
            false => base(word) == file,
        };
        let of_it = |words: Vec<&str>| {
            let after = after_runner(&words);
            let packages = || packages_run(&words);
            words.iter().any(is_it)
                || after.iter().any(|word| script == Some(word.as_str()))
                || (!after.is_empty() && packages().iter().any(|name| folders.contains(name)))
        };
        self.steps.iter().chain(&self.assistant).any(|step| {
            let line = step.line.replace([',', '[', ']'], " ");
            let mut found = parts(&line).map(of_it);
            found.any(|found| found)
        })
    }

    pub fn spend(&self, cost: usize) -> bool {
        self.left.set(self.left.get().saturating_sub(cost));
        self.left.get() > 0
    }

    pub fn lints(&self, linter: &Linter, config: &str) -> Use {
        let by_name = |action: &String| {
            let mut parts = action.split(|c: char| !c.is_ascii_alphanumeric());
            parts.any(|part| part == linter.name)
                || EVERY_LINTER.iter().any(|every| action.contains(every))
        };
        let own = |action: &String| action.starts_with("./");
        let builds = |word: &str| Some(base(word)) == linter.built_by;
        let built = |step: &Step| parts(&step.line).flatten().any(builds);
        let hidden = self.lost || self.actions.iter().any(own) || self.steps.iter().any(built);
        let may_run = !config.is_empty() && hidden;
        match lints(&self.steps, linter, config) {
            Use::No if may_run || self.actions.iter().any(by_name) => Use::Unsure(self.ci.clone()),
            found => found,
        }
    }
}

pub fn ratchet(scope: &Scope, files: &dyn Files, run: bool) -> Option<Evidence> {
    let own = Own::read(scope, files);
    let paths = || scope.entries.iter().map(|(path, _)| *path);
    let alone = |file: &str| {
        let mut same = paths().filter(|p| base(p) == base(file) && own.holds(p));
        same.nth(1).is_none()
    };
    let listed = paths().filter(|p| matches(LISTS, p) && own.holds(p));
    let lists: Vec<(&str, bool)> = likely_first(listed)
        .into_iter()
        .take(MAX_LISTS)
        .filter_map(|path| Some((path, shrinks(&files.read(path, MAX_READ)?))))
        .collect();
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
    let named = run.then(|| Named::of(scope, files));
    let checkers = paths().filter(|p| matches(CHECKERS, p) && near(p) && own.holds(p));
    let checkers = likely_first(checkers);
    checkers.into_iter().take(MAX_CHECKERS).find_map(|path| {
        let text = files.read(path, MAX_READ)?;
        let (at, line) = line_limit(&text)?;
        let held = |(list, shrink): &(&str, bool)| {
            *list != path && text.contains(base(list)) && (*shrink || shrinks(&text))
        };
        let run_here = |named: &Named| named.runs(path, alone(path));
        let found = lists.iter().any(held) && named.is_none_or(run_here);
        found.then(|| evidence(path, at, line))
    })
}

pub fn test_limit(scope: &Scope, files: &dyn Files, every: bool) -> Option<Evidence> {
    let runs = &Ci::of(scope, files).runs;
    if every && !runs.iter().all(|(held, _)| *held == Held::Yes) {
        return None;
    }
    let mut runs = runs.iter();
    let some = runs.find(|(held, _)| matches!(held, Held::Yes | Held::Half));
    some.map(|(_, at)| at.clone())
}

pub fn test_limit_elsewhere(scope: &Scope, files: &dyn Files) -> Option<String> {
    let runs = &Ci::of(scope, files).runs;
    let decided = |(held, _): &(Held, Evidence)| matches!(held, Held::No | Held::Half);
    let hidden = runs.iter().find(|(held, _)| *held == Held::Unknown);
    let hidden = hidden.filter(|_| !runs.iter().any(decided));
    hidden.map(|(_, at)| at.file.clone())
}
