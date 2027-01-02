use super::build_files::uncommented;
use super::ci_runs::evidence;
use super::detect::{config_folder, matches, Scope, MAX_READS_PER_RULE};
use super::files::{Files, MAX_READ};
use super::limits::{Named, Own, Use, MAX_CHECKERS, PACKAGE};
use super::model::Evidence;
use super::packages::{base, parent};
use super::yaml_tree::{parse, Kind, Node};

const CONFIGS: &str = "eslint.config.*|.eslintrc*|.swiftlint.yml|pyproject.toml|.pylintrc";
const SHARED: &str = "*lint*/*.js|*lint*/*.cjs|*lint*/*.mjs|*lint*/*.ts|*lint*/*.json|*eslint*.js|*eslint*.cjs|*eslint*.mjs|*eslint*.json";
const ONLY_CONFIG: &str = "index.*|*.config.*|.eslintrc*";
const ESLINT_LIST: &str = "eslint-suppressions.json";
const ESLINT_MAX: usize = 300;
const MAX_LINES: &str = "max-lines";
const FILE_LENGTH: &str = "file_length";
const SOURCES: &str = "*.rs|*.ts|*.tsx|*.js|*.jsx|*.mjs|*.cjs|*.py|*.go|*.dart|*.swift|*.c|*.cc|*.cpp|*.h|*.hpp|*.kt|*.java|*.rb|*.php";

type Rule = (usize, Option<usize>, bool);

fn eslint_rule(line: usize, value: &Node) -> Option<Rule> {
    let (severity, options) = match &value.kind {
        Kind::List(items) => (&**items.first()?, items.get(1)),
        _ => (value, None),
    };
    match severity.text() {
        Some("error" | "2") => {}
        Some("off" | "warn" | "0" | "1") => return None,
        _ => return Some((line, None, false)),
    }
    let most = options.and_then(|all| all.get("max").or_else(|| all.text().map(|_| &**all)));
    let skips = |key: &&str| {
        let on = options.and_then(|all| all.get(key));
        on.is_some_and(|on| on.text() != Some("false"))
    };
    let most = match most {
        Some(most) => most.text().and_then(|most| most.parse().ok()),
        None => Some(ESLINT_MAX),
    };
    let skips = ["skipBlankLines", "skipComments"].iter().any(skips);
    Some((line, most, skips))
}

fn eslint_code(code: &str) -> Option<Rule> {
    code.match_indices(MAX_LINES).find_map(|(at, _)| {
        let value = code[at + MAX_LINES.len()..].trim_start_matches(['"', '\'']);
        let value = value.trim_start().strip_prefix(':')?.trim_start();
        let end = match value.starts_with('[') {
            true => value.find(']').map(|end| end + 1),
            false => value.find([',', '\n', '}']),
        };
        let line = code[..at].matches('\n').count();
        let value = value[..end.unwrap_or(value.len())].replace(':', ": ");
        match parse(&value) {
            Some(docs) => eslint_rule(line, docs.first()?),
            None => Some((line, None, false)),
        }
    })
}

fn swiftlint_rule(config: &Node) -> Option<Rule> {
    let rule = config.entry(FILE_LENGTH)?;
    let off = config.get("disabled_rules").map(Node::texts);
    let off = off.is_some_and(|off| off.contains(&FILE_LENGTH));
    let error = rule.value.get("error").map(Node::text);
    let error = error.or_else(|| rule.value.texts().get(1).map(|second| Some(*second)))?;
    let skips = rule
        .value
        .get("ignore_comment_only_lines")
        .and_then(Node::text);
    let most = error.and_then(|error| error.parse().ok());
    (!off && error != Some("")).then_some((rule.line, most, skips == Some("true")))
}

