use crate::git_index::{git_dir, holds_repos, names_in_git};
use crate::shell_options::{Options, Tool};
use crate::shell_paths::secret_word;
use crate::shell_reads::Words;
use crate::tools::paths::{lexical, walked};
use std::path::{Path, PathBuf};

const WALKS: &str = "oneline graph decorate? no-decorate all branches? tags? remotes? max-count~ skip~ since~ after~ until~ before~ author~ committer~ grep~ all-match invert-grep regexp-ignore-case extended-regexp fixed-strings perl-regexp merges no-merges min-parents~ max-parents~ first-parent format~ pretty? date~ abbrev-commit no-abbrev-commit abbrev? reverse topo-order date-order author-date-order follow diff-filter~ cherry-pick cherry-mark cherry left-right left-only right-only boundary simplify-by-decoration relative-date parents children reflog walk-reflogs stat? shortstat numstat name-only name-status summary compact-summary no-patch color? no-color find-renames? no-renames";
const COMPARES: &str = "cached staged merge-base exit-code quiet relative? diff-filter~ stat? shortstat numstat name-only name-status summary compact-summary color? no-color find-renames? no-renames unified~ word-diff? minimal patience histogram diff-algorithm~ function-context ignore-all-space ignore-space-change ignore-space-at-eol ignore-blank-lines ignore-cr-at-eol no-ext-diff patch text";
const PICKS: &str = "list merged? no-merged? contains? no-contains? points-at~ sort~ format~ ignore-case column? no-column color? no-color";
const NAMES_ONLY: &[&str] = &[
    "stat",
    "shortstat",
    "numstat",
    "name-only",
    "name-status",
    "summary",
    "compact-summary",
    "no-patch",
    "quiet",
];
const LISTS: &[&str] = &[
    "list",
    "merged",
    "no-merged",
    "contains",
    "no-contains",
    "points-at",
];

const NAMES: &[Tool] = &[
    Tool::new(
        "status",
        "sbzunoalrm",
        "",
        "",
        "short branch show-stash porcelain? long untracked-files? ignored? ignore-submodules? ahead-behind no-ahead-behind renames no-renames column? no-column",
    ),
    Tool::new("log", "#ziEFPgs", "", "nSG", WALKS),
    Tool::new("reflog", "#zs", "", "n", WALKS),
    Tool::new(
        "ls-files",
        "cdmostukvzfi",
        "",
        "x",
        "cached deleted modified others ignored stage unmerged killed directory no-empty-directory exclude~ exclude-standard error-unmatch full-name abbrev? deduplicate eol format~",
    ),
    Tool::new(
        "ls-tree",
        "drtlz",
        "",
        "",
        "name-only name-status full-name full-tree long abbrev? object-only format~",
    ),
    Tool::new(
        "rev-parse",
        "q",
        "",
        "",
        "git-dir absolute-git-dir git-common-dir show-toplevel show-prefix show-cdup show-superproject-working-tree is-inside-work-tree is-inside-git-dir is-bare-repository is-shallow-repository abbrev-ref? short? verify quiet symbolic symbolic-full-name all branches? tags? remotes?",
    ),
    Tool::new(
        "rev-list",
        "#",
        "",
        "n",
        "count objects not left-right left-only right-only cherry-pick cherry-mark all branches? tags? remotes? max-count~ skip~ since~ after~ until~ before~ author~ committer~ grep~ merges no-merges min-parents~ max-parents~ first-parent reverse oneline abbrev-commit parents children topo-order date-order boundary ancestry-path?",
    ),
    Tool::new(
        "merge-base",
        "a",
        "",
        "",
        "all is-ancestor fork-point octopus independent",
    ),
    Tool::new(
        "describe",
        "",
        "",
        "",
        "tags all always dirty? broken? long abbrev? exact-match match~ exclude~ candidates~ contains first-parent",
    ),
    Tool::new(
        "shortlog",
        "sne#",
        "",
        "",
        "summary numbered email since~ after~ until~ before~ no-merges merges all group~",
    ),
    Tool::new("check-ignore", "vnq", "", "", "verbose non-matching quiet no-index"),
    Tool::new("for-each-ref", "", "", "", "count~ sort~ format~ points-at~ merged? no-merged? contains? no-contains? ignore-case"),
    Tool::new("branch", "arv", "", "", PICKS_OF_BRANCH),
    Tool::new("tag", "l", "", "", PICKS),
    Tool::new("remote", "v", "", "", "verbose"),
    Tool::new("stash", "#", "", "n", "oneline format~ pretty? date~ max-count~"),
    Tool::new("worktree", "vz", "", "", "porcelain verbose"),
];
const PICKS_OF_BRANCH: &str = "all remotes verbose show-current abbrev? no-abbrev list merged? no-merged? contains? no-contains? points-at~ sort~ format~ ignore-case column? no-column color? no-color";
const DIFF: Tool = Tool::new("diff", "RwbWzuap", "", "U", COMPARES);
const SHOW: Tool = Tool::new("show", "s", "", "", WALKS);
const BLAME: Tool = Tool::new(
    "blame",
    "wMCsltfneb",
    "",
    "L",
    "date~ porcelain line-porcelain show-name show-number show-email root",
);

