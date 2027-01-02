use super::build_files::uncommented;
use super::ci_runs::{
    after_runner, evidence, installs, listed, parts, program, test_runs, with_matrix, CHECK_SETS,
};
use super::detect::{commands, config_folder, is_ci, matches, Scope, MAX_READS_PER_RULE};
use super::files::{kept_path, Files, MAX_READ};
use super::model::Evidence;
use super::packages::{base, parent, vendored};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use ignore::Match;
use serde_json::Value;
use std::collections::BTreeMap;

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
const IGNORE_FILE: &str = ".gitignore";
const VALUE_ELSEWHERE: [char; 3] = ['-', '&', '*'];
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

struct Own<'a> {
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
            let mut builder = GitignoreBuilder::new("");
            for line in files.read(path, MAX_READ)?.lines() {
                builder.add_line(None, line).ok();
            }
            Some((parent(path), builder.build().ok()?))
        });
        Own {
            ignores: rules.collect(),
        }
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

    fn names(&self, config: &str) -> bool {
        let of_it = |word: &str| same_file(word.rsplit('=').next().unwrap_or(word), config);
        self.commands.iter().any(|line| {
            let line = line.replace([',', '[', ']'], " ");
            let mut words = parts(&line).flatten();
            words.any(of_it)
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
    let named = run.then(|| Named::read(scope, files));
    let checkers = paths().filter(|p| matches(CHECKERS, p) && near(p) && own.holds(p));
    let checkers = likely_first(checkers);
    checkers.into_iter().take(MAX_CHECKERS).find_map(|path| {
        let text = files.read(path, MAX_READ)?;
        let (at, line) = line_limit(&text)?;
        let held = |(list, shrink): &(&str, bool)| {
            *list != path && text.contains(base(list)) && (*shrink || shrinks(&text))
        };
        let run_here = |named: &Named| named.runs(path, alone(path));
        let found = lists.iter().any(held) && named.as_ref().is_none_or(run_here);
        found.then(|| evidence(path, at, line))
    })
}

fn numbers(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.split(|c: char| !c.is_ascii_digit())
        .filter_map(|digits| digits.parse().ok())
}

fn block_list(text: &str) -> Option<String> {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let mut lines = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .peekable();
    let column = indent(lines.peek()?);
    let of_it = |line: &&str| {
        indent(line) > column || (indent(line) == column && line.trim_start().starts_with("- "))
    };
    let mut items = lines.take_while(of_it).map(|line| {
        let item = line.trim();
        item.strip_prefix("- ").unwrap_or(item).trim()
    });
    let first = items.next().filter(|item| !item.starts_with('*'))?;
    let rest: String = items.map(|item| format!(", {item}")).collect();
    Some(format!("[{first}{rest}"))
}

fn eslint_limit(text: &str) -> Option<(usize, Option<usize>, bool)> {
    let rule = "max-lines";
    text.match_indices(rule).find_map(|(at, _)| {
        let after = &text[at + rule.len()..];
        let value = after.trim_start_matches(['"', '\'']).trim_start();
        let under = value.strip_prefix(':')?;
        let value = under.trim_start();
        let block = value.starts_with("- ").then(|| block_list(under)).flatten();
        if block.is_none() && value.starts_with(VALUE_ELSEWHERE) {
            return Some((at, None, false));
        }
        let value = block.as_deref().unwrap_or(value);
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
        let second = value
            .split_once(',')
            .map_or("", |(_, second)| second.trim());
        let options = second.starts_with('{') || second.contains(':');
        let named = !second.is_empty() && (!options || second.contains("max"));
        let limit = found.next().or((!named).then_some(ESLINT_MAX));
        Some((at, limit, skips(value)))
    })
}

fn skips(value: &str) -> bool {
    let on = |key: &&str| {
        let mut after = value.split(*key).skip(1);
        after.any(|rest| {
            let set = rest.trim_start_matches(['"', '\'', ':', ' ']);
            !set.starts_with("false")
        })
    };
    ["skipBlankLines", "skipComments"].iter().any(on)
}

fn swiftlint_limit(text: &str) -> Option<(usize, usize)> {
    let numbered = text.lines().enumerate();
    let mut lines = numbered.skip_while(|(_, l)| !l.starts_with("file_length:"));
    let (at, _) = lines.next()?;
    let inner = lines.take_while(|(_, l)| l.starts_with(char::is_whitespace));
    let mut errors = inner.filter_map(|(_, l)| l.trim().strip_prefix("error:"));
    let limit = errors.find_map(|v| v.trim().parse().ok())?;
    Some((at, limit))
}

fn pylint_limit(text: &str) -> Option<(usize, usize)> {
    if text.contains("too-many-lines") || text.contains("C0302") {
        return None;
    }
    let (at, line) = text
        .lines()
        .enumerate()
        .find_map(|(at, l)| Some((at, l.trim().strip_prefix("max-module-lines")?)))?;
    let limit = line.trim().strip_prefix('=')?.trim().parse().ok()?;
    Some((at, limit))
}

fn linter_error(path: &str, text: &str) -> Option<(usize, Option<usize>, bool)> {
    let name = base(path);
    let yaml = name.ends_with(".yml") || name.ends_with(".yaml");
    let marker = match yaml || !name.contains("eslint") {
        true => "#",
        false => "//",
    };
    let code: Vec<&str> = text.lines().map(|l| uncommented(l, marker)).collect();
    let code = code.join("\n");
    let read = |(at, limit)| (at, Some(limit), false);
    match linter_of(path) {
        "eslint" => {
            let (at, limit, skips) = eslint_limit(&code)?;
            Some((code[..at].matches('\n').count(), limit, skips))
        }
        "swiftlint" => swiftlint_limit(&code).map(read),
        _ => pylint_limit(&code).map(read),
    }
}

fn linter_of(path: &str) -> &'static str {
    match base(path) {
        name if name.contains("eslint") => "eslint",
        ".swiftlint.yml" => "swiftlint",
        _ => "pylint",
    }
}

fn language(linter: &str) -> &'static str {
    match linter {
        "eslint" => "*.ts|*.tsx|*.js|*.jsx|*.mjs|*.cjs",
        "swiftlint" => "*.swift",
        _ => "*.py",
    }
}