fn pylint_rule(code: &str) -> Option<Rule> {
    if code.contains("too-many-lines") || code.contains("C0302") {
        return None;
    }
    let mut lines = code.lines().enumerate();
    let (line, text) =
        lines.find_map(|(at, l)| Some((at, l.trim().strip_prefix("max-module-lines")?)))?;
    let most = text.trim().strip_prefix('=')?.trim().parse().ok()?;
    Some((line, Some(most), false))
}

fn rule_of(path: &str, text: &str) -> Option<Rule> {
    let linter = linter_of(path);
    let yaml = path.ends_with(".yml") || path.ends_with(".yaml");
    if yaml || base(path) == ".eslintrc" {
        let docs = parse(text);
        let config = docs.iter().flatten().next();
        let found = config.and_then(|config| match linter {
            "swiftlint" => swiftlint_rule(config),
            _ => {
                let rule = config.find(MAX_LINES)?;
                eslint_rule(rule.line, &rule.value)
            }
        });
        if docs.is_none() && yaml {
            let said = |line: &str| line.contains(MAX_LINES) || line.contains(FILE_LENGTH);
            return Some((text.lines().position(said)?, None, false));
        }
        if yaml || found.is_some() {
            return found;
        }
    }
    let marker = if linter == "eslint" { "//" } else { "#" };
    let code: Vec<&str> = text.lines().map(|l| uncommented(l, marker)).collect();
    match linter {
        "eslint" => eslint_code(&code.join("\n")),
        _ => pylint_rule(&code.join("\n")),
    }
}

fn linter_of(path: &str) -> &'static str {
    match base(path) {
        ".swiftlint.yml" => "swiftlint",
        "pyproject.toml" | ".pylintrc" => "pylint",
        _ => "eslint",
    }
}

struct Limit<'a> {
    path: &'a str,
    folder: &'a str,
    most: Option<usize>,
    skips: bool,
    at: Evidence,
    used: Use,
    wide: bool,
}