struct Repo {
    root: PathBuf,
    whole: bool,
}

fn own_store(root: &Path) -> bool {
    let Some(store) = git_dir(root) else {
        return false;
    };
    if store.join("commondir").symlink_metadata().is_err() {
        return true;
    }
    let worktree = || {
        let store = store.canonicalize().ok()?;
        let list = store.parent().filter(|list| list.ends_with("worktrees"))?;
        let main = list.parent().filter(|main| main.ends_with(".git"))?;
        let common = std::fs::read_to_string(store.join("commondir")).ok()?;
        let common = store.join(common.trim_end_matches(['\n', '\r']));
        let common = common.canonicalize().ok()?;
        (common == main && main.join("commondir").symlink_metadata().is_err()).then_some(())
    };
    root.join(".git").is_file() && worktree().is_some()
}

fn own_repo(at: &Path, folder: &Path) -> Option<Repo> {
    let (at, folder) = (at.canonicalize().ok()?, folder.canonicalize().ok()?);
    let holds_history = |dir: &Path| {
        let has = |name: &&str| dir.join(name).symlink_metadata().is_ok();
        ["HEAD", "objects", "refs"].iter().all(has)
    };
    for dir in at.ancestors() {
        if dir.join("HEAD").symlink_metadata().is_ok() {
            return None;
        }
        let git = dir.join(".git");
        if git.symlink_metadata().is_ok() {
            let whole = dir == folder;
            let works = (git.is_file() || holds_history(&git)) && own_store(dir);
            let root = dir.to_path_buf();
            return (works && (whole || folder.starts_with(dir))).then_some(Repo { root, whole });
        }
    }
    None
}

fn blob_named(word: &str) -> Option<&str> {
    let (rev, path) = word.split_once(':')?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./-~^@".contains(c);
    (!rev.is_empty() && rev.chars().all(plain) && !path.contains(':')).then_some(path)
}

fn may_be_an_object(word: &str) -> bool {
    let hex = |rev: &str| {
        let rev = rev.trim_start_matches(['.', '^']);
        let name = rev.split(['^', '~', '@', '.']).next().unwrap_or("");
        name.len() >= 4 && name.chars().all(|c| c.is_ascii_hexdigit())
    };
    word.contains(':') || word.split("..").any(hex)
}

struct Git<'a> {
    words: Words<'a>,
    options: Options<'a>,
    repo: Repo,
}

