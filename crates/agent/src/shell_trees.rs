use crate::auto_shell::name_of;
use crate::git_index::names_in_git;
use crate::shell_confined::Place;
use crate::shell_loose::Step;
use crate::shell_options::{tool, Options};
use crate::shell_paths::{secret_word, GLOBS, READERS};
use crate::tools::paths::taken;
use ignore::overrides::OverrideBuilder;
use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

const ENTRIES_MAX: usize = if cfg!(test) { 200 } else { 20_000 };
const NAMES_ONLY: &[&str] = &[
    "--stat",
    "--shortstat",
    "--numstat",
    "--name-only",
    "--name-status",
    "--summary",
    "--quiet",
    "-s",
    "--no-patch",
];

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Reach {
    Level,
    Tree,
    Shown,
    Hidden,
}

pub(crate) struct Printed<'a> {
    place: &'a Place,
    left: usize,
    secret: Option<PathBuf>,
    tracked: Option<PathBuf>,
    unsure: bool,
}

#[derive(Default)]
pub(crate) struct Wild {
    start: String,
    end: String,
    dots: bool,
}

impl Wild {
    pub fn of(names: &str) -> Wild {
        let part = |text: Option<&str>| text.unwrap_or("").to_lowercase();
        Wild {
            start: part(names.split(GLOBS).next()),
            end: part(names.rsplit(['*', '?', ']']).next()),
            dots: names.split('/').any(|name| name.starts_with('.')),
        }
    }

    pub fn may_name(&self, name: &str) -> bool {
        name.starts_with(&self.start) && name.ends_with(&self.end)
    }
}

struct Search {
    reach: Reach,
    wild: Option<Wild>,
    ends: Vec<String>,
    globs: Vec<String>,
    prints: bool,
    links: bool,
}

impl Search {
    fn walk(&self, root: &Path, dir: &Path) -> WalkBuilder {
        let dots = self.wild.as_ref().is_none_or(|wild| wild.dots);
        let ignores = matches!(self.reach, Reach::Shown | Reach::Hidden);
        let mut walk = WalkBuilder::new(root);
        walk.standard_filters(ignores)
            .hidden(self.reach == Reach::Shown)
            .follow_links(false)
            .filter_entry(move |entry| {
                let name = entry.file_name().to_string_lossy();
                entry.depth() == 0 || name != ".git" && (dots || !name.starts_with('.'))
            });
        if ignores {
            walk.add_custom_ignore_filename(".rgignore");
        }
        if self.reach == Reach::Level {
            walk.max_depth(Some(1));
        }
        let mut only = OverrideBuilder::new(dir);
        let mut known = true;
        for glob in &self.globs {
            known &= only.case_insensitive(!glob.starts_with('!')).is_ok();
            known &= only.add(glob).is_ok();
        }
        if let Some(only) = only.build().ok().filter(|_| known) {
            walk.overrides(only);
        }
        walk
    }

    fn may_name(&self, name: &str, file: bool) -> bool {
        let name = name.to_lowercase();
        let ends = |end: &String| name.ends_with(end.as_str());
        (self.reach != Reach::Level || self.wild.as_ref().is_none_or(|wild| wild.may_name(&name)))
            && (!file || self.ends.is_empty() || self.ends.iter().any(ends))
    }
}

fn values_of<'a>(given: &[(&str, &'a str)], names: &[&str]) -> Vec<&'a str> {
    let named = given.iter().filter(|(name, _)| names.contains(name));
    named.map(|(_, value)| *value).collect()
}

fn included(given: &[(&str, &str)]) -> Vec<String> {
    let chooses = given
        .iter()
        .find(|(name, _)| matches!(*name, "include" | "exclude"));
    if chooses.is_none_or(|(name, _)| *name != "include") {
        return Vec::new();
    }
    let names = values_of(given, &["include"]);
    if names.iter().any(|name| name.contains(['/', '\\'])) {
        return Vec::new();
    }
    names.iter().map(|name| Wild::of(name).end).collect()
}

fn short(args: &[String], letters: &[char]) -> bool {
    args.iter()
        .any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains(letters))
}

fn long(args: &[String], names: &[&str]) -> bool {
    args.iter()
        .any(|arg| names.iter().any(|name| arg.starts_with(name)))
}

