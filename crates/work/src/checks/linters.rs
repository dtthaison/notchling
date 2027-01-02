use super::build_files::uncommented;
use super::ci_runs::evidence;
use super::detect::{config_folder, matches, Scope, MAX_READS_PER_RULE};
use super::files::{Files, MAX_READ};
use super::limits::{ignoring, Named, Own, Use, MAX_CHECKERS, PACKAGE};
use super::model::Evidence;
use super::packages::base;
use super::yaml_tree::{parse, Entry, Kind, Node};
use ignore::gitignore::Gitignore;
use serde_json::Value;
use std::collections::BTreeMap;

const CONFIGS: &str = "eslint.config.*|.eslintrc*|.swiftlint.yml|pyproject.toml|.pylintrc";
const SHARED: &str = "*lint*/*.js|*lint*/*.cjs|*lint*/*.mjs|*lint*/*.ts|*lint*/*.json|*eslint*.js|*eslint*.cjs|*eslint*.mjs|*eslint*.json";
const ONLY_CONFIG: &str = "index.*|*.config.*|.eslintrc*";
const ESLINT_LIST: &str = "eslint-suppressions.json";
const ESLINT_MAX: usize = 300;
const MAX_LINES: &str = "max-lines";
const FILE_LENGTH: &str = "file_length";
const FILES: &str = "files";
const IGNORES: &str = "ignores";
const LEFT_OUT: &[&str] = &[IGNORES, "ignorePatterns", "globalIgnores"];
const MAX_LEFT_OUT: usize = 200;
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

fn eslint_values(code: &str) -> impl Iterator<Item = (usize, Option<Rule>)> + '_ {
    let all = code.match_indices(MAX_LINES).take(MAX_LEFT_OUT);
    all.filter_map(|(at, _)| {
        let value = code[at + MAX_LINES.len()..].trim_start_matches(['"', '\'']);
        let value = value.trim_start().strip_prefix(':')?.trim_start();
        let end = match value.starts_with('[') {
            true => value.find(']').map(|end| end + 1),
            false => value.find([',', '\n', '}']),
        };
        let line = code[..at].matches('\n').count();
        let value = value[..end.unwrap_or(value.len())].replace(':', ": ");
        let rule = match parse(&value) {
            Some(docs) => eslint_rule(line, docs.first()?),
            None => Some((line, None, false)),
        };
        Some((at, rule))
    })
}

fn list(code: &str) -> Option<(impl Iterator<Item = &str>, &str)> {
    let code = code.trim_start_matches(|c: char| c.is_whitespace() || "\"':(".contains(c));
    let (inside, rest) = code.strip_prefix('[')?.split_once(']')?;
    Some((inside.split(['"', '\'', '`']).skip(1).step_by(2), rest))
}

fn eslint_left_out(code: &str, flat: bool) -> Vec<&str> {
    let mut all = Vec::new();
    let blank = |c: char| c.is_whitespace() || "\"',".contains(c);
    for word in LEFT_OUT {
        for (at, _) in code.match_indices(word).take(MAX_LEFT_OUT) {
            let opens = code[..at].trim_end_matches(blank).ends_with('{');
            let alone = |rest: &str| opens && rest.trim_start_matches(blank).starts_with('}');
            let found = list(&code[at + word.len()..]);
            let found = found.filter(|(_, rest)| *word != IGNORES || alone(rest));
            all.extend(found.into_iter().flat_map(|(paths, _)| paths));
        }
    }
    let values = eslint_values(code).skip_while(|(_, rule)| flat && rule.is_none());
    for (at, _) in values.filter(|(_, rule)| rule.is_none()) {
        let Some(files) = code[..at].rfind(FILES) else {
            continue;
        };
        let mut deep = 0;
        let same_object = code[files..at].chars().all(|c| {
            deep += i32::from(c == '{') - i32::from(c == '}');
            deep >= 0
        });
        let found = list(&code[files + FILES.len()..]).filter(|_| same_object);
        all.extend(found.into_iter().flat_map(|(paths, _)| paths));
    }
    all
}