impl Git<'_> {
    fn path(&self, at: usize) -> &str {
        &self.words.args[at]
    }

    fn split(&self) -> (Vec<usize>, Vec<usize>) {
        let end = self.options.ended.unwrap_or(usize::MAX);
        self.options.paths.iter().partition(|at| **at < end)
    }

    fn real(&self, at: usize) -> Option<PathBuf> {
        let shown = !self.words.glob(at) && self.words.operand(at);
        let path = self.words.at(self.path(at)).filter(|_| shown)?;
        let real = path.canonicalize().ok()?;
        (real == lexical(&path)).then_some(real)
    }

    fn tracked(&self) -> Option<Vec<PathBuf>> {
        let names = self.words.dir.and_then(names_in_git)?;
        Some(names.iter().map(|name| self.repo.root.join(name)).collect())
    }

    fn is_file(&self, at: usize) -> bool {
        let file = self.words.at(self.path(at));
        let file = file.is_some_and(|path| path.symlink_metadata().is_ok_and(|m| m.is_file()));
        let real = self.real(at).filter(|_| file);
        real.is_some_and(|real| self.tracked().is_some_and(|all| all.contains(&real)))
    }

    fn no_glob(&self) -> bool {
        self.options.paths.iter().all(|at| !self.words.glob(*at))
    }

    fn only_names(&self) -> bool {
        self.options.has("s", NAMES_ONLY)
            && !self.options.has(
                "puUWa",
                &["patch", "unified", "word-diff", "function-context", "text"],
            )
    }

    fn only_these_files(&self) -> bool {
        let (words, files) = self.split();
        !files.is_empty()
            && files.iter().all(|at| self.is_file(*at))
            && !words.iter().any(|at| may_be_an_object(self.path(*at)))
    }

    fn no_secret_in(&self, places: &[PathBuf]) -> bool {
        let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
        let places: Vec<PathBuf> = places.iter().map(|place| lower(place)).collect();
        let secret = |path: &PathBuf| {
            let path = lower(path);
            secret_word(&path.to_string_lossy()) && places.iter().any(|to| path.starts_with(to))
        };
        self.tracked().is_some_and(|all| !all.iter().any(secret))
    }

    fn diff(&self) -> bool {
        if self.only_names() {
            return self.no_glob();
        }
        if self.only_these_files() {
            return true;
        }
        let staged = self.options.has("", &["cached", "staged", "merge-base"]);
        let places: Option<Vec<PathBuf>> =
            self.options.paths.iter().map(|at| self.real(*at)).collect();
        let places = match places {
            Some(all) if all.is_empty() && self.repo.whole => vec![self.repo.root.clone()],
            Some(all) if !all.is_empty() => all,
            _ => return false,
        };
        !staged && self.no_secret_in(&places)
    }

    fn show(&self) -> bool {
        let (words, files) = self.split();
        let words: Vec<&str> = words.iter().map(|at| self.path(*at)).collect();
        let blobs: Option<Vec<&str>> = words.iter().map(|word| blob_named(word)).collect();
        if let Some(blobs) = blobs.filter(|blobs| !blobs.is_empty()) {
            let shown = |path: &&str| !secret_word(&path.to_lowercase()) && !path.contains("..");
            return self.repo.whole && files.is_empty() && blobs.iter().all(shown);
        }
        self.no_glob()
            && !words.iter().any(|word| may_be_an_object(word))
            && (self.only_names() || self.only_these_files())
    }

    fn blame(&self) -> bool {
        let files = self.options.paths.iter().filter(|at| self.is_file(**at));
        self.no_glob() && files.count() == 1 && self.options.paths.len() <= 2
    }

    fn names(&self, sub: &str) -> bool {
        let words = self.options.paths.len();
        let first = self.options.paths.first().map(|at| self.path(*at));
        let starts = |word: &str| self.words.args.first().is_some_and(|first| first == word);
        let known = match sub {
            "branch" | "tag" => words == 0 || self.options.has("l", LISTS),
            "remote" => words == 0 || words == 2 && first == Some("get-url"),
            "stash" | "worktree" => words == 1 && starts("list"),
            "reflog" => words == 0 || first == Some("show"),
            _ => true,
        };
        known && self.no_glob()
    }
}

pub(crate) fn git_looks(words: Words) -> bool {
    let mut at = 0;
    let mut moved = None;
    loop {
        match words.args.get(at).map(String::as_str) {
            Some("--no-pager" | "-P") => at += 1,
            Some("-C") if moved.is_none() => {
                let to = at + 1;
                if words.args.get(to).is_none() || words.glob(to) || !words.operand(to) {
                    return false;
                }
                moved = Some(words.args[to].as_str());
                at += 2;
            }
            Some(word) if !word.starts_with('-') => break,
            _ => return false,
        }
    }
    let runs_gpg = |arg: &String| arg.contains("%G") || arg.contains("signature");
    let dir = words.at(moved.unwrap_or(".")).and_then(|dir| walked(&dir));
    let (Some(dir), Some(folder)) = (dir, words.place.folder()) else {
        return false;
    };
    if words.args.iter().any(runs_gpg) {
        return false;
    }
    let Some(repo) = own_repo(&dir, folder) else {
        return false;
    };
    let sub = words.args[at].as_str();
    if matches!(sub, "status" | "diff" | "describe") && holds_repos(&dir) {
        return false;
    }
    let inner = Words {
        dir: Some(&dir),
        args: &words.args[at + 1..],
        globs: words.globs.get(at + 1..).unwrap_or(&[]),
        place: words.place,
    };
    let tool = match sub {
        "diff" => &DIFF,
        "show" => &SHOW,
        "blame" => &BLAME,
        _ => match NAMES.iter().find(|tool| tool.is(sub)) {
            Some(tool) => tool,
            None => return false,
        },
    };
    let Some(options) = tool.read(inner.args, inner.globs) else {
        return false;
    };
    let git = Git {
        words: inner,
        options,
        repo,
    };
    match sub {
        "diff" => git.diff(),
        "show" => git.show(),
        "blame" => git.blame(),
        _ => git.names(sub),
    }
}

#[cfg(all(test, unix))]
#[path = "shell_git_tests.rs"]
mod tests;
