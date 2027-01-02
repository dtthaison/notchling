use super::ci_runs::{after_runner, evidence, installs, parts, program, CHECK_SETS};
use super::ci_walk::{Ci, Held, What};
use super::detect::{commands, is_ci, matches, Scope};
use super::files::{kept_path, Files, MAX_READ};
use super::model::Evidence;
use super::packages::{base, parent, vendored};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;
use serde_json::Value;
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
const TREES: &str = "*.yml|*.yaml|*.json";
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
pub(super) const PACKAGE: &str = "package.json";
const LINT: &str = "lint";
const TASKS: &[&str] = &[
    "next", "turbo", "nx", "ng", "lerna", "tox", "nox", "hatch", "pdm", "mise",
];
const TOOLS: &str = "eslint|swiftlint|pylint|biome|oxlint|prettier|ruff|stylelint|tsc";
const SCRIPT_RUNNERS: &str = "npm|npx|pnpm|yarn|bun|bunx|turbo|nx|lerna";
const OTHER_LINTERS: &[&str] = &["golangci-lint", "ansible-lint", "cfn-lint"];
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

fn tool(word: &str) -> &str {
    let name = base(word);
    name.split('@').next().unwrap_or(name)
}

fn is_linter(word: &str, linter: &str) -> bool {
    base(word).split(['@', ':', '=']).next() == Some(linter)
}

fn lint_script(word: &str) -> bool {
    let name = tool(word);
    let mut parts = name.split(|c: char| !c.is_ascii_alphanumeric());
    !OTHER_LINTERS.contains(&name) && parts.any(|part| part == LINT)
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
    pub fn read(scope: &Scope<'a>, files: &dyn Files) -> Own<'a> {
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

    pub fn holds(&self, path: &str) -> bool {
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

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Use {
    Spelled,
    ByName,
    ByAction,
}

pub(super) struct Named {
    commands: Vec<String>,
    scripts: BTreeMap<String, Vec<String>>,
    actions: Vec<String>,
    pub unseen: Option<String>,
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

fn package_scripts(text: &str, out: &mut BTreeMap<String, Vec<String>>) {
    let package: Value = serde_json::from_str(text).unwrap_or_default();
    for (name, script) in package["scripts"].as_object().into_iter().flatten() {
        let script = script.as_str().map(str::to_string);
        out.entry(name.clone()).or_default().extend(script);
    }
}

fn by_package(words: &[&str]) -> bool {
    let mut words = words.iter();
    words.any(|word| matches(SCRIPT_RUNNERS, tool(word)))
}

fn runs_scripts(words: &[&str]) -> bool {
    let clean = |pair: &[&str]| matches!(pair, ["npm" | "pnpm" | "bun", "ci"]);
    by_package(words) && !words.windows(2).any(clean)
}

impl Named {
    pub fn of<'s>(scope: &'s Scope, files: &dyn Files) -> &'s Named {
        scope.named.get_or_init(|| Named::read(scope, files))
    }

    fn read(scope: &Scope, files: &dyn Files) -> Named {
        let ci = Ci::of(scope, files);
        let mut hooks = Ci::after(ci);
        let tests = ci.runs.iter().any(|(held, _)| *held != Held::Unknown);
        let mut all = Vec::new();
        let mut scripts: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for path in scope.entries.iter().map(|(path, _)| *path) {
            let package = base(path) == PACKAGE && kept_path(path) && !vendored(path);
            if !package && path != CHECK_SETS && !matches(HOOKS, path) {
                continue;
            }
            let Some(text) = files.read(path, MAX_READ) else {
                continue;
            };
            match path {
                CHECK_SETS => all.extend(set_commands(&text)),
                _ if package => package_scripts(&text, &mut scripts),
                _ if matches(TREES, path) => hooks.add(path, &text, scope),
                _ => all.extend(commands(&text).into_iter().map(|(_, line)| line)),
            }
        }
        let said = || ci.said.iter().chain(&hooks.said);
        let hidden = said().filter(|said| matches!(said.what, What::Hidden));
        let hidden = hidden.map(|said| &said.at).chain(&ci.outside).next();
        let unseen = hidden.map(|at| at.file.clone());
        let commands = said().filter_map(|said| match &said.what {
            What::Command(text) => Some(text),
            _ => None,
        });
        let mut seen = BTreeSet::new();
        let commands = commands.chain(&ci.given).filter(|text| seen.insert(*text));
        all.extend(commands.cloned());
        let mut left: BTreeSet<String> = scripts.keys().cloned().collect();
        let mut at = 0;
        while let Some(line) = all.get(at) {
            let words = parts(line).filter(|words| runs_scripts(words)).flatten();
            let run = words.filter(|word| left.remove(*word));
            let run = run.filter_map(|name| scripts.get(name)).flatten();
            let run: Vec<String> = run.cloned().collect();
            all.extend(run);
            at += 1;
        }
        Named {
            commands: all,
            scripts,
            actions: [&ci.actions[..], &hooks.actions].concat(),
            unseen,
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
        self.commands.iter().any(|line| {
            let line = line.replace([',', '[', ']'], " ");
            let mut found = parts(&line).map(of_it);
            found.any(|found| found)
        })
    }

    pub fn names(&self, config: &str) -> bool {
        let of_it = |word: &str| same_file(word.rsplit('=').next().unwrap_or(word), config);
        self.commands.iter().any(|line| {
            let line = line.replace([',', '[', ']'], " ");
            let mut words = parts(&line).flatten();
            words.any(of_it)
        })
    }

    pub fn lints(&self, linter: &str) -> Option<Use> {
        let has = |words: &[&str], tool: &str| words.iter().any(|word| is_linter(word, tool));
        let explained = |script: &str| {
            let texts = self.scripts.get(script).into_iter().flatten();
            let mut all = texts.flat_map(|text| parts(text));
            all.any(|words| TOOLS.split('|').any(|tool| has(&words, tool)))
        };
        let of_it = |words: Vec<&str>| {
            let package = by_package(&words);
            let by_name = |word: &str| lint_script(word) && !(package && explained(word));
            let after = after_runner(&words);
            if installs(&after) || installs(&words) {
                return None;
            }
            if has(&words, linter) {
                return Some(Use::Spelled);
            }
            let itself = program(&words).is_some_and(|(first, rest)| {
                (first.contains(['/', '.']) && lint_script(first))
                    || (TASKS.contains(&base(first)) && rest.iter().any(|word| by_name(word)))
            });
            (itself || after.iter().any(|word| by_name(word))).then_some(Use::ByName)
        };
        let all = self.commands.iter().flat_map(|line| parts(line));
        let uses: Vec<Use> = all.filter_map(of_it).collect();
        let named = uses.iter().find(|found| **found == Use::ByName);
        let in_action = |action: &String| {
            let mut parts = action.split(|c: char| !c.is_ascii_alphanumeric());
            parts.any(|part| part == linter)
        };
        let action = self.actions.iter().any(in_action).then_some(Use::ByAction);
        named.or(uses.first()).copied().or(action)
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