impl<'a> Limit<'a> {
    fn of(path: &'a str, text: &str) -> Option<Limit<'a>> {
        let (line, most, skips) = rule_of(path, text)?;
        Some(Limit {
            path,
            folder: config_folder(path),
            most,
            skips,
            at: evidence(path, line, text.lines().nth(line).unwrap_or("")),
            used: Use::ByName,
            wide: false,
        })
    }

    fn reads(&self, source: &str) -> bool {
        let language = match linter_of(self.path) {
            "eslint" => "*.ts|*.tsx|*.js|*.jsx|*.mjs|*.cjs",
            "swiftlint" => "*.swift",
            _ => "*.py",
        };
        matches(language, source)
    }

    fn covers(&self, source: &str) -> bool {
        let rest = source.strip_prefix(self.folder);
        let under = self.folder.is_empty() || rest.is_some_and(|rest| rest.starts_with('/'));
        under && matches(CONFIGS, self.path)
    }
}

fn held(source: &str, limits: &[Limit], files: &dyn Files) -> Option<(bool, Option<String>)> {
    let near = |mine: bool| -> Vec<&Limit> {
        let of_it = |limit: &&Limit| limit.reads(source) == mine && limit.covers(source);
        let folder = limits.iter().filter(of_it).map(|l| l.folder.len()).max();
        let near = limits.iter().filter(of_it);
        near.filter(|l| Some(l.folder.len()) == folder).collect()
    };
    let wide = |mine: bool| {
        let wide = limits.iter().filter(|limit| limit.wide);
        wide.filter(|limit| limit.reads(source) == mine).collect()
    };
    let (mine, sure, by) = [
        (true, true, near(true)),
        (true, false, wide(true)),
        (false, true, near(false)),
        (false, false, wide(false)),
    ]
    .into_iter()
    .find(|(.., by)| !by.is_empty())?;
    let lines = files.lines(source);
    let over = |limit: &&Limit| matches!((lines, limit.most), (Some(n), Some(most)) if n > most);
    let broken = |limit: &&Limit| over(limit) && !(mine && limit.skips);
    if by.iter().any(broken) && (sure || by.iter().all(broken)) {
        return None;
    }
    let open = by.iter().find(|limit| !sure || limit.most.is_none());
    let uncounted = lines.is_none() && by.iter().any(|limit| limit.most.is_some());
    let unsure = match open {
        Some(limit) if mine => Some(limit.path),
        _ => (uncounted || by.iter().any(over)).then_some(source),
    };
    Some((mine, unsure.map(str::to_string)))
}

fn enforced(scope: &Scope, files: &dyn Files) -> Option<Result<Evidence, String>> {
    let own = Own::read(scope, files);
    let paths = || scope.entries.iter().map(|(path, _)| *path);
    let of = |pattern: &'static str| paths().filter(move |path| matches(pattern, path));
    let shared = of(SHARED).filter(|path| !matches(CONFIGS, path) && base(path) != ESLINT_LIST);
    let configs = of(CONFIGS).chain(shared).filter(|path| own.holds(path));
    let read = |path: &'_ str| files.read(path, MAX_READ).unwrap_or_default();
    let configs = configs.take(MAX_CHECKERS).map(|path| (path, read(path)));
    let configs: Vec<(&str, String)> = configs.collect();
    let limits = configs
        .iter()
        .filter_map(|(path, text)| Limit::of(path, text));
    let mut limits: Vec<Limit> = limits.collect();
    if limits.is_empty() {
        return None;
    }
    let named = Named::read(scope, files);
    limits.retain_mut(|limit| {
        let used = named.lints(linter_of(limit.path));
        limit.used = used.unwrap_or(Use::ByName);
        used.is_some()
    });
    let Some(first) = limits.first().map(|limit| limit.at.clone()) else {
        return named.unseen.map(Err);
    };
    let listed = |path: &str| {
        let list = files.read(path, MAX_READ);
        list.is_none_or(|text| text.contains("\"max-lines\""))
    };
    let mut suppressions = paths().filter(|p| base(p) == ESLINT_LIST && own.holds(p));
    if suppressions.any(listed) {
        return None;
    }
    let sources: Vec<&str> = of(SOURCES).filter(|path| own.holds(path)).collect();
    if sources.len() > MAX_READS_PER_RULE {
        return Some(Err(first.file));
    }
    let free = |path: &&&str| !limits.iter().any(|l| l.reads(path) && l.covers(path));
    let free: Vec<&str> = sources.iter().filter(free).copied().collect();
    for limit in &mut limits {
        let code = |path: &&str| limit.reads(path) && limit.covers(path);
        let of_package = |path: &str| base(path) == PACKAGE && parent(path) == limit.folder;
        let takes_it = |(path, text): &(&str, String)| {
            let same = *path != limit.path && linter_of(path) == linter_of(limit.path);
            same && text.contains(base(limit.folder))
        };
        let may_reach = || {
            limit.used != Use::Spelled
                || paths().any(of_package)
                || !sources.iter().any(|p| code(p) && !matches(ONLY_CONFIG, p))
                || configs.iter().any(takes_it)
        };
        limit.wide =
            named.names(limit.path) || (free.iter().any(|path| limit.reads(path)) && may_reach());
    }
    let by_action = limits.iter().find(|limit| limit.used == Use::ByAction);
    let mut unsure = by_action.map(|limit| limit.at.file.clone());
    let mut strays = 0_isize;
    for path in &sources {
        let (mine, open) = held(path, &limits, files)?;
        unsure = unsure.or(open);
        strays += match matches(CONFIGS, path) {
            true => 0,
            false if mine => -1,
            false => 1,
        };
    }
    let unsure = unsure.or((strays > 0).then(|| first.file.clone()));
    Some(unsure.map_or(Ok(first), Err))
}

pub fn linter_limit(scope: &Scope, files: &dyn Files) -> Option<Evidence> {
    enforced(scope, files)?.ok()
}

pub fn linter_limit_uncounted(scope: &Scope, files: &dyn Files) -> Option<String> {
    enforced(scope, files)?.err()
}
