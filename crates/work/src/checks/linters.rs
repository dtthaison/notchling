use super::ci_runs::evidence;
use super::detect::{matches, Scope, MAX_READS_PER_RULE};
use super::files::{Files, MAX_READ};
use super::limits::{ignoring, Named, Own, MAX_CHECKERS, MAX_TRIED};
use super::lint_runs::{joined, under, Run, Use};
use super::model::Evidence;
use super::packages::{base, extension, folders_above, parent, OTHER_CODE};
use super::plain::{self, anywhere, Plain};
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
    pub takes: &'static str,
    pub takes_config: &'static [&'static str],
    pub verb: Option<&'static str>,
    pub not_runs: &'static [&'static str],
    pub bare: Option<&'static str>,
    pub hooked: &'static str,
    configs: &'static str,
    homes: &'static str,
    home_marks: &'static [&'static str],
    shared: &'static str,
    language: &'static str,
    package: Option<&'static str>,
    ignores: Option<&'static str>,
    rule: &'static str,
    usual: Option<usize>,
    pub built_by: Option<&'static str>,
    plain: fn(&str, &str) -> Option<Plain>,
}

const LINTERS: &[Linter] = &[
    Linter {
        name: "eslint",
        flags: "--|--quiet|--fix|--cache|--color|--no-color|--no-error-on-unmatched-pattern|--report-unused-disable-directives",
        takes: "--max-warnings|--ext|--cache-location|--cache-strategy|--format|-f|--output-file|-o|--concurrency|-c|--config",
        takes_config: &["-c", "--config"],
        verb: None,
        not_runs: &[],
        bare: Some("eslint.config.*"),
        hooked: "*.js|*.mjs|*.cjs",
        configs: "eslint.config.*|.eslintrc*",
        homes: "package.json",
        home_marks: &["\"eslintConfig\"", "\"eslintIgnore\""],
        shared: "*lint*/*.js|*lint*/*.cjs|*lint*/*.mjs|*lint*/*.ts|*lint*/*.json|*eslint*.js|*eslint*.cjs|*eslint*.mjs|*eslint*.json",
        language: "*.ts|*.tsx|*.js|*.jsx|*.mjs|*.cjs",
        package: None,
        ignores: Some(".eslintignore"),
        rule: "max-lines",
        usual: None,
        built_by: None,
        plain: plain::eslint,
    },
    Linter {
        name: "swiftlint",
        flags: "--|--strict|--quiet|--no-cache|--progress",
        takes: "--reporter|--cache-path|--config",
        takes_config: &["--config"],
        verb: Some("lint"),
        not_runs: &[
            "version", "rules", "analyze", "autocorrect", "generate-docs", "baseline", "reporters",
            "docs", "help",
        ],
        bare: Some("*"),
        hooked: "*.swift",
        configs: ".swiftlint.yml",
        homes: "",
        home_marks: &[],
        shared: "*swiftlint*.yml|*swiftlint*.yaml",
        language: "*.swift",
        package: None,
        ignores: None,
        rule: "file_length",
        usual: Some(1000),
        built_by: Some("xcodebuild"),
        plain: plain::swiftlint,
    },
    Linter {
        name: "pylint",
        flags: "--|-v|--verbose",
        takes: "-j|--jobs|-f|--output-format|--output|--recursive|-r|--reports|-s|--score|--load-plugins|--rcfile",
        takes_config: &["--rcfile"],
        verb: None,
        not_runs: &[],
        bare: None,
        hooked: "*.py",
        configs: "pylintrc|.pylintrc|pylintrc.toml|.pylintrc.toml",
        homes: "pyproject.toml|setup.cfg|tox.ini",
        home_marks: &["[tool.pylint", "[pylint"],
        shared: "*pylintrc*",
        language: "*.py",
        package: Some("__init__.py"),
        ignores: None,
        rule: "max-module-lines",
        usual: Some(1000),
        built_by: None,
        plain: plain::pylint,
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

type Limit = Option<(usize, Evidence)>;
type Runs = [(Run, Evidence)];

struct Setup<'a> {
    linter: &'static Linter,
    said: &'a str,
    plain: Option<(Plain, Option<Evidence>)>,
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
        let (path, text) = match &configs[..] {
            [] => ("", Some("")),
            [(path, text)] => (*path, text.as_deref()),
            [(path, _), ..] => (*path, None),
        };
        let has_files = || own.iter().any(|path| matches(linter.language, path));
        let usual = linter.usual.filter(|_| said.is_empty());
        let usual = usual.filter(|_| !path.is_empty() || has_files());
        let plain = text.filter(|_| said.len() < 2).and_then(|text| {
            let mut plain = (linter.plain)(path, text)?;
            let ignores = linter.ignores.and_then(|name| joined(parent(path), name));
            if let Some(list) = ignores.filter(|list| own.contains(list.as_str())) {
                let list = whole(&list)?;
                let names = list.lines().map(str::trim_end);
                let names = names.filter(|name| !name.is_empty() && !name.starts_with('#'));
                let names: Vec<String> = names.map(str::to_string).collect();
                plain.left_out.extend(anywhere(&names)?);
            }
            if usual.is_some() {
                plain.most = usual;
                return Some((plain, None));
            }
            let mut all = mentions(text, linter.rule);
            let at = all.next().filter(|_| all.next().is_none())?;
            let line = text[..at].matches('\n').count();
            let shown = text.lines().nth(line).unwrap_or_default();
            Some((plain, Some(evidence(path, line, shown))))
        });
        let said = said.first().copied();
        Some(Setup {
            linter,
            said: said.or(usual.map(|_| path))?,
            plain,
        })
    }

    fn held(&self, named: &Named, runs: &Runs, sources: &[&str], own: &BTreeSet<&str>) -> Limit {
        let (plain, at) = self.plain.as_ref()?;
        let left_out = ignoring(plain.left_out.iter().map(String::as_str));
        let is_in = |path: &str, all: &[String]| all.iter().any(|folder| under(path, folder));
        let read = |path: &str| {
            let out = left_out.matched_path_or_any_parents(path, false);
            let inside = plain.inside.as_ref();
            let near = under(path, parent(self.said));
            let mut runs = runs.iter().filter(|(run, _)| near || run.named);
            let bare = self.linter.package.and_then(|mark| {
                let marked = |folder: &str| own.contains(format!("{folder}/{mark}").as_str());
                folders_above(path).find(|folder| !named.spend(1) || !marked(folder))
            });
            !out.is_ignore()
                && inside.is_none_or(|all| is_in(path, all))
                && runs.any(|(run, _)| named.spend(run.cost()) && reads(run, plain, path, bare))
        };
        let mine = |path: &&&str| matches(self.linter.language, path) && **path != self.said;
        let mut mine = sources.iter().filter(mine).peekable();
        let counted = sources.len() <= MAX_READS_PER_RULE && mine.peek().is_some();
        let at = at.as_ref().or(runs.first().map(|(_, at)| at))?;
        (counted && mine.all(|path| read(path))).then_some((plain.most?, at.clone()))
    }
}

