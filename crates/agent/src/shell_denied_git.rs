use super::{Finder, Touch, Walked};
use crate::git_index::names_in_git;
use crate::shell_paths::option_values;
use crate::shell_trees::git_prints;
use std::path::{Path, PathBuf};

const GIT_NAMES: &[&str] = &[
    "status",
    "log",
    "show",
    "diff",
    "branch",
    "rev-parse",
    "rev-list",
    "ls-files",
    "ls-tree",
    "remote",
    "tag",
    "describe",
    "merge-base",
    "shortlog",
    "check-ignore",
    "for-each-ref",
    "reflog",
    "show-ref",
    "symbolic-ref",
    "name-rev",
    "count-objects",
    "commit",
    "init",
    "version",
    "help",
];
const GIT_CHANGES: &[&str] = &[
    "checkout",
    "switch",
    "restore",
    "reset",
    "revert",
    "merge",
    "rebase",
    "cherry-pick",
    "clean",
    "rm",
    "mv",
    "stash",
];
const PRINTS: &[&str] = &["diff", "show", "log", "grep", "blame", "annotate", "stash"];
const GIT_QUIET: &[&str] = &[
    "config",
    "fetch",
    "fsck",
    "gc",
    "ls-remote",
    "maintenance",
    "prune",
    "pull",
    "push",
];
const PATCHES: &[&str] = &[
    "--binary",
    "--cc",
    "--color-words",
    "--dd",
    "--diff-merges",
    "--patch",
    "--remerge-diff",
    "--unified",
    "--word-diff",
];
const GREP_VALUES: &[&str] = &["-A", "-B", "-C", "--max-depth", "--threads"];

fn blob(word: &str) -> Option<&str> {
    match word.strip_prefix(':') {
        Some(staged) => Some(
            staged
                .split_once(':')
                .filter(|(stage, _)| matches!(*stage, "0" | "1" | "2" | "3"))
                .map_or(staged, |(_, path)| path),
        ),
        None => word.split_once(':').map(|(_, path)| path),
    }
}

fn shows_content(sub: &str, rest: &[String]) -> bool {
    let (letters, words): (&str, &[&str]) = match sub {
        "diff" | "show" => ("", PATCHES),
        "log" | "reflog" => ("pucLU", PATCHES),
        "checkout" | "reset" | "restore" | "stash" => ("p", PATCHES),
        "commit" => ("pv", &["--patch", "--verbose"]),
        "status" => ("v", &["--verbose"]),
        _ => return false,
    };
    rest.iter()
        .take_while(|word| *word != "--")
        .any(|word| match word.strip_prefix('-') {
            Some(long) if long.starts_with('-') => {
                words.iter().any(|known| word.starts_with(known))
            }
            Some(short) => short.contains(|c| letters.contains(c)),
            None => false,
        })
}

fn top(dir: &Path) -> PathBuf {
    dir.ancestors()
        .find(|above| above.join(".git").exists())
        .unwrap_or(dir)
        .to_path_buf()
}