pub(crate) fn recursion(name: &str, args: &[String]) -> Option<Reach> {
    let deep = match name {
        "grep" | "egrep" | "fgrep" => {
            short(args, &['r', 'R', 'd']) || long(args, &["--rec", "--deref", "--dir"])
        }
        "diff" => short(args, &['r']) || long(args, &["--rec"]),
        "ag" => true,
        "rg" => {
            let all = short(args, &['u'])
                || long(args, &["--no-ig", "--unre"])
                || std::env::var_os("RIPGREP_CONFIG_PATH").is_some();
            let hidden = short(args, &['.', 't']) || long(args, &["--hid", "--type"]);
            return Some(match (all, hidden) {
                (true, _) => Reach::Tree,
                (false, true) => Reach::Hidden,
                (false, false) => Reach::Shown,
            });
        }
        _ => false,
    };
    deep.then_some(Reach::Tree)
}

pub(crate) fn follows(name: &str, args: &[String]) -> bool {
    match name {
        "rg" => short(args, &['L']) || long(args, &["--fol"]),
        "grep" | "egrep" | "fgrep" => short(args, &['R', 'S', 'O']) || long(args, &["--deref"]),
        _ => true,
    }
}

pub(crate) fn git_prints(args: &[String]) -> bool {
    let sub = args
        .iter()
        .find(|arg| ["diff", "show", "log", "grep", "blame", "stash"].contains(&arg.as_str()));
    let patch = short(args, &['p', 'u', 'U']) || long(args, &["--patch"]);
    let quiet = args.iter().any(|arg| NAMES_ONLY.contains(&arg.as_str()));
    match sub.map(String::as_str) {
        Some("diff" | "show") => !quiet || patch,
        Some("grep") => true,
        Some("log" | "stash") => patch || short(args, &['L', 'c']),
        _ => false,
    }
}

fn may_name_a_folder(dir: &Path, word: &str, wild: usize) -> bool {
    let base = word[..wild].rfind('/').map_or("", |end| &word[..=end]);
    let names = Wild::of(&word[base.len()..]);
    let named = |entry: std::fs::DirEntry| {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        entry.path().is_dir() && names.may_name(&name)
    };
    word[wild..].contains('/')
        || std::fs::read_dir(dir.join(base))
            .is_ok_and(|entries| entries.filter_map(Result::ok).any(named))
}

