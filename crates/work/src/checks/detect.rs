pub use super::build_files::uncommented;
use super::build_files::{is_build_file, test_declaration};
use super::catalogue::{ItemDef, Rule, Src, C_BUILD};
use super::files::{Files, MAX_READ};
use super::model::{Evidence, ItemState, Stack, EVIDENCE_TEXT_MAX};
use super::packages::{base, Package};

pub const MAX_READS_PER_RULE: usize = 4000;
const FEATURES_PATTERN: &str = "/.notchling/features.json";

pub struct Scope<'a> {
    pub entries: Vec<(&'a str, String)>,
    pub ci: &'a [String],
    pub stack: Option<Stack>,
    pub marker: Option<&'a str>,
}

pub fn wildcard(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == b'*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn matches(patterns: &str, rel: &str) -> bool {
    patterns.split('|').any(|pattern| {
        if pattern.contains('/') {
            wildcard(pattern, &format!("/{rel}"))
        } else {
            wildcard(pattern, base(rel))
        }
    })
}

pub fn is_ci(path: &str) -> bool {
    matches(
        "/.github/workflows/*.yml|/.github/workflows/*.yaml|/.gitlab-ci.yml|/.circleci/config.yml|/bitbucket-pipelines.yml|/azure-pipelines.yml|/.buildkite/*.yml",
        path,
    )
}

fn looks_like_test(path: &str) -> bool {
    path.to_ascii_lowercase().contains("test")
}

pub fn clip(line: &str) -> String {
    let line = line.trim();
    if line.chars().count() <= EVIDENCE_TEXT_MAX {
        return line.to_string();
    }
    line.chars().take(EVIDENCE_TEXT_MAX).collect()
}

fn find_text<'p>(
    candidates: impl Iterator<Item = &'p str>,
    needles: &[&str],
    files: &dyn Files,
) -> Option<Evidence> {
    find_line(candidates, files, |line| {
        needles.iter().any(|n| line.contains(n))
    })
}

pub fn commands(text: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for (i, line) in text.lines().enumerate() {
        let code = uncommented(line, "#").trim_end();
        let (part, more) = match code.strip_suffix('\\') {
            Some(head) => (head, true),
            None => (code, false),
        };
        let (start, mut joined) = open.take().unwrap_or((i, String::new()));
        joined.push(' ');
        joined.push_str(part);
        if more {
            open = Some((start, joined));
        } else {
            out.push((start, joined));
        }
    }
    out.extend(open);
    out
}

fn find_command<'p>(
    candidates: impl Iterator<Item = &'p str>,
    needles: &[&str],
    files: &dyn Files,
) -> Option<Evidence> {
    for path in candidates.take(MAX_READS_PER_RULE) {
        let Some(text) = files.read(path, MAX_READ) else {
            continue;
        };
        let lines: Vec<&str> = text.lines().collect();
        for (start, command) in commands(&text) {
            if needles.iter().all(|n| command.contains(n)) {
                return Some(Evidence {
                    file: path.to_string(),
                    line: Some(start as u32 + 1),
                    text: Some(clip(lines.get(start).copied().unwrap_or(""))),
                });
            }
        }
    }
    None
}

fn find_line<'p>(
    candidates: impl Iterator<Item = &'p str>,
    files: &dyn Files,
    wanted: impl Fn(&str) -> bool,
) -> Option<Evidence> {
    for path in candidates.take(MAX_READS_PER_RULE) {
        let Some(text) = files.read(path, MAX_READ) else {
            continue;
        };
        for (i, line) in text.lines().enumerate() {
            if wanted(line) {
                return Some(Evidence {
                    file: path.to_string(),
                    line: Some(i as u32 + 1),
                    text: Some(clip(line)),
                });
            }
        }
    }
    None
}

