use super::build_files::uncommented;
use super::detect::wildcard;
use super::lint_runs::joined;
use super::packages::{base, parent};
use super::yaml_tree::{parse, Kind, Node};
use regex::Regex;
use std::rc::Rc;

const MAX_LINES: &str = "max-lines";
const FILE_LENGTH: &str = "file_length";
const MODULE_LINES: &str = "max-module-lines";
const PLAIN_KEYS: &str = "$schema|root|name|rules|extends|plugins|parser|parserOptions|languageOptions|settings|env|globals|linterOptions|noInlineConfig|reportUnusedDisableDirectives";
const PACKAGES: &str = "@eslint/js|eslint/config|globals|typescript-eslint|@typescript-eslint/parser|@typescript-eslint/eslint-plugin|eslint-config-prettier|eslint-config-prettier/flat|eslint-config-next/core-web-vitals|eslint-config-next/typescript|eslint-plugin-react|eslint-plugin-react-hooks|eslint-plugin-react-refresh|eslint-plugin-jsx-a11y|eslint-plugin-import|eslint-plugin-vue";
const PRESETS: &str = "eslint:recommended|prettier|next|next/core-web-vitals|next/typescript|plugin:@typescript-eslint/recommended|plugin:@typescript-eslint/recommended-type-checked|plugin:react/recommended|plugin:react/jsx-runtime|plugin:react-hooks/recommended|plugin:jsx-a11y/recommended|plugin:import/recommended|plugin:import/typescript|plugin:vue/vue3-essential|plugin:vue/vue3-recommended|plugin:prettier/recommended";
const IMPORT: &str = r#"^\s*(?:import\s+(?:[\w$*{},\s]+?\sfrom\s*)?|const\s+[\w$]+\s*=\s*require\()["']([^"'\n]+)["']\)?[ \t]*;?"#;
const EXPORT: &str = r"(?s)^(.*?)(?:export\s+default|module\.exports\s*=)\s*(?:(?:defineConfig|tseslint\.config)\((.*)\)|([\[{].*[\]}]))\s*;?\s*$";
const SPREAD: &str = "...";
const FLAT: &str = "eslint.config.";
const MODULES: &str = "*.js|*.mjs|*.cjs";
const SCRIPTS: &str = "*.js";
const TYPES: &str = "*.ts|*.tsx";
const SWIFT: &str = "*.swift";
const PYTHON: &str = "*.py";
const TYPED: &[&str] = &[
    "ts*.configs.recommended*",
    "ts*.configs.strict*",
    "ts*.configs.stylistic*",
    "plugin:@typescript-eslint/recommended*",
    "next",
    "next/*",
    "nextVitals",
    "nextTs",
];
const DOT_FILES: &str = "**/.*";
const UNCHECKED: &str = "too-many-lines|c0302|all|c|format|convention";
const MADE: &str = "CVS";
const PATTERNS: &str = r"^\.#|^\\.#";
const PASSING: &str = "10|10.0";
const SCORES: [&str; 2] = [
    "max(0,0iffatalelse10.0-((float(5*error+warning+refactor+convention)/statement)*10))",
    "10.0-((float(5*error+warning+refactor+convention)/statement)*10)",
];
const MAX_LISTED: usize = 200;
const NARROWED: &str = "only_rules|whitelist_rules|lenient|parent_config|child_config|baseline";

#[derive(Default)]
pub(super) struct Plain {
    pub most: Option<usize>,
    pub reads: Vec<&'static str>,
    pub usual: &'static str,
    pub left_out: Vec<String>,
    pub inside: Option<Vec<String>>,
    pub deep: bool,
}

fn among(all: &str, word: &str) -> bool {
    all.split('|').any(|one| one == word)
}

fn number(node: &Node) -> Option<usize> {
    node.text()?.parse().ok()
}

fn without_comments(text: &str) -> Option<String> {
    let mut code = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['"', '\'', '`', '/']) {
        let (before, from) = rest.split_at(at);
        code.push_str(before);
        let end = match from.as_bytes() {
            [b'`', ..] => return None,
            [b'/', b'/', ..] => {
                rest = &from[from.find('\n').unwrap_or(from.len())..];
                continue;
            }
            [b'/', b'*', ..] => {
                rest = &from[from[2..].find("*/")? + 4..];
                code.push(' ');
                continue;
            }
            [b'/', ..] | [] => 1,
            [quote, ..] => {
                let inside = from[1..].find([*quote as char, '\n'])?;
                let closed = from.as_bytes().get(inside + 1) == Some(quote);
                closed.then_some(inside + 2)?
            }
        };
        code.push_str(&from[..end]);
        rest = &from[end..];
    }
    Some(code + rest)
}

