use super::build_files::uncommented;
use super::packages::base;
use super::yaml_tree::{parse, Kind, Node};
use regex::Regex;
use std::rc::Rc;

const MAX_LINES: &str = "max-lines";
const FILE_LENGTH: &str = "file_length";
const MODULE_LINES: &str = "max-module-lines";
const PLAIN_KEYS: &str = "$schema|name|rules|extends|plugins|parser|parserOptions|languageOptions|settings|env|globals|linterOptions|noInlineConfig|reportUnusedDisableDirectives";
const PACKAGES: &str = "@eslint/js|eslint/config|globals|typescript-eslint|@typescript-eslint/parser|@typescript-eslint/eslint-plugin|eslint-config-prettier|eslint-config-prettier/flat|eslint-config-next/core-web-vitals|eslint-config-next/typescript|eslint-plugin-react|eslint-plugin-react-hooks|eslint-plugin-react-refresh|eslint-plugin-jsx-a11y|eslint-plugin-import|eslint-plugin-vue";
const PRESETS: &str = "eslint:recommended|prettier|next|next/core-web-vitals|next/typescript|plugin:@typescript-eslint/recommended|plugin:@typescript-eslint/recommended-type-checked|plugin:react/recommended|plugin:react/jsx-runtime|plugin:react-hooks/recommended|plugin:jsx-a11y/recommended|plugin:import/recommended|plugin:import/typescript|plugin:vue/vue3-essential|plugin:vue/vue3-recommended|plugin:prettier/recommended";
const IMPORT: &str = r#"^\s*(?:import\s+(?:[\w$*{},\s]+?\sfrom\s*)?|const\s+[\w$]+\s*=\s*require\()["']([^"'\n]+)["']\)?[ \t]*;?"#;
const EXPORT: &str = r"(?s)^(.*?)(?:export\s+default|module\.exports\s*=)\s*(?:(?:defineConfig|tseslint\.config)\((.*)\)|([\[{].*[\]}]))\s*;?\s*$";
const SPREAD: &str = "...";
const NARROWED: &str =
    "included|excluded|only_rules|whitelist_rules|lenient|parent_config|child_config|baseline";
const UNCHECKED: &str = "too-many-lines|C0302|all|C|format|convention|ignore|ignore-paths|ignore-patterns|fail-under|exit-zero|errors-only";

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

fn in_object(object: &Node, out: &mut Option<usize>) -> Option<()> {
    match &object.kind {
        Kind::List(items) => return items.iter().try_for_each(|item| in_object(item, out)),
        Kind::Text(taken) => return known(taken).then_some(()),
        Kind::Unknown(_) => return None,
        Kind::Map(_) => {}
    }
    for entry in object.entries() {
        match entry.key.as_str() {
            "rules" => *out = rule_of(&entry.value)?.or(*out),
            "extends" if !known_parents(&entry.value) => return None,
            key if key.starts_with(SPREAD) && known(key) => {}
            key if !among(PLAIN_KEYS, key) => return None,
            _ => {}
        }
    }
    Some(())
}

pub(super) fn eslint(path: &str, text: &str) -> Option<usize> {
    let name = base(path);
    let first = |text: &str| parse(text)?.into_iter().next();
    let json = text.trim_start().starts_with(['{', '/']);
    let config = match name {
        "package.json" => first(text)?.entry("eslintConfig")?.value.clone(),
        ".eslintrc" | ".eslintrc.json" if json => first(&without_comments(text)?)?,
        ".eslintrc" | ".eslintrc.json" | ".eslintrc.yml" | ".eslintrc.yaml" => first(text)?,
        _ => exported(&without_comments(text)?)?,
    };
    let mut most = None;
    in_object(&config, &mut most)?;
    most
}

pub(super) fn swiftlint(_: &str, text: &str) -> Option<usize> {
    let docs = parse(text)?;
    let [config] = &docs[..] else {
        return None;
    };
    let mut all = config.entries().iter();
    if all.any(|one| among(NARROWED, &one.key)) {
        return None;
    }
    let rule = config.get(FILE_LENGTH)?;
    if let Kind::List(levels) = &rule.kind {
        return number(levels.get(1)?);
    }
    let skips = |key: &str, value: &Node| {
        !matches!(key, "warning" | "error") && value.text() != Some("false")
    };
    let mut options = rule.entries().iter();
    if options.any(|one| skips(&one.key, &one.value)) {
        return None;
    }
    number(rule.get("error")?)
}

pub(super) fn pylint(path: &str, text: &str) -> Option<usize> {
    let shared = !base(path).contains("pylintrc");
    let (mut inside, mut most) = (!shared, None);
    for line in text.lines() {
        let line = uncommented(line, "#").trim();
        if line.starts_with('[') && line.ends_with(']') {
            inside = !shared || line.contains("pylint");
            continue;
        }
        let word = |c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_';
        if inside && line.split(word).any(|word| among(UNCHECKED, word)) {
            return None;
        }
        if let Some(value) = line.strip_prefix(MODULE_LINES).filter(|_| inside) {
            let value = value.trim_start().strip_prefix(['=', ':'])?;
            most = Some(value.trim().parse().ok()?);
        }
    }
    most
}