fn hit(rule: &Rule, scope: &Scope, files: &dyn Files) -> Option<Evidence> {
    let wanted = |(path, rel): &&(&str, String)| {
        !(rule.skip_tests && looks_like_test(path)) && !rel.is_empty()
    };
    match rule.src {
        Src::Path(patterns) => scope
            .entries
            .iter()
            .filter(wanted)
            .find(|(_, rel)| matches(patterns, rel))
            .map(|(path, _)| Evidence {
                file: path.to_string(),
                line: None,
                text: None,
            }),
        Src::Text(patterns, needles) => find_text(
            scope
                .entries
                .iter()
                .filter(wanted)
                .filter(|(_, rel)| matches(patterns, rel))
                .map(|(path, _)| *path),
            needles,
            files,
        ),
        Src::Ci(needles) => find_text(scope.ci.iter().map(String::as_str), needles, files),
        Src::CiLine(needles) => find_command(scope.ci.iter().map(String::as_str), needles, files),
        Src::Header(patterns, needles) => scope
            .entries
            .iter()
            .filter(wanted)
            .filter(|(_, rel)| matches(patterns, rel))
            .take(MAX_READS_PER_RULE)
            .find_map(|(path, _)| {
                let text = files.read(path, MAX_READ)?;
                let first = text.lines().find(|l| !l.trim().is_empty())?;
                let bare: String = first.chars().filter(|c| !c.is_whitespace()).collect();
                needles
                    .iter()
                    .any(|n| bare.starts_with(n))
                    .then(|| Evidence {
                        file: path.to_string(),
                        line: Some(1),
                        text: Some(clip(first)),
                    })
            }),
        Src::Code(patterns, marker, needles) => find_line(
            scope
                .entries
                .iter()
                .filter(wanted)
                .filter(|(_, rel)| matches(patterns, rel))
                .map(|(path, _)| *path),
            files,
            |line| {
                let code = uncommented(line, marker);
                needles.iter().any(|n| code.contains(n))
            },
        ),
        Src::Features => scope
            .entries
            .iter()
            .filter(wanted)
            .find(|(_, rel)| matches(FEATURES_PATTERN, rel))
            .and_then(|(path, _)| {
                let text = files.read(path, MAX_READ)?;
                super::features::parse(text.as_bytes()).ok()?;
                Some(Evidence {
                    file: path.to_string(),
                    line: None,
                    text: None,
                })
            }),
        Src::TestTarget => scope
            .entries
            .iter()
            .filter(wanted)
            .filter(|(_, rel)| is_build_file(base(rel)) || rel.ends_with(".cmake"))
            .take(MAX_READS_PER_RULE)
            .find_map(|(path, rel)| {
                let text = files.read(path, MAX_READ)?;
                let line = test_declaration(base(rel), &text)?;
                Some(Evidence {
                    file: path.to_string(),
                    line: Some(line),
                    text: text.lines().nth(line as usize - 1).map(clip),
                })
            }),
        Src::Locked(_, locks) => scope
            .entries
            .iter()
            .filter(wanted)
            .find(|(_, rel)| matches(locks, rel))
            .map(|(path, _)| Evidence {
                file: path.to_string(),
                line: None,
                text: None,
            }),
        Src::Language => scope.marker.map(|m| Evidence {
            file: m.to_string(),
            line: None,
            text: None,
        }),
        Src::Later => None,
    }
}

pub fn applies(def: &ItemDef, stack: Option<Stack>) -> bool {
    def.rules.iter().any(|r| match r.src {
        Src::Later => false,
        _ => r.stack.is_none() || r.stack == stack,
    })
}

fn nothing_to_lock(def: &ItemDef, scope: &Scope) -> bool {
    def.rules.iter().any(|rule| match rule.src {
        Src::Locked(manifests, _) if rule.stack == scope.stack => {
            !scope.entries.iter().any(|(_, rel)| matches(manifests, rel))
        }
        _ => false,
    })
}

pub fn evaluate(def: &ItemDef, scope: &Scope, files: &dyn Files) -> (ItemState, Vec<Evidence>) {
    if !applies(def, scope.stack) || nothing_to_lock(def, scope) {
        return (ItemState::NotApplicable, Vec::new());
    }
    let mut partial: Option<Evidence> = None;
    for rule in def.rules {
        if !(rule.stack.is_none() || rule.stack == scope.stack) {
            continue;
        }
        if !rule.full && partial.is_some() {
            continue;
        }
        let Some(found) = hit(rule, scope, files) else {
            continue;
        };
        if rule.full {
            return (ItemState::Present, vec![found]);
        }
        partial = Some(found);
    }
    match partial {
        Some(found) => (ItemState::Partial, vec![found]),
        None => (ItemState::Missing, Vec::new()),
    }
}

pub fn package_scope<'a>(
    package: &'a Package,
    paths: &'a [String],
    dirs: &[&str],
    c_dirs: &[&str],
    ci: &'a [String],
) -> Scope<'a> {
    let dir = package.dir.as_str();
    let c = package.stack == Stack::C;
    let mut entries = Vec::new();
    for path in paths {
        if c && super::packages::vendored(path) {
            continue;
        }
        let owned = super::packages::owner(path, dirs) == Some(dir);
        if owned {
            let rel = if dir.is_empty() {
                path.clone()
            } else {
                path[dir.len() + 1..].to_string()
            };
            entries.push((path.as_str(), rel));
            continue;
        }
        let mut folder = super::packages::parent(path);
        while super::packages::base(folder).starts_with('.') {
            folder = super::packages::parent(folder);
        }
        let ancestor = folder.is_empty() || super::packages::under(dir, folder);
        if c && matches(C_BUILD, path) && !c_dirs.contains(&folder) {
            continue;
        }
        if ancestor || path.starts_with(".github/") {
            entries.push((path.as_str(), path.clone()));
        }
    }
    Scope {
        entries,
        ci,
        stack: Some(package.stack),
        marker: Some(package.marker.as_str()),
    }
}

pub fn repo_scope<'a>(paths: &'a [String], ci: &'a [String]) -> Scope<'a> {
    Scope {
        entries: paths.iter().map(|p| (p.as_str(), p.clone())).collect(),
        ci,
        stack: None,
        marker: None,
    }
}