fn exported(code: &str) -> Option<Rc<Node>> {
    let found = Regex::new(EXPORT).ok()?.captures(code)?;
    let import = Regex::new(IMPORT).ok()?;
    let mut head = found.get(1)?.as_str();
    while let Some(one) = import.captures(head) {
        among(PACKAGES, one.get(1)?.as_str()).then_some(())?;
        head = &head[one.get(0)?.end()..];
    }
    if !head.trim().is_empty() {
        return None;
    }
    let body = match (found.get(2), found.get(3)) {
        (Some(given), _) => format!("[{}]", given.as_str()),
        (None, body) => body?.as_str().to_string(),
    };
    parse(&body)?.into_iter().next()
}

fn known(taken: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    let part = |part: &str| !part.is_empty() && part != "all" && part.chars().all(word);
    let name = taken.strip_prefix(SPREAD).unwrap_or(taken);
    name.split('.').all(part)
}

fn known_parents(extends: &Node) -> bool {
    match &extends.kind {
        Kind::List(all) => all
            .iter()
            .all(|one| one.text().is_some() && known_parents(one)),
        Kind::Text(taken) => among(PRESETS, taken) || (taken.contains(".configs.") && known(taken)),
        _ => false,
    }
}

fn rule_of(rules: &Node) -> Option<Option<usize>> {
    let spread = |key: &str| !key.starts_with(SPREAD) || known(key);
    let whole = rules.text().is_none_or(known);
    if !whole || !rules.entries().iter().all(|rule| spread(&rule.key)) {
        return None;
    }
    let Some(rule) = rules.get(MAX_LINES) else {
        return Some(None);
    };
    let Kind::List(items) = &rule.kind else {
        return None;
    };
    let [severity, most] = &items[..] else {
        return None;
    };
    severity.text().filter(|level| among("error|2", level))?;
    let skips = |key: &str, value: &Node| key != "max" && value.text() != Some("false");
    let mut options = most.entries().iter();
    if options.any(|one| skips(&one.key, &one.value)) {
        return None;
    }
    number(most.get("max").unwrap_or(most)).map(Some)
}

fn list(node: &Node) -> Option<Vec<String>> {
    let all = match &node.kind {
        Kind::List(all) => all
            .iter()
            .map(|one| one.text())
            .collect::<Option<Vec<_>>>()?,
        _ => vec![node.text()?],
    };
    let all = all.into_iter().filter(|one| !one.is_empty());
    Some(all.map(str::to_string).collect())
}

pub(super) fn anywhere(names: &[String]) -> Option<Vec<String>> {
    let known = |c: char| c.is_ascii_alphanumeric() || "_-./*".contains(c);
    let one = |name: &String| {
        let way = name.trim_start_matches("./").trim_start_matches("**/");
        let way = way.trim_start_matches('/');
        let plain = way.chars().all(known) && !way.contains("..");
        (plain && !way.trim_matches(['*', '/']).is_empty()).then(|| format!("**/{way}"))
    };
    let names = Some(names).filter(|names| names.len() <= MAX_LISTED)?;
    names.iter().map(one).collect()
}

fn in_object(object: &Node, out: &mut Plain) -> Option<()> {
    let typed = |taken: &str| {
        let name = taken.strip_prefix(SPREAD).unwrap_or(taken);
        TYPED.iter().any(|one| wildcard(one, name))
    };
    let more = object.get("extends").map(Node::texts).unwrap_or_default();
    if more.into_iter().chain(object.text()).any(typed) && !out.reads.contains(&TYPES) {
        out.reads.push(TYPES);
    }
    match &object.kind {
        Kind::List(items) => return items.iter().try_for_each(|item| in_object(item, out)),
        Kind::Text(taken) => return known(taken).then_some(()),
        Kind::Unknown(_) => return None,
        Kind::Map(_) => {}
    }
    for entry in object.entries() {
        match entry.key.as_str() {
            "rules" => out.most = rule_of(&entry.value)?.or(out.most),
            "extends" if !known_parents(&entry.value) => return None,
            "ignores" | "ignorePatterns" => out.left_out.extend(list(&entry.value)?),
            key if key.starts_with(SPREAD) && known(key) => {}
            key if !among(PLAIN_KEYS, key) => return None,
            _ => {}
        }
    }
    Some(())
}

