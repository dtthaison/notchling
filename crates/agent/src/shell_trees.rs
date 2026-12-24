use crate::auto_shell::name_of;
use crate::shell_confined::Place;
use crate::shell_loose::Step;
use crate::shell_paths::{secret_word, GLOBS};
use crate::tools::paths::lexical;
use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

const ENTRIES_MAX: usize = if cfg!(test) { 200 } else { 20_000 };
const PRINTS: &[&str] = &[
    "cat", "head", "tail", "cut", "diff", "cmp", "comm", "nl", "column", "od", "hexdump", "sort",
    "uniq", "sed", "awk", "grep", "egrep", "fgrep", "rg", "jq",
];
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
enum Reach {
    Level,
    Tree,
    Shown,
    Tracked,
}

pub(crate) struct Printed<'a> {
    place: &'a Place,
    left: usize,
    secret: Option<PathBuf>,
    unsure: bool,
}

fn short(args: &[String], letters: &[char]) -> bool {
    args.iter()
        .any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains(letters))
}

fn long(args: &[String], names: &[&str]) -> bool {
    args.iter()
        .any(|arg| names.iter().any(|name| arg.starts_with(name)))
}

fn recursion(name: &str, args: &[String]) -> Option<Reach> {
    let deep = match name {
        "grep" | "egrep" | "fgrep" => {
            short(args, &['r', 'R', 'd']) || long(args, &["--recursive", "--dereference", "--dir"])
        }
        "diff" => short(args, &['r']) || long(args, &["--recursive"]),
        "rg" => {
            let all = short(args, &['u', '.']) || long(args, &["--hidden", "--no-ig", "--unre"]);
            return Some(if all { Reach::Tree } else { Reach::Shown });
        }
        _ => false,
    };
    deep.then_some(Reach::Tree)
}

fn git_prints(args: &[String]) -> bool {
    let sub = args
        .iter()
        .find(|arg| ["diff", "show", "log", "grep", "blame", "stash"].contains(&arg.as_str()));
    let quiet = args.iter().any(|arg| NAMES_ONLY.contains(&arg.as_str()));
    match sub.map(String::as_str) {
        Some("diff" | "show") => !quiet,
        Some("grep") => true,
        Some("log") => short(args, &['p', 'u', 'L', 'G', 'S', 'c']) || long(args, &["--patch"]),
        _ => false,
    }
}

impl<'a> Printed<'a> {
    pub fn by(steps: &[Step], place: &'a Place) -> Printed<'a> {
        let mut printed = Printed {
            place,
            left: ENTRIES_MAX,
            secret: None,
            unsure: false,
        };
        steps.iter().for_each(|step| printed.add(step));
        printed
    }

    pub fn no_secret(&self) -> bool {
        self.secret.is_none() && !self.unsure
    }

    pub fn secret(&self) -> Option<String> {
        let path = self.secret.as_deref()?;
        let folder = self.place.folder();
        let inside = folder.and_then(|folder| path.strip_prefix(folder).ok());
        Some(inside.unwrap_or(path).display().to_string())
    }

    fn look(&mut self, root: &Path, reach: Reach) {
        let mut walk = WalkBuilder::new(root);
        walk.standard_filters(matches!(reach, Reach::Shown | Reach::Tracked))
            .hidden(reach == Reach::Shown)
            .require_git(false)
            .follow_links(false)
            .filter_entry(|entry| entry.file_name() != ".git");
        if reach == Reach::Level {
            walk.max_depth(Some(1));
        }
        for entry in walk.build().filter_map(Result::ok) {
            if self.left == 0 {
                self.unsure = true;
                return;
            }
            self.left -= 1;
            let path = entry.path();
            if entry.depth() > 0 && secret_word(&entry.file_name().to_string_lossy()) {
                self.secret.get_or_insert_with(|| path.to_path_buf());
                return;
            }
            self.unsure |= reach != Reach::Tracked
                && entry.path_is_symlink()
                && !self.place.holds(None, &path.to_string_lossy());
        }
    }

    fn add(&mut self, step: &Step) {
        let Some((head, args)) = step.cmd.words.split_first() else {
            return;
        };
        let name = name_of(head);
        let name = name.as_str();
        let git = name == "git" && git_prints(args);
        if !git && !PRINTS.contains(&name) {
            return;
        }
        let globs = step.cmd.glob.iter().skip(1).copied();
        let wild: Vec<(&str, usize)> = args
            .iter()
            .zip(globs.chain(std::iter::repeat(false)))
            .filter(|(_, glob)| *glob && !git)
            .filter_map(|(word, _)| word.find(GLOBS).map(|at| (word.as_str(), at)))
            .collect();
        let deep = match (git, step.many) {
            (true, _) => Some(Reach::Tracked),
            (_, true) => Some(Reach::Tree),
            _ => recursion(name, args),
        };
        if wild.is_empty() && deep.is_none() {
            return;
        }
        let Some(dir) = step.dir.as_deref() else {
            self.unsure = true;
            return;
        };
        for (word, at) in wild {
            let base = word[..at].rfind('/').map_or("", |end| &word[..=end]);
            let below = word[at..].contains('/') || word[at..].contains("**");
            let reach = if below { Reach::Tree } else { Reach::Level };
            self.look(&lexical(&dir.join(base)), reach);
        }
        let Some(reach) = deep else {
            return;
        };
        let mut folders: Vec<PathBuf> = args
            .iter()
            .filter(|arg| !git && !step.many && !arg.starts_with('-'))
            .map(|word| lexical(&dir.join(word)))
            .filter(|path| path.is_dir())
            .collect();
        if folders.is_empty() {
            folders.push(dir.to_path_buf());
        }
        for folder in folders {
            self.look(&folder, reach);
        }
    }
}

#[cfg(all(test, unix))]
#[path = "shell_trees_tests.rs"]
mod tests;