fn reads(run: &Run, plain: &Plain, path: &str, bare: Option<&str>) -> bool {
    let ends = run.ends.as_deref().unwrap_or(plain.usual);
    let replaced = run.ends.is_some() && !plain.usual.is_empty();
    let usual = plain.reads.iter().any(|all| matches(all, path)) && !replaced;
    let known = usual || matches(ends, path);
    let given = run.only.as_ref().is_none_or(|only| matches(only, path));
    let deep = plain.deep || run.deep || run.only.is_some();
    let bare = bare.filter(|_| !deep);
    let reached = |from: &String| {
        path == from || (under(path, from) && bare.is_none_or(|bare| under(from, bare)))
    };
    known && given && run.paths.iter().any(reached)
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
    named.left.set(MAX_TRIED);
    let mut plain = Vec::new();
    let mut doubts = Vec::new();
    for setup in &setups {
        let linter = setup.linter;
        let blamed = |other: &str| match setup.said {
            "" => other.to_string(),
            said => said.to_string(),
        };
        match named.lints(linter, setup.said) {
            Use::No if setup.said.is_empty() => {}
            Use::No => doubts.extend(named.unseen.iter().map(|file| (linter, file.clone()))),
            Use::Unsure(file) => doubts.push((linter, blamed(&file))),
            Use::Runs(runs) => match setup.held(named, &runs, &sources, &own) {
                Some((most, at)) => plain.push((setup, most, at)),
                None => {
                    let file = runs.first().map_or("", |(_, at)| &at.file);
                    doubts.push((linter, blamed(file)));
                }
            },
        }
    }
    let doubt = doubts.first().map(|(_, file)| file.to_string());
    let Some((_, _, at)) = plain.first() else {
        return doubt.map(Err);
    };
    let least = plain.iter().map(|(_, most, _)| *most).min()?;
    let reads = |linter: &Linter, path: &str| matches(linter.language, path);
    let other = |path: &&&str| {
        let code = extension(path).is_some_and(|end| OTHER_CODE.contains(&end));
        code && !matches(SOURCES, path)
    };
    let (mut uncounted, mut strays) = (None, own.iter().filter(other).count() as isize);
    for path in sources {
        if doubts.iter().any(|(linter, _)| reads(linter, path)) {
            continue;
        }
        let own = plain.iter().find(|(setup, ..)| reads(setup.linter, path));
        strays += match own {
            Some((setup, ..)) if setup.said == path => 0,
            Some(_) => -1,
            None => 1,
        };
        match files.lines(path) {
            Some(lines) if lines > own.map_or(least, |(_, most, _)| *most) => return None,
            Some(_) => {}
            None => uncounted = uncounted.or(Some(path.to_string())),
        }
    }
    let most = (strays > 0).then(|| at.file.clone());
    let unsure = doubt.or(uncounted).or(most);
    Some(unsure.map_or_else(|| Ok(at.clone()), Err))
}

pub fn linter_limit(scope: &Scope, files: &dyn Files) -> Option<Evidence> {
    enforced(scope, files)?.ok()
}

pub fn linter_limit_uncounted(scope: &Scope, files: &dyn Files) -> Option<String> {
    enforced(scope, files)?.err()
}