impl Finder<'_> {
    pub(super) fn git(&mut self, dir: Option<&Path>, args: &[String], globs: &[bool]) {
        let Some(mut dir) = dir.map(Path::to_path_buf) else {
            self.unread();
            return;
        };
        if self.elsewhere {
            self.stored(&dir);
        }
        let mut at = 0;
        loop {
            match args.get(at).map(String::as_str) {
                Some("--no-pager" | "-P") => at += 1,
                Some("-C") => {
                    let to = args.get(at + 1).map(String::as_str).unwrap_or("");
                    let Some(to) = self.paths(Some(&dir), to, false).pop() else {
                        self.unread();
                        return;
                    };
                    dir = to;
                    at += 2;
                }
                Some("-c") if args.len() > at + 1 => {
                    self.unread();
                    at += 2;
                }
                Some("--version" | "--help") => return,
                Some(word) if word.starts_with('-') => {
                    self.unread();
                    self.stored(&dir);
                    return;
                }
                _ => break,
            }
        }
        let Some(sub) = args.get(at).map(String::as_str) else {
            return;
        };
        let rest = &args[at + 1..];
        let globs = globs.get(at + 1..).unwrap_or(&[]);
        let first = rest.first().map(String::as_str);
        let lists = matches!(sub, "stash" | "worktree") && first == Some("list");
        let blobs = sub == "show"
            && rest
                .iter()
                .any(|word| !word.starts_with('-') && word.contains(':'));
        let prints = matches!(sub, "blame" | "annotate") || blobs || git_prints(args);
        match sub {
            _ if lists && !prints => {}
            _ if PRINTS.contains(&sub) && prints => self.git_shows(&dir, sub, rest, globs),
            "add" | "stage" => {
                self.staged = true;
                for (at, word) in rest.iter().enumerate() {
                    if !word.starts_with('-') && !dir.join(word).is_dir() {
                        self.reads(Some(&dir), word, globs.get(at) == Some(&true));
                    }
                }
            }
            _ if GIT_NAMES.contains(&sub) => {
                self.git_takes(&dir, rest);
                if shows_content(sub, rest) {
                    self.stored(&dir);
                }
            }
            _ if GIT_CHANGES.contains(&sub) => {
                if shows_content(sub, rest) {
                    self.stored(&dir);
                }
                self.git_changes(&dir, sub, rest, globs);
            }
            _ => {
                self.unknown(Some(&dir), "git", rest, globs);
                let root = top(&dir);
                for path in rest.iter().filter_map(|word| blob(word)) {
                    self.reads(Some(&root), path, false);
                    self.reads(Some(&dir), path, false);
                }
                if !GIT_QUIET.contains(&sub) {
                    self.stored(&dir);
                }
            }
        }
    }

    fn stored(&mut self, dir: &Path) {
        let root = top(dir);
        match names_in_git(dir).filter(|_| !self.staged) {
            Some(names) => {
                let printed = names.iter().map(|name| Touch::Printed(root.join(name)));
                self.out.history.extend(printed);
            }
            None => {
                let walked = Walked::default();
                self.out.history.push(Touch::ReadTree(root, walked));
            }
        }
    }

    fn git_takes(&mut self, dir: &Path, rest: &[String]) {
        if rest
            .iter()
            .any(|word| word.starts_with("--pathspec-from-file"))
        {
            self.unread();
        }
        let files = option_values(rest, &['F', 't'], &["--file", "--template"]);
        for file in files {
            if dir.join(&file).is_file() {
                self.reads(Some(dir), &file, false);
            }
        }
    }

    fn git_shows(&mut self, dir: &Path, sub: &str, rest: &[String], globs: &[bool]) {
        let from = self.out.found.len();
        let on_disk = sub == "grep"
            && rest
                .iter()
                .any(|word| word == "--no-index" || word == "--untracked");
        let mut pattern_due = sub == "grep"
            && !rest
                .iter()
                .any(|word| word.starts_with("-e") || word.starts_with("-f"));
        let root = top(dir);
        let ended = rest.iter().position(|word| word == "--");
        let mut named = false;
        let mut value = false;
        for (at, word) in rest.iter().enumerate() {
            let after = ended.is_some_and(|end| at > end);
            if std::mem::replace(&mut value, GREP_VALUES.contains(&word.as_str())) {
                continue;
            }
            if word == "--" || word.starts_with('-') && !after {
                continue;
            }
            if !after && std::mem::take(&mut pattern_due) {
                continue;
            }
            if let Some(path) = blob(word).filter(|_| !after) {
                named = true;
                self.reads(Some(&root), path, false);
                self.reads(Some(dir), path, false);
            } else if after || dir.join(word).exists() {
                named = true;
                let walked = Some(Walked::default());
                self.reads_whole(Some(dir), word, globs.get(at) == Some(&true), walked);
            }
        }
        if on_disk {
            if !named {
                let walked = Walked::default();
                self.out.found.push(Touch::ReadTree(root, walked));
            }
            return;
        }
        let shown = self.out.found.split_off(from);
        self.out.history.extend(shown);
        if !named {
            self.stored(dir);
        }
    }

    fn git_changes(&mut self, dir: &Path, sub: &str, rest: &[String], globs: &[bool]) {
        self.staged = true;
        if sub == "mv" {
            self.targets(Some(dir), "mv", rest);
            self.copies(Some(dir), "mv", rest, globs);
            return;
        }
        let ended = rest.iter().position(|word| word == "--");
        let mut named = false;
        for (at, word) in rest.iter().enumerate() {
            let after = ended.is_some_and(|end| at > end);
            if word == "--" || word.starts_with('-') && !after {
                continue;
            }
            if !after && !dir.join(word).exists() {
                continue;
            }
            named = true;
            let glob = globs.get(at) == Some(&true);
            self.changes_whole(Some(dir), word, glob, true);
        }
        if !named {
            self.out.found.push(Touch::WriteTree(top(dir)));
        }
    }
}