fn left_out(path: &str, text: &str) -> Gitignore {
    let (docs, code);
    let any_depth = base(path).starts_with(".eslintrc");
    let all: Vec<&str> = match linter_of(path) {
        "swiftlint" => {
            docs = parse(text).unwrap_or_default();
            let excluded = docs.iter().filter_map(|config| config.get("excluded"));
            excluded.flat_map(Node::texts).collect()
        }
        "eslint" if !is_yaml(path) => {
            code = code_of(text, "eslint");
            eslint_left_out(&code, !any_depth)
        }
        _ => Vec::new(),
    };
    let from_here = |path: &&str| match (any_depth, path.strip_prefix('!')) {
        (true, _) => path.to_string(),
        (_, Some(path)) => format!("!/{}", path.trim_start_matches("./")),
        (_, None) => format!("/{}", path.trim_start_matches("./")),
    };
    let named: Vec<String> = all.iter().take(MAX_LEFT_OUT).map(from_here).collect();
    ignoring(named.iter().map(String::as_str))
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
    let yaml = is_yaml(path);
    if yaml || base(path) == ".eslintrc" {
        let docs = parse(text);
        let config = docs.iter().flatten().next();
        let found = config.and_then(|config| match linter {
            "swiftlint" => swiftlint_rule(config),
            _ => {
                let of = |rule: &Entry| eslint_rule(rule.line, &rule.value);
                let rules = config.get("rules");
                let top = rules.and_then(|rules| rules.find(MAX_LINES, &of));
                top.or_else(|| config.find(MAX_LINES, &of))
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
    let code = code_of(text, linter);
    match linter {
        "eslint" => eslint_values(&code).find_map(|(_, rule)| rule),
        _ => pylint_rule(&code),
    }
}

fn code_of(text: &str, linter: &str) -> String {
    let marker = if linter == "eslint" { "//" } else { "#" };
    let code: Vec<&str> = text.lines().map(|l| uncommented(l, marker)).collect();
    code.join("\n")
}

fn is_yaml(path: &str) -> bool {
    path.ends_with(".yml") || path.ends_with(".yaml")
}

fn is_flat(path: &str) -> bool {
    matches("eslint.config.*", path)
}

fn under(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder);
    folder.is_empty() || rest.is_some_and(|rest| rest.starts_with('/'))
}

fn package_name(folder: &str, files: &dyn Files) -> Option<String> {
    let path = format!("{folder}/{PACKAGE}");
    let text = files.read(path.trim_start_matches('/'), MAX_READ)?;
    let package: Value = serde_json::from_str(&text).ok()?;
    let name = package["name"].as_str().filter(|name| !name.is_empty());
    name.map(str::to_string)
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
    package: Option<String>,
    left_out: Gitignore,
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
            package: None,
            left_out: left_out(path, text),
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
        under(source, self.folder) && matches(CONFIGS, self.path)
    }

    fn leaves_out(&self, source: &str) -> bool {
        let rest = source[self.folder.len()..].trim_start_matches('/');
        let found = self.left_out.matched_path_or_any_parents(rest, false);
        found.is_ignore()
    }

    fn given_to(&self, text: &str) -> bool {
        let by_name = |name: &String| {
            let short = name.replace("eslint-config-", "");
            let short = short.replace("/eslint-config", "");
            let mut words = text.split(|c: char| c.is_whitespace() || "\"'`[],".contains(c));
            words.any(|word| word == name || word == short || under(word, name))
        };
        text.contains(base(self.folder)) || self.package.as_ref().is_some_and(by_name)
    }
}

fn held(
    source: &str,
    limits: &[Limit],
    loose: &[&str],
    files: &dyn Files,
) -> Option<(isize, Option<String>)> {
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
    if mine && sure && by.iter().all(|limit| limit.leaves_out(source)) {
        return Some((0, None));
    }
    let nearer = |config: &&&str| {
        let folder = config_folder(config);
        let far = |limit: &&Limit| is_flat(limit.path) && limit.folder.len() < folder.len();
        under(source, folder) && !matches(CONFIGS, source) && by.iter().all(far)
    };
    let nearer = loose.iter().filter(|_| mine && sure).find(nearer);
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
    let unsure = unsure.or(nearer.copied());
    let side = if mine { -1 } else { 1 };
    Some((side, unsure.map(str::to_string)))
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
    let named = Named::of(scope, files);
    let mut uses = BTreeMap::new();
    limits.retain_mut(|limit| {
        let linter = linter_of(limit.path);
        let used = *uses.entry(linter).or_insert_with(|| named.lints(linter));
        limit.used = used.unwrap_or(Use::ByName);
        limit.package = package_name(limit.folder, files);
        used.is_some()
    });
    let Some(first) = limits.first().map(|limit| limit.at.clone()) else {
        return named.unseen.clone().map(Err);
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
        let takes_it = |(path, text): &(&str, String)| {
            let same = *path != limit.path && linter_of(path) == linter_of(limit.path);
            same && limit.given_to(text)
        };
        let may_reach = || {
            limit.used != Use::Spelled
                || !sources.iter().any(|p| code(p) && !matches(ONLY_CONFIG, p))
                || configs.iter().any(takes_it)
        };
        limit.wide =
            named.names(limit.path) || (free.iter().any(|path| limit.reads(path)) && may_reach());
    }
    let loose = |(path, text): &&(&str, String)| {
        let has = |l: &Limit| l.path == *path || (!l.folder.is_empty() && l.given_to(text));
        is_flat(path) && !text.contains("../") && !limits.iter().any(has)
    };
    let loose: Vec<&str> = configs
        .iter()
        .filter(loose)
        .map(|(path, _)| *path)
        .collect();
    let by_action = limits.iter().find(|limit| limit.used == Use::ByAction);
    let mut unsure = by_action.map(|limit| limit.at.file.clone());
    let (mut strays, mut left_out) = (0, false);
    for path in &sources {
        let (side, open) = held(path, &limits, &loose, files)?;
        unsure = unsure.or(open);
        if !matches(CONFIGS, path) {
            strays += side;
            left_out |= side == 0;
        }
    }
    let most = strays + isize::from(left_out) > 0;
    let unsure = unsure.or(most.then(|| first.file.clone()));
    Some(unsure.map_or(Ok(first), Err))
}

pub fn linter_limit(scope: &Scope, files: &dyn Files) -> Option<Evidence> {
    enforced(scope, files)?.ok()
}

pub fn linter_limit_uncounted(scope: &Scope, files: &dyn Files) -> Option<String> {
    enforced(scope, files)?.err()
}
