use super::ci_runs::evidence;
use super::detect::{matches, Scope, MAX_READS_PER_RULE};
use super::files::{Files, MAX_READ};
use super::limits::{Named, Own, MAX_CHECKERS};
use super::lint_runs::{joined, under, Use};
use super::model::Evidence;
use super::packages::{base, parent};
use super::plain;
use std::collections::BTreeSet;

const SOURCES: &str = "*.rs|*.ts|*.tsx|*.js|*.jsx|*.mjs|*.cjs|*.py|*.go|*.dart|*.swift|*.c|*.cc|*.cpp|*.h|*.hpp|*.kt|*.java|*.rb|*.php";
const ENDS: &[&str] = &[
    "",
    ".js",
    ".cjs",
    ".mjs",
    ".ts",
    ".json",
    ".yml",
    "/index.js",
    "/index.mjs",
    "/index.ts",
];
const ESLINT_LIST: &str = "eslint-suppressions.json";
const MAX_TAKEN: usize = 20;

pub(super) struct Linter {
    pub name: &'static str,
    pub flags: &'static str,
    pub takes_config: &'static [&'static str],
    pub not_runs: &'static [&'static str],
    configs: &'static str,
    homes: &'static str,
    home_marks: &'static [&'static str],
    shared: &'static str,
    language: &'static str,
    rule: &'static str,
    most: fn(&str, &str) -> Option<usize>,
}

const LINTERS: &[Linter] = &[
    Linter {
        name: "eslint",
        flags: "--|--max-warnings|--ext|--quiet|--fix|--cache|--cache-location|--cache-strategy|--format|-f|--output-file|-o|--color|--no-color|--concurrency|--no-error-on-unmatched-pattern|--report-unused-disable-directives",
        takes_config: &["-c", "--config"],
        not_runs: &[],
        configs: "eslint.config.*|.eslintrc*",
        homes: "package.json",
        home_marks: &["\"eslintConfig\""],
        shared: "*lint*/*.js|*lint*/*.cjs|*lint*/*.mjs|*lint*/*.ts|*lint*/*.json|*eslint*.js|*eslint*.cjs|*eslint*.mjs|*eslint*.json",
        language: "*.ts|*.tsx|*.js|*.jsx|*.mjs|*.cjs",
        rule: "max-lines",
        most: plain::eslint,
    },
    Linter {
        name: "swiftlint",
        flags: "--|--strict|--quiet|--reporter|--no-cache|--cache-path|--progress",
        takes_config: &["--config"],
        not_runs: &[
            "version", "rules", "analyze", "autocorrect", "generate-docs", "baseline", "reporters",
            "docs", "help",
        ],
        configs: ".swiftlint.yml",
        homes: "",
        home_marks: &[],
        shared: "*swiftlint*.yml|*swiftlint*.yaml",
        language: "*.swift",
        rule: "file_length",
        most: plain::swiftlint,
    },
    Linter {
        name: "pylint",
        flags: "--|-j|--jobs|-v|--verbose|-f|--output-format|--output|--recursive|-r|--reports|-s|--score|--load-plugins",
        takes_config: &["--rcfile"],
        not_runs: &[],
        configs: "pylintrc|.pylintrc|pylintrc.toml|.pylintrc.toml",
        homes: "pyproject.toml|setup.cfg|tox.ini",
        home_marks: &["[tool.pylint", "[pylint"],
        shared: "*pylintrc*",
        language: "*.py",
        rule: "max-module-lines",
        most: plain::pylint,
    },
];

fn mentions<'t>(text: &'t str, rule: &'t str) -> impl Iterator<Item = usize> + 't {
    let part = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let alone = move |at: &usize| {
        !text[..*at].ends_with(part) && !text[at + rule.len()..].starts_with(part)
    };
    text.match_indices(rule).map(|(at, _)| at).filter(alone)
}

fn taken(path: &str, text: &str) -> BTreeSet<String> {
    let words = text.split(|c: char| c.is_whitespace() || "\"'`,()[]".contains(c));
    let near = words.filter(|word| word.starts_with("./") || word.starts_with("../"));
    let near = near
        .take(MAX_TAKEN)
        .filter_map(|way| joined(parent(path), way));
    near.flat_map(|way| ENDS.iter().map(move |end| format!("{way}{end}")))
        .collect()
}

struct Setup<'a> {
    linter: &'static Linter,
    said: &'a str,
    plain: Option<(usize, Evidence)>,
}