pub(super) fn eslint(path: &str, text: &str) -> Option<Plain> {
    let name = base(path);
    let first = |text: &str| parse(text)?.into_iter().next();
    let json = text.trim_start().starts_with(['{', '/']);
    let (config, code) = match name {
        "package.json" => {
            let package = first(text)?;
            package.get("eslintIgnore").is_none().then_some(())?;
            (package.entry("eslintConfig")?.value.clone(), false)
        }
        ".eslintrc" | ".eslintrc.json" if json => (first(&without_comments(text)?)?, false),
        ".eslintrc" | ".eslintrc.json" | ".eslintrc.yml" | ".eslintrc.yaml" => {
            (first(text)?, false)
        }
        _ => (exported(&without_comments(text)?)?, true),
    };
    let flat = name.starts_with(FLAT);
    let mut plain = Plain {
        reads: if flat { vec![MODULES] } else { Vec::new() },
        usual: if flat { "" } else { SCRIPTS },
        ..Plain::default()
    };
    in_object(&config, &mut plain)?;
    let quoted = |name: &String| {
        let written = |quote| text.contains(&format!("{quote}{name}{quote}"));
        written('\'') || written('"')
    };
    let left_out = anywhere(&plain.left_out)?;
    (!code || plain.left_out.iter().all(quoted)).then_some(())?;
    let dots = (!flat).then(|| DOT_FILES.to_string());
    plain.left_out = left_out.into_iter().chain(dots).collect();
    Some(plain)
}

pub(super) fn swiftlint(path: &str, text: &str) -> Option<Plain> {
    let docs = parse(text)?;
    let mut plain = Plain {
        reads: vec![SWIFT],
        ..Plain::default()
    };
    let config = match &docs[..] {
        [] => return Some(plain),
        [config] => config,
        _ => return None,
    };
    for one in config.entries() {
        match one.key.as_str() {
            "excluded" => plain.left_out = anywhere(&list(&one.value)?)?,
            "included" => {
                let ways = list(&one.value)?;
                let ways = ways.iter().take(MAX_LISTED);
                let ways = ways.map(|way| joined(parent(path), way));
                plain.inside = Some(ways.collect::<Option<_>>()?);
            }
            key if among(NARROWED, key) => return None,
            _ => {}
        }
    }
    let Some(rule) = config.get(FILE_LENGTH) else {
        return Some(plain);
    };
    let skips = |key: &str, value: &Node| {
        !matches!(key, "warning" | "error") && value.text() != Some("false")
    };
    let mut options = rule.entries().iter();
    if options.any(|one| skips(&one.key, &one.value)) {
        return None;
    }
    plain.most = match &rule.kind {
        Kind::List(levels) => number(levels.get(1)?),
        _ => number(rule.get("error")?),
    };
    Some(plain)
}

fn settings(path: &str, text: &str) -> Vec<(String, String)> {
    let shared = !base(path).contains("pylintrc");
    let (mut inside, mut all) = (!shared, Vec::<(String, String)>::new());
    for line in text.lines() {
        let line = uncommented(line, "#").trim_end();
        if line.starts_with('[') && line.ends_with(']') {
            inside = !shared || line.contains("pylint");
            continue;
        }
        let said = |c: &char| !c.is_whitespace() && !"\"'[]".contains(*c);
        let bare: String = line.chars().filter(said).collect();
        if !inside || bare.is_empty() {
            continue;
        }
        let starts = !line.starts_with(char::is_whitespace);
        if let Some((key, value)) = bare.split_once(['=', ':']).filter(|_| starts) {
            let key = key.rsplit('.').next().unwrap_or(key);
            all.push((key.to_string(), value.to_string()));
        } else if let Some((_, value)) = all.last_mut() {
            value.extend([",", &bare]);
        }
    }
    all
}

pub(super) fn pylint(path: &str, text: &str) -> Option<Plain> {
    let mut plain = Plain {
        reads: vec![PYTHON],
        ..Plain::default()
    };
    for (key, value) in settings(path, text) {
        let mut items = value.split(',').filter(|item| !item.is_empty());
        let usual = match key.as_str() {
            "disable" => !items.any(|item| among(UNCHECKED, &item.to_ascii_lowercase())),
            "ignore" => {
                let names = items.filter(|item| *item != MADE).map(str::to_string);
                plain.left_out = anywhere(&names.collect::<Vec<_>>())?;
                true
            }
            "ignore-paths" => items.next().is_none(),
            "ignore-patterns" => items.all(|item| among(PATTERNS, item)),
            "fail-under" => among(PASSING, &value),
            "evaluation" => SCORES.contains(&value.as_str()),
            "exit-zero" | "errors-only" => false,
            "recursive" => {
                plain.deep = matches!(&*value, "yes" | "y" | "true");
                true
            }
            MODULE_LINES => {
                plain.most = Some(value.parse().ok()?);
                true
            }
            _ => !value.starts_with('{'),
        };
        usual.then_some(())?;
    }
    Some(plain)
}
