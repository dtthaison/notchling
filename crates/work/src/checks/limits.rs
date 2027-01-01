use super::build_files::uncommented;
use super::ci_runs::{
    after_runner, evidence, installs, listed, parts, program, test_runs, with_matrix, CHECK_SETS,
};
use super::detect::{commands, is_ci, matches, Scope, MAX_READS_PER_RULE};
use super::files::{Files, MAX_READ};
use super::model::Evidence;
use super::packages::{base, parent, vendored};
use serde_json::Value;

const LISTS: &str =
    "*baseline*.json|*baseline*.txt|*baseline*.toml|*baseline*.yml|*baseline*.yaml|*baseline*.csv";
const ESLINT_LIST: &str = "eslint-suppressions.json";
const CHECKERS: &str = "*.py|*.sh|*.js|*.mjs|*.cjs|*.ts|*.rb|*.rs|*.go|*.pl|*.ps1|*.toml|*.yml|*.yaml|Makefile|justfile";
const CHECKER_DIRS: &[&str] = &[
    "tools", "scripts", "script", "ci", "bin", ".github", "xtask", "tests",
];
const PLAIN_DIRS: &[&str] = &[
    "tools", "scripts", "script", "ci", "bin", ".github", "tests", "src",
];
const PLAIN_STEMS: &[&str] = &["main", "mod", "lib", "index", "__main__", "__init__"];
const HOOKS: &str = "/.husky/*|/githooks/*|/.pre-commit-config.yaml|/lefthook.yml|/lefthook.yaml|/.lefthook.yml|/.lefthook.yaml|/.claude/settings.json";
const LINE_LIMITS: &[&str] = &[
    "max_lines",
    "max-lines",
    "file_length",
    "max-module-lines",
    "max_file_lines",
    "lines_per_file",
];
const COMMAND_KEYS: &[&str] = &[
    "run",
    "script",
    "command",
    "entry",
    "id",
    "bash",
    "pwsh",
    "powershell",
];
const COMMAND_LISTS: &[&str] = &["commands", "before_script", "after_script", "args"];
const PACKAGE_FLAGS: &[&str] = &["-m", "-p", "--package", "--bin"];
const LIKELY: &[&str] = &["size", "line", "length", "loc"];
const MAX_LISTS: usize = 20;
const MAX_CHECKERS: usize = 400;

const LINTERS: &str = "eslint.config.*|.eslintrc*|.swiftlint.yml|pyproject.toml|.pylintrc";
const LINT: &str = "lint";
const TASKS: &[&str] = &[
    "next", "turbo", "nx", "ng", "lerna", "tox", "nox", "hatch", "pdm", "mise",
];
const OTHER_LINTERS: &[&str] = &["golangci-lint", "ansible-lint", "cfn-lint"];
const ESLINT_MAX: usize = 300;
const SOURCES: &str = "*.rs|*.ts|*.tsx|*.js|*.jsx|*.mjs|*.cjs|*.py|*.go|*.dart|*.swift|*.c|*.cc|*.cpp|*.h|*.hpp|*.kt|*.java|*.rb|*.php";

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

fn command_in(line: &str, listed: bool) -> Option<&str> {
    let bare = line.trim();
    let bare = bare.strip_prefix("- ").unwrap_or(bare).trim();
    let is_key = |key: &str| !key.contains(char::is_whitespace);
    match bare.split_once(": ") {
        Some((key, value)) if is_key(key) => COMMAND_KEYS
            .contains(&key.trim_matches('"'))
            .then_some(value),
        _ => (listed && (!bare.ends_with(':') || !is_key(bare))).then_some(bare),
    }
}

