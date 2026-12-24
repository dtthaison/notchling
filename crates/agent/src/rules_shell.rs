use super::{Pattern, Rule, Rules, Target, ANY_CASE};
use crate::sandbox_rules::{Hidden, HiddenRule};
use crate::shell_denied::{touched, Touch, Walked};
use crate::tools::paths;
use ignore::WalkBuilder;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

const ENTRIES_MOST: usize = 20_000;
const PATH_RULES: &[&str] = &["read", "edit", "write"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doubt<'a> {
    Holds(&'a str),
    Unread,
}

enum Held<'a> {
    None,
    Rule(&'a Rule),
    TooMany,
}

fn same(a: Component, b: Component) -> bool {
    let text = |part: Component| part.as_os_str().to_string_lossy().to_lowercase();
    a == b || ANY_CASE && text(a) == text(b)
}

fn below(path: &Path, root: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    for own in root.components() {
        if !same(parts.next()?, own) {
            return None;
        }
    }
    Some(parts.as_path().to_path_buf())
}

fn hidden(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str().to_string_lossy().starts_with('.'))
}

fn starts(rules: &[&Rule], root: &Path, walked: Walked) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if walked.links {
        out.push(root.to_path_buf());
    }
    let real = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let bases = rules.iter().flat_map(|rule| match &rule.pattern {
        Pattern::Path { starts, .. } => &starts[..],
        _ => &[],
    });
    for base in bases {
        for root in [root, &real] {
            match below(base, root) {
                Some(rest) if rest.as_os_str().is_empty() => out.push(root.to_path_buf()),
                Some(rest) if walked.shown && hidden(&rest) => {}
                Some(_) if walked.ignores => out.push(root.to_path_buf()),
                Some(rest) => out.push(root.join(rest)),
                None if below(root, base).is_some() => out.push(root.to_path_buf()),
                None => {}
            }
        }
    }
    out
}

impl Rules {
    fn path_rules(&self) -> impl Iterator<Item = &Rule> {
        self.group.deny.iter().filter(|rule| {
            PATH_RULES.contains(&rule.tool.as_str()) && matches!(rule.pattern, Pattern::Path { .. })
        })
    }

    pub(super) fn path_denies(&self) -> Vec<String> {
        self.path_rules().map(|rule| rule.text.clone()).collect()
    }

    pub(crate) fn hidden(&self) -> Hidden {
        let rules = self.path_rules().filter_map(|rule| match &rule.pattern {
            Pattern::Path { guard, sources, .. } => Some(HiddenRule {
                rule: rule.text.clone(),
                reads: rule.tool == "read",
                starts: sources.clone(),
                matchers: guard.clone(),
            }),
            _ => None,
        });
        Hidden(rules.collect())
    }

    pub(crate) fn enforced(&mut self, whole: bool) {
        self.sealed = whole;
    }

    fn denied(&self, path: &Path, write: bool, resolved: bool) -> Option<&Rule> {
        let tool = if write { "Write" } else { "Read" };
        let target = Target::Path {
            lexical: path.to_path_buf(),
            resolved: resolved.then(|| paths::real(path).ok()).flatten(),
        };
        self.path_rules()
            .find(|rule| rule.matches(tool, &target, &self.folder, false))
    }

    fn holds(&self, root: &Path, write: bool, walked: Walked, left: &mut usize) -> Held<'_> {
        let tool = if write { "Write" } else { "Read" };
        let rules: Vec<&Rule> = self
            .path_rules()
            .filter(|rule| rule.applies_to(tool))
            .collect();
        if rules.is_empty() {
            return Held::None;
        }
        let mut waiting = starts(&rules, root, walked);
        let mut seen = HashSet::new();
        while let Some(start) = waiting.pop() {
            if !seen.insert(start.canonicalize().unwrap_or_else(|_| start.clone())) {
                continue;
            }
            let mut walk = WalkBuilder::new(&start);
            walk.standard_filters(walked.ignores)
                .hidden(walked.shown)
                .follow_links(false)
                .filter_entry(|entry| entry.depth() == 0 || entry.file_name() != ".git");
            if walked.ignores {
                walk.add_custom_ignore_filename(".rgignore");
            }
            for entry in walk.build().filter_map(Result::ok) {
                if *left == 0 {
                    return Held::TooMany;
                }
                *left -= 1;
                let link = walked.links && entry.path_is_symlink();
                if let Some(rule) = self.denied(entry.path(), write, link) {
                    return Held::Rule(rule);
                }
                if link && entry.path().is_dir() {
                    waiting.extend(entry.path().canonicalize().ok());
                }
            }
        }
        Held::None
    }

    pub(super) fn shell(&self, command: &str, sealed: bool) -> Result<Option<Doubt<'_>>, &str> {
        let touched = touched(command, &self.folder, self.home.as_deref());
        let mut left = ENTRIES_MOST;
        let mut holds = None;
        let mut too_many = false;
        let files = touched.found.iter().map(|touch| (touch, sealed));
        let store = touched.history.iter().map(|touch| (touch, false));
        for (touch, walled) in files.chain(store) {
            let (path, write) = match touch {
                Touch::Read(path) | Touch::ReadTree(path, _) | Touch::Printed(path) => {
                    (path, false)
                }
                Touch::Write(path) | Touch::WriteTree(path) => (path, true),
            };
            let printed = matches!(touch, Touch::Printed(_));
            if let Some(rule) = self.denied(path, write, !printed) {
                if !printed {
                    return Err(&rule.text);
                }
                holds = holds.or(Some(rule));
            }
            if holds.is_some() || walled {
                continue;
            }
            let held = match touch {
                Touch::ReadTree(root, walked) => self.holds(root, false, *walked, &mut left),
                Touch::WriteTree(root) => self.holds(root, true, Walked::default(), &mut left),
                _ => Held::None,
            };
            match held {
                Held::Rule(rule) => holds = Some(rule),
                Held::TooMany => too_many = true,
                Held::None => {}
            }
        }
        if touched.store_unknown {
            holds = holds.or_else(|| self.path_rules().find(|rule| rule.applies_to("Read")));
        }
        let unread = (too_many || touched.unread && !sealed).then_some(Doubt::Unread);
        Ok(holds.map(|rule| Doubt::Holds(&rule.text)).or(unread))
    }
}