impl<'a> Printed<'a> {
    pub fn by(steps: &[Step], place: &'a Place) -> Printed<'a> {
        let mut printed = Printed {
            place,
            left: ENTRIES_MAX,
            secret: None,
            tracked: None,
            unsure: false,
        };
        steps.iter().for_each(|step| printed.add(step));
        printed
    }

    pub fn no_secret(&self) -> bool {
        self.secret.is_none() && !self.unsure
    }

    pub fn secret(&self) -> Option<String> {
        let path = self.secret.as_deref().or(self.tracked.as_deref())?;
        let folder = self.place.folder();
        let inside = folder.and_then(|folder| path.strip_prefix(folder).ok());
        Some(inside.unwrap_or(path).display().to_string())
    }

    fn look(&mut self, root: &Path, dir: &Path, search: &Search) {
        for entry in search.walk(root, dir).build().filter_map(Result::ok) {
            if self.left == 0 {
                self.unsure = true;
                return;
            }
            self.left -= 1;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy();
            let link = entry.path_is_symlink();
            let file = !link && !entry.file_type().is_some_and(|kind| kind.is_dir());
            let named = search.may_name(&name, file);
            if entry.depth() == 0 || !named || link && !search.links {
                continue;
            }
            if search.prints && secret_word(&name.to_lowercase()) {
                self.secret.get_or_insert_with(|| path.to_path_buf());
                return;
            }
            self.unsure |= link
                && (search.reach != Reach::Level && path.is_dir()
                    || !self.place.shows(None, &path.to_string_lossy()));
        }
    }

    fn look_git(&mut self, dir: &Path, args: &[String]) {
        let moved = args.iter().position(|arg| arg == "-C");
        let moved = moved.and_then(|at| args.get(at + 1));
        let dir = moved.map_or_else(|| dir.to_path_buf(), |to| taken(&dir.join(to)));
        let names = names_in_git(&dir).unwrap_or_default();
        let secret = names.iter().find(|name| secret_word(&name.to_lowercase()));
        if let Some(name) = secret {
            self.tracked.get_or_insert_with(|| dir.join(name));
        }
    }

    fn compared(
        &mut self,
        args: &[String],
        globs: &[bool],
        options: Option<&Options>,
        dir: Option<&Path>,
    ) -> Vec<PathBuf> {
        let at: Vec<usize> = match options {
            Some(options) => options.paths.clone(),
            None => (0..args.len())
                .filter(|at| !args[*at].starts_with('-'))
                .collect(),
        };
        let Some(dir) = dir else {
            return Vec::new();
        };
        let mut folders = Vec::new();
        for at in at {
            let word = args[at].as_str();
            match word.find(GLOBS).filter(|_| globs[at]) {
                None => folders.extend(Some(taken(&dir.join(word))).filter(|path| path.is_dir())),
                Some(wild) => self.unsure |= may_name_a_folder(dir, word, wild),
            }
        }
        folders
    }

    fn roots(&self, args: &[String], options: Option<&Options>, dir: &Path) -> Vec<PathBuf> {
        let known = options.is_some();
        let words: Vec<&String> = match options {
            Some(Options { paths, .. }) => paths.iter().map(|at| &args[*at]).collect(),
            None => args.iter().filter(|arg| !arg.starts_with('-')).collect(),
        };
        let base = |word: &String| match word.find(GLOBS) {
            Some(at) => word[..at]
                .rfind('/')
                .map_or(".", |end| &word[..=end])
                .to_string(),
            None => word.clone(),
        };
        let unclear = words.iter().any(|word| word.contains('$') || *word == "-");
        let mut roots: Vec<PathBuf> = words
            .iter()
            .map(|word| taken(&dir.join(base(word))))
            .filter(|path| path.is_dir())
            .collect();
        if words.is_empty() || !known || unclear {
            roots.push(dir.to_path_buf());
        }
        roots
    }

    fn add(&mut self, step: &Step) {
        let Some((head, args)) = step.cmd.words.split_first() else {
            return;
        };
        let name = name_of(head);
        let name = name.as_str();
        let git = name == "git";
        let globs: Vec<bool> = (1..=args.len())
            .map(|at| step.cmd.glob.get(at).copied().unwrap_or(false))
            .collect();
        let prints = READERS.contains(&name);
        let wild: Vec<(&str, usize)> = args
            .iter()
            .zip(&globs)
            .filter(|(_, glob)| **glob)
            .filter_map(|(word, _)| word.find(GLOBS).map(|at| (word.as_str(), at)))
            .collect();
        let options = tool(name).and_then(|tool| tool.read(args, &globs));
        let mut deep = match step.many && prints {
            true => Some(Reach::Tree),
            false => recursion(name, args),
        };
        let named_by_shell = name == "rg" && !wild.is_empty();
        if named_by_shell {
            deep = Some(Reach::Tree);
        }
        let mut compared = Vec::new();
        if name == "diff" && deep.is_none() {
            compared = self.compared(args, &globs, options.as_ref(), step.dir.as_deref());
            deep = (!compared.is_empty()).then_some(Reach::Level);
        }
        if let Some(dir) = step.dir.as_deref().filter(|_| git && git_prints(args)) {
            self.look_git(dir, args);
        }
        if wild.is_empty() && deep.is_none() {
            return;
        }
        let Some(dir) = step.dir.as_deref() else {
            self.unsure = true;
            return;
        };
        for (word, at) in wild {
            let base = word[..at].rfind('/').map_or("", |end| &word[..=end]);
            let deeper = word[at..].contains('/') || word[at..].contains("**");
            let below = named_by_shell || deeper;
            let reach = if below { Reach::Tree } else { Reach::Level };
            let search = Search {
                reach,
                wild: Some(Wild::of(&word[base.len()..])),
                ends: Vec::new(),
                globs: Vec::new(),
                prints,
                links: true,
            };
            self.look(&taken(&dir.join(base)), dir, &search);
        }
        let Some(reach) = deep else {
            return;
        };
        let roots = match step.many {
            true => vec![dir.to_path_buf()],
            false if reach == Reach::Level => compared,
            false => self.roots(args, options.as_ref(), dir),
        };
        let given = options.as_ref().map_or(&[][..], |options| &options.given);
        let search = Search {
            reach,
            wild: None,
            ends: match name {
                "grep" | "egrep" | "fgrep" if !step.many => included(given),
                _ => Vec::new(),
            },
            globs: match name {
                "rg" if !step.many && !named_by_shell => values_of(given, &["g", "glob"])
                    .into_iter()
                    .chain(values_of(given, &["iglob"]))
                    .filter(|glob| *glob != "-")
                    .map(str::to_string)
                    .collect(),
                _ => Vec::new(),
            },
            prints: true,
            links: step.many || follows(name, args),
        };
        for root in roots {
            self.look(&root, dir, &search);
        }
    }
}

#[cfg(all(test, unix))]
#[path = "shell_trees_tests.rs"]
mod tests;