fn file_commands(path: &str, text: &str) -> Vec<String> {
    let lines: Vec<(String, bool)> = match path.ends_with(".yml") || path.ends_with(".yaml") {
        true => listed(text, &[COMMAND_KEYS, COMMAND_LISTS].concat()),
        false => {
            let plain = commands(text).into_iter();
            plain.map(|(_, line)| (line, true)).collect()
        }
    };
    let command = |(line, listed): &(String, bool)| {
        command_in(line, *listed).map(|command| with_matrix(text, command))
    };
    lines.iter().filter_map(command).collect()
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

struct Named {
    commands: Vec<String>,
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
    fn read(scope: &Scope, files: &dyn Files) -> Named {
        let mut all = Vec::new();
        for (path, _) in &scope.entries {
            if *path != CHECK_SETS && !is_ci(path) && !matches(HOOKS, path) {
                continue;
            }
            let Some(text) = files.read(path, MAX_READ) else {
                continue;
            };
            match *path == CHECK_SETS {
                true => all.extend(set_commands(&text)),
                false => all.extend(file_commands(path, &text)),
            }
        }
        let tests = test_runs(scope, files).all.iter().any(|run| !run.elsewhere);
        Named {
            commands: all,
            tests,
        }
    }

    fn runs(&self, checker: &str) -> bool {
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
        let script = match PLAIN_STEMS.contains(&stem) {
            true => folders.last().copied(),
            false => Some(stem),
        };
        let of_it = |words: Vec<&str>| {
            let after = after_runner(&words);
            let packages = || packages_run(&words);
            words.iter().any(|word| base(word) == file)
                || after.iter().any(|word| script == Some(word.as_str()))
                || (!after.is_empty() && packages().iter().any(|name| folders.contains(name)))
        };
        self.commands.iter().any(|line| {
            let line = line.replace([',', '[', ']'], " ");
            let mut found = parts(&line).map(of_it);
            found.any(|found| found)
        })
    }

    fn lints(&self, linter: &str) -> bool {
        let of_it = |words: Vec<&str>| {
            let after = after_runner(&words);
            if installs(&after) || installs(&words) {
                return false;
            }
            let itself = program(&words).is_some_and(|(first, rest)| {
                (first.contains(['/', '.']) && lint_script(first))
                    || (TASKS.contains(&base(first)) && rest.iter().any(|word| lint_script(word)))
            });
            itself
                || after.iter().any(|word| lint_script(word))
                || words.iter().any(|word| is_linter(word, linter))
        };
        self.commands.iter().any(|line| parts(line).any(of_it))
    }
}

pub fn ratchet(scope: &Scope, files: &dyn Files, run: bool) -> Option<Evidence> {
    let paths = || scope.entries.iter().map(|(path, _)| *path);
    let lists: Vec<(&str, bool)> = likely_first(paths().filter(|p| matches(LISTS, p)))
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
    let named = run.then(|| Named::read(scope, files));
    let checkers = likely_first(paths().filter(|p| matches(CHECKERS, p) && near(p)));
    checkers.into_iter().take(MAX_CHECKERS).find_map(|path| {
        let text = files.read(path, MAX_READ)?;
        let (at, line) = line_limit(&text)?;
        let held = |(list, shrink): &(&str, bool)| {
            *list != path && text.contains(base(list)) && (*shrink || shrinks(&text))
        };
        let found = lists.iter().any(held) && named.as_ref().is_none_or(|n| n.runs(path));
        found.then(|| evidence(path, at, line))
    })
}

fn numbers(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.split(|c: char| !c.is_ascii_digit())
        .filter_map(|digits| digits.parse().ok())
}

fn eslint_limit(text: &str) -> Option<usize> {
    let rule = "max-lines";
    text.match_indices(rule).find_map(|(at, _)| {
        let after = &text[at + rule.len()..];
        let value = after.trim_start_matches(['"', '\'']).trim_start();
        let value = value.strip_prefix(':')?.trim_start();
        let end = match value.starts_with('[') {
            true => value.find(']'),
            false => value.find([',', '\n', '}']),
        };
        let value = &value[..end.unwrap_or(value.len())];
        let by_word = value.contains("error");
        let mut found = numbers(value);
        if !by_word && found.next() != Some(2) {
            return None;
        }
        Some(found.next().unwrap_or(ESLINT_MAX))
    })
}

fn swiftlint_limit(text: &str) -> Option<usize> {
    let mut lines = text.lines().skip_while(|l| !l.starts_with("file_length:"));
    lines.next()?;
    let inner = lines.take_while(|l| l.starts_with(char::is_whitespace));
    let errors = inner.filter_map(|l| l.trim().strip_prefix("error:"));
    errors.filter_map(|v| v.trim().parse().ok()).next()
}

fn pylint_limit(text: &str) -> Option<usize> {
    if text.contains("too-many-lines") || text.contains("C0302") {
        return None;
    }
    let line = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("max-module-lines"))?;
    line.trim().strip_prefix('=')?.trim().parse().ok()
}