impl<'a> Setup<'a> {
    fn of(linter: &'static Linter, own: &BTreeSet<&'a str>, files: &dyn Files) -> Option<Self> {
        let whole = |path: &str| {
            let text = files.read(path, MAX_READ);
            text.filter(|text| text.len() < MAX_READ)
        };
        let has_rule = |text: &str| mentions(text, linter.rule).next().is_some();
        let mut configs = Vec::new();
        let mut said = Vec::new();
        for pattern in [linter.configs, linter.homes, linter.shared] {
            let found = own.iter().filter(|path| matches(pattern, path));
            let found = found.filter(|path| base(path) != ESLINT_LIST);
            for path in found.take(MAX_CHECKERS).copied() {
                let text = whole(path);
                let marked =
                    |text: &String| linter.home_marks.iter().any(|mark| text.contains(mark));
                let config = match pattern == linter.shared {
                    true => false,
                    false => pattern == linter.configs || text.as_ref().is_none_or(marked),
                };
                let rule = text.as_deref().map_or(config, has_rule);
                if rule && (config || pattern == linter.shared) && !said.contains(&path) {
                    said.push(path);
                }
                if config {
                    configs.push((path, text));
                }
            }
        }
        let texts = configs
            .iter()
            .filter_map(|(path, text)| Some((path, text.as_ref()?)));
        let near: BTreeSet<String> = texts.flat_map(|(path, text)| taken(path, text)).collect();
        let near = own
            .iter()
            .filter(|path| near.contains(**path) && !said.contains(path));
        let near = near.filter(|path| whole(path).is_some_and(|text| has_rule(&text)));
        let near: Vec<&str> = near.copied().collect();
        said.extend(near);
        let plain = match (&configs[..], &said[..]) {
            ([(path, Some(text))], [_]) => {
                let mut all = mentions(text, linter.rule);
                let at = all.next().filter(|_| all.next().is_none());
                let most = at.and_then(|_| (linter.most)(path, text));
                most.zip(at).map(|(most, at)| {
                    let line = text[..at].matches('\n').count();
                    let shown = text.lines().nth(line).unwrap_or_default();
                    (most, evidence(path, line, shown))
                })
            }
            _ => None,
        };
        Some(Setup {
            linter,
            said: said.first()?,
            plain,
        })
    }

    fn holds_all(&self, named: bool, sources: &[&str]) -> bool {
        let mine = |path: &&&str| matches(self.linter.language, path) && **path != self.said;
        let mut mine = sources.iter().filter(mine).peekable();
        mine.peek().is_some() && (named || mine.all(|path| under(path, parent(self.said))))
    }
}

fn enforced(scope: &Scope, files: &dyn Files) -> Option<Result<Evidence, String>> {
    let own = Own::paths(scope, files);
    let setups = LINTERS
        .iter()
        .filter_map(|linter| Setup::of(linter, &own, files));
    let setups: Vec<Setup> = setups.collect();
    if setups.is_empty() {
        return None;
    }
    let sources = own.iter().filter(|path| matches(SOURCES, path)).copied();
    let sources: Vec<&str> = sources.collect();
    let named = Named::of(scope, files);
    let mut plain = Vec::new();
    let mut doubts = Vec::new();
    for setup in &setups {
        match (named.lints(setup.linter, setup.said), &setup.plain) {
            (Use::No, _) => {
                let hidden = named.unseen.as_deref();
                doubts.extend(hidden.map(|file| (setup.linter, file)));
            }
            (Use::Runs { named }, Some((most, at))) if setup.holds_all(named, &sources) => {
                plain.push((setup.linter, *most, at));
            }
            _ => doubts.push((setup.linter, setup.said)),
        }
    }
    let doubt = doubts.first().map(|(_, file)| file.to_string());
    let Some((_, _, at)) = plain.first() else {
        return doubt.map(Err);
    };
    if sources.len() > MAX_READS_PER_RULE {
        return Some(Err(at.file.clone()));
    }
    let least = plain.iter().map(|(_, most, _)| *most).min()?;
    let reads = |linter: &Linter, path: &str| matches(linter.language, path);
    let mut uncounted = None;
    for path in sources {
        if doubts.iter().any(|(linter, _)| reads(linter, path)) {
            continue;
        }
        let own = plain.iter().find(|(linter, ..)| reads(linter, path));
        match files.lines(path) {
            Some(lines) if lines > own.map_or(least, |(_, most, _)| *most) => return None,
            Some(_) => {}
            None => uncounted = uncounted.or(Some(path.to_string())),
        }
    }
    Some(doubt.or(uncounted).map_or_else(|| Ok((*at).clone()), Err))
}

pub fn linter_limit(scope: &Scope, files: &dyn Files) -> Option<Evidence> {
    enforced(scope, files)?.ok()
}

pub fn linter_limit_uncounted(scope: &Scope, files: &dyn Files) -> Option<String> {
    enforced(scope, files)?.err()
}