struct Limit<'a> {
    folder: &'a str,
    linter: &'static str,
    lines: Option<usize>,
    skips: bool,
    at: Evidence,
}

fn configured<'a>(path: &'a str, files: &dyn Files) -> Option<Limit<'a>> {
    let text = files.read(path, MAX_READ)?;
    let (at, lines, skips) = linter_error(path, &text)?;
    let line = text.lines().nth(at).unwrap_or_default();
    Some(Limit {
        folder: config_folder(path),
        linter: linter_of(path),
        lines,
        skips,
        at: evidence(path, at, line),
    })
}

fn inside(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder);
    folder.is_empty() || rest.is_some_and(|rest| rest.starts_with('/'))
}

fn applying<'l, 'a>(limits: &'l [Limit<'a>], source: &str) -> Vec<&'l Limit<'a>> {
    let covering: Vec<&Limit> = limits
        .iter()
        .filter(|limit| inside(source, limit.folder))
        .collect();
    let of_language = |limit: &&Limit| matches(language(limit.linter), source);
    let mut applying: Vec<&Limit> = covering.iter().copied().filter(of_language).collect();
    if applying.is_empty() {
        applying = covering;
    }
    let nearest = applying.iter().map(|limit| limit.folder.len()).max();
    applying.retain(|limit| Some(limit.folder.len()) == nearest);
    applying
}

fn enforced(scope: &Scope, files: &dyn Files) -> Option<Result<Evidence, String>> {
    let own = Own::read(scope, files);
    let paths = || scope.entries.iter().map(|(path, _)| *path);
    let mut limits: Vec<Limit> = paths()
        .filter(|path| matches(LINTERS, path) && own.holds(path))
        .take(MAX_CHECKERS)
        .filter_map(|path| configured(path, files))
        .collect();
    if limits.is_empty() {
        return None;
    }
    let named = Named::read(scope, files);
    limits.retain(|limit| named.lints(limit.linter));
    let rooted = limits.iter().filter(|limit| limit.folder.is_empty());
    let rooted: Vec<&str> = rooted.map(|limit| limit.linter).collect();
    let mut outside = Vec::new();
    for limit in &mut limits {
        if limit.folder.is_empty() || rooted.contains(&limit.linter) {
            continue;
        }
        let beside = |path: &str| {
            let of_it = inside(path, limit.folder) && matches(language(limit.linter), path);
            of_it && path != limit.at.file && own.holds(path)
        };
        if !paths().any(beside) {
            (limit.folder, limit.lines) = ("", None);
        } else if named.names(&limit.at.file) {
            outside.push(Limit {
                folder: "",
                lines: None,
                at: limit.at.clone(),
                ..*limit
            });
        }
    }
    limits.extend(outside);
    let first = limits.first()?.at.clone();
    let listed = |path: &str| {
        let list = files.read(path, MAX_READ);
        list.is_none_or(|text| text.contains("\"max-lines\""))
    };
    let mut suppressions = paths().filter(|p| base(p) == ESLINT_LIST && own.holds(p));
    if suppressions.any(listed) {
        return None;
    }
    let sources = || paths().filter(|p| matches(SOURCES, p) && own.holds(p));
    if sources().count() > MAX_READS_PER_RULE {
        return Some(Err(first.file));
    }
    let mut unread = None;
    let mut unheld = 0_isize;
    for path in sources() {
        let applying = applying(&limits, path);
        if applying.is_empty() {
            return None;
        }
        let held = applying
            .iter()
            .any(|limit| matches(language(limit.linter), path));
        if !matches(LINTERS, path) {
            unheld += if held { -1 } else { 1 };
        }
        if let Some(limit) = applying.iter().find(|limit| limit.lines.is_none()) {
            if held {
                unread = unread.or(Some(limit.at.file.as_str()));
            }
            continue;
        }
        let Some(lines) = files.lines(path) else {
            unread = unread.or(Some(path));
            continue;
        };
        let over = |limit: &&&Limit| limit.lines.is_some_and(|most| lines > most);
        let mut over = applying.iter().filter(over).peekable();
        if over.peek().is_some() {
            if over.any(|limit| !limit.skips) {
                return None;
            }
            unread = unread.or(Some(path));
        }
    }
    let unread = unread.or((unheld > 0).then_some(first.file.as_str()));
    let unread = unread.map(String::from);
    Some(unread.map_or(Ok(first), Err))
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