fn linter_error(path: &str, text: &str) -> Option<(usize, usize)> {
    let name = base(path);
    let yaml = name.ends_with(".yml") || name.ends_with(".yaml");
    let marker = match yaml || !name.contains("eslint") {
        true => "#",
        false => "//",
    };
    let code: Vec<&str> = text.lines().map(|l| uncommented(l, marker)).collect();
    let code = code.join("\n");
    let (limit, word) = if name.contains("eslint") {
        (eslint_limit(&code)?, "max-lines")
    } else if name == ".swiftlint.yml" {
        (swiftlint_limit(&code)?, "file_length")
    } else {
        (pylint_limit(&code)?, "max-module-lines")
    };
    let at = code.lines().position(|line| line.contains(word))?;
    Some((limit, at))
}

fn linter_of(path: &str) -> &'static str {
    match base(path) {
        name if name.contains("eslint") => "eslint",
        ".swiftlint.yml" => "swiftlint",
        _ => "pylint",
    }
}

fn enforced(scope: &Scope, files: &dyn Files) -> Option<Result<Evidence, String>> {
    let paths = || scope.entries.iter().map(|(path, _)| *path);
    let (limit, at, linter) = paths()
        .filter(|path| matches(LINTERS, path))
        .take(MAX_LISTS)
        .find_map(|path| {
            let text = files.read(path, MAX_READ)?;
            let (limit, at) = linter_error(path, &text)?;
            let line = text.lines().nth(at).unwrap_or_default();
            Some((limit, evidence(path, at, line), linter_of(path)))
        })?;
    if !Named::read(scope, files).lints(linter) {
        return None;
    }
    let listed = |path: &str| {
        let list = files.read(path, MAX_READ);
        list.is_none_or(|text| text.contains("\"max-lines\""))
    };
    if paths().filter(|p| base(p) == ESLINT_LIST).any(listed) {
        return None;
    }
    let sources = || paths().filter(|p| matches(SOURCES, p) && !vendored(p));
    if sources().count() > MAX_READS_PER_RULE {
        return None;
    }
    let mut uncounted = None;
    for path in sources() {
        match files.lines(path) {
            Some(lines) if lines > limit => return None,
            Some(_) => {}
            None => uncounted = uncounted.or(Some(path)),
        }
    }
    Some(uncounted.map_or(Ok(at), |path| Err(path.to_string())))
}

pub fn linter_limit(scope: &Scope, files: &dyn Files) -> Option<Evidence> {
    enforced(scope, files)?.ok()
}

pub fn linter_limit_uncounted(scope: &Scope, files: &dyn Files) -> Option<String> {
    enforced(scope, files)?.err()
}

pub fn test_limit(scope: &Scope, files: &dyn Files, every: bool) -> Option<Evidence> {
    let runs = test_runs(scope, files);
    if every && (runs.unread || !runs.all.iter().all(|run| run.sure)) {
        return None;
    }
    let mut runs = runs.all.into_iter();
    runs.find(|run| run.some).map(|run| run.at)
}

pub fn test_limit_elsewhere(scope: &Scope, files: &dyn Files) -> Option<String> {
    let runs = test_runs(scope, files).all;
    let decided = runs.iter().any(|run| run.free);
    let mut hidden = runs.into_iter().filter(|run| run.elsewhere && !decided);
    hidden.next().map(|run| run.at.file)
}
