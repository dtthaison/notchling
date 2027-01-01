use super::{delete_branch, next_blob, AddError, Adding, GitWorktrees, Worktrees, BASE};
use crate::limits_ops_tests::TempDir;
use notchling_work::checks::files::{Files, Listing, MAX_COUNTED, MAX_READ};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) const BRANCH: &str = "notchling-checks/one";
const IGNORES: &str = ".env\n*.log\n.DS_Store\n.venv/\n.secrets/\n.scratch/\ntarget/\n\
    node_modules/\n.next/\n__pycache__/\ndist/\nbuild/\nvendor/\n";

pub(super) fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "core.hooksPath=no-hooks",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", dir.join("no.gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub(super) struct Repo {
    _tmp: TempDir,
    pub(super) project: PathBuf,
    pub(super) folder: PathBuf,
}

impl Repo {
    pub(super) fn new(tag: &str) -> Repo {
        let tmp = TempDir::new(&format!("worktrees-{tag}"));
        let project = tmp.path("project");
        let folder = tmp.path("folders/one");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        std::fs::write(project.join(".gitignore"), IGNORES).unwrap();
        std::fs::write(project.join("Cargo.toml"), "[package]\n").unwrap();
        git(&project, &["init", "-q", "-b", "main", "--template="]);
        git(&project, &["add", "-A"]);
        git(&project, &["commit", "-q", "-m", "base"]);
        git(
            &project,
            &["update-ref", "refs/remotes/origin/main", "HEAD"],
        );
        git(
            &project,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        Repo {
            _tmp: tmp,
            project,
            folder,
        }
    }

    pub(super) fn with_worktree(tag: &str) -> Repo {
        let repo = Repo::new(tag);
        GitWorktrees
            .add(&repo.project, BRANCH, &repo.folder, BASE)
            .expect("add");
        repo
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.folder.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn branch(&self) -> bool {
        GitWorktrees.branch_exists(&self.project, BRANCH)
    }

    fn remove(&self) -> Result<(), String> {
        GitWorktrees.remove(&self.project, BRANCH, &self.folder)
    }

    fn discard(&self) -> Result<(), String> {
        GitWorktrees.discard(&self.project, BRANCH, &self.folder)
    }

    fn holds_work(&self) -> bool {
        GitWorktrees.holds_work(&self.project, BRANCH, &self.folder)
    }

    fn lock_detached(&self) {
        git(&self.folder, &["checkout", "-q", "--detach"]);
        let at = self.folder.display().to_string();
        git(&self.project, &["worktree", "lock", &at]);
    }
}

#[test]
fn a_locked_worktree_keeps_its_branch() {
    let repo = Repo::with_worktree("locked");
    repo.lock_detached();
    assert!(repo.remove().is_err());
    assert!(repo.folder.exists());
    assert!(repo.branch());
    assert!(repo.discard().is_err());
    assert!(repo.folder.exists());
    assert!(repo.branch());
}

#[test]
fn a_locked_worktree_whose_folder_is_gone_keeps_its_branch() {
    let repo = Repo::with_worktree("locked-gone");
    repo.lock_detached();
    std::fs::remove_dir_all(&repo.folder).unwrap();
    assert!(repo.remove().is_err());
    assert!(repo.branch());
}

#[test]
fn a_file_saved_after_the_judgement_stays() {
    let repo = Repo::with_worktree("saved");
    assert!(!repo.holds_work());
    repo.write("mine.txt", "not committed\n");
    assert!(repo.remove().is_err());
    assert!(repo.folder.join("mine.txt").exists());
    assert!(repo.branch());
}

#[test]
fn a_commit_made_after_the_judgement_stays() {
    let repo = Repo::with_worktree("committed");
    assert!(!repo.holds_work());
    repo.write("mine.txt", "committed\n");
    git(&repo.folder, &["add", "mine.txt"]);
    git(&repo.folder, &["commit", "-q", "-m", "mine"]);
    assert!(repo.remove().is_err());
    assert!(repo.folder.join("mine.txt").exists());
    assert!(repo.branch());
}

#[test]
fn an_untouched_attempt_goes_with_its_branch() {
    let repo = Repo::with_worktree("untouched");
    let remote = format!("branch.{BRANCH}.remote");
    git(&repo.project, &["config", &remote, "origin"]);
    repo.remove().expect("removed");
    assert!(!repo.folder.exists());
    assert!(!repo.branch());
    let config = std::fs::read_to_string(repo.project.join(".git/config")).unwrap();
    assert!(!config.contains(BRANCH), "{config}");
}

#[test]
fn a_folder_removed_by_hand_gives_up_its_branch() {
    let repo = Repo::with_worktree("by-hand");
    std::fs::remove_dir_all(&repo.folder).unwrap();
    repo.remove().expect("removed");
    assert!(!repo.branch());
    let list = git(&repo.project, &["worktree", "list", "--porcelain"]);
    assert!(!list.contains("folders/one"), "{list}");
    repo.remove().expect("nothing left to remove");
}

#[test]
fn a_branch_checked_out_elsewhere_stays() {
    let repo = Repo::with_worktree("elsewhere");
    git(&repo.folder, &["checkout", "-q", "--detach"]);
    git(&repo.project, &["checkout", "-q", BRANCH]);
    assert!(repo.remove().is_err());
    assert!(!repo.folder.exists());
    assert!(repo.branch());
}

#[test]
fn a_branch_goes_only_at_the_commit_that_was_judged() {
    let repo = Repo::new("judged");
    let judged = git(&repo.project, &["rev-parse", "HEAD"]);
    git(&repo.project, &["checkout", "-q", "-b", BRANCH]);
    std::fs::write(repo.project.join("mine.txt"), "later\n").unwrap();
    git(&repo.project, &["add", "mine.txt"]);
    git(&repo.project, &["commit", "-q", "-m", "later"]);
    let moved = git(&repo.project, &["rev-parse", "HEAD"]);
    git(&repo.project, &["checkout", "-q", "main"]);
    assert!(delete_branch(&repo.project, BRANCH, &judged).is_err());
    assert!(repo.branch());
    delete_branch(&repo.project, BRANCH, &moved).expect("deleted");
    assert!(!repo.branch());
}

#[test]
fn a_folder_just_made_is_discarded_with_its_files() {
    let repo = Repo::with_worktree("discard");
    repo.write("hook-wrote.txt", "from a checkout hook\n");
    repo.discard().expect("discarded");
    assert!(!repo.folder.exists());
    assert!(!repo.branch());
}

#[cfg(unix)]
fn fail_after_checkout(repo: &Repo, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let hooks = repo.project.with_file_name("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-checkout");
    std::fs::write(&hook, format!("#!/bin/sh\n{script}\nexit 1\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let at = hooks.display().to_string();
    git(&repo.project, &["config", "core.hooksPath", &at]);
}

fn add(repo: &Repo) -> Result<(), AddError> {
    GitWorktrees.add(&repo.project, BRANCH, &repo.folder, BASE)
}

#[cfg(unix)]
#[test]
fn an_add_that_failed_late_takes_what_it_made_with_it() {
    for script in [
        "true",
        "git worktree lock .",
        "git worktree lock .; rm -f .git",
    ] {
        let repo = Repo::new("late");
        fail_after_checkout(&repo, script);
        let error = add(&repo).expect_err("the hook failed");
        assert!(!error.left && !error.no_base, "{script}: {error:?}");
        assert!(error.why.contains("git worktree add"), "{error:?}");
        assert!(!repo.folder.exists(), "{script}");
        assert!(!repo.branch(), "{script}");
        let list = git(&repo.project, &["worktree", "list", "--porcelain"]);
        assert!(!list.contains("folders/one"), "{script}: {list}");
        git(&repo.project, &["config", "--unset", "core.hooksPath"]);
        add(&repo).expect("the same name is free again");
    }
}

#[test]
fn an_add_leaves_a_folder_another_add_is_making() {
    let repo = Repo::new("two-adds");
    let first = Adding::claim(&repo.folder).expect("free");
    let error = add(&repo).expect_err("another add is on it");
    assert!(!error.left && !error.no_base, "{error:?}");
    assert!(!repo.branch());
    drop(first);
    add(&repo).expect("free again");
}

#[test]
fn a_failed_add_keeps_what_was_there_before_it() {
    let repo = Repo::new("before");
    git(&repo.project, &["branch", BRANCH]);
    assert!(!add(&repo).expect_err("the branch is there").left);
    assert!(repo.branch());
    git(&repo.project, &["branch", "-D", BRANCH]);
    repo.write("mine.txt", "mine\n");
    assert!(!add(&repo).expect_err("the folder is there").left);
    assert!(repo.folder.join("mine.txt").exists());
}

#[test]
fn an_undone_add_keeps_a_commit_that_is_nowhere_else() {
    let repo = Repo::with_worktree("undone");
    repo.write("mine.txt", "committed\n");
    git(&repo.folder, &["add", "mine.txt"]);
    git(&repo.folder, &["commit", "-q", "-m", "mine"]);
    let undone = GitWorktrees.undo_add(&repo.project, BRANCH, &repo.folder);
    assert!(undone.is_err());
    assert!(repo.branch());
}

#[test]
fn a_failed_add_says_when_there_is_no_base() {
    let repo = Repo::new("no-base");
    let name = format!(".git/refs/heads/{BRANCH}.lock");
    let lock = repo.project.join(name);
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(&lock, "").unwrap();
    assert!(!add(&repo).expect_err("the branch is locked").no_base);
    std::fs::remove_file(&lock).unwrap();
    let head = "refs/remotes/origin/HEAD";
    git(&repo.project, &["symbolic-ref", "-d", head]);
    assert!(add(&repo).expect_err("no base").no_base);
}

#[test]
fn a_sha256_repository_has_a_head() {
    let tmp = TempDir::new("worktrees-sha256");
    let dir = tmp.path("project");
    std::fs::create_dir_all(&dir).unwrap();
    git(
        &dir,
        &["init", "-q", "--template=", "--object-format=sha256"],
    );
    git(&dir, &["commit", "-q", "--allow-empty", "-m", "base"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    assert_eq!(head.len(), 64);
    assert_eq!(GitWorktrees.head(&dir), Some(head));
}

#[test]
fn an_ignored_file_in_a_tracked_folder_named_like_a_cache_is_work() {
    let repo = Repo::new("tracked-cache");
    std::fs::create_dir_all(repo.project.join("src/target")).unwrap();
    std::fs::write(repo.project.join("src/target/mod.rs"), "code\n").unwrap();
    git(&repo.project, &["add", "-f", "src/target/mod.rs"]);
    git(&repo.project, &["commit", "-q", "-m", "target"]);
    let base = ["update-ref", "refs/remotes/origin/main", "HEAD"];
    git(&repo.project, &base);
    add(&repo).expect("add");
    repo.write("target/debug/app", "built\n");
    assert!(!repo.holds_work());
    repo.write("src/target/.env", "secret\n");
    assert!(repo.holds_work());
    assert!(repo.remove().is_err());
    assert!(repo.folder.join("src/target/.env").exists());
}

#[test]
fn an_ignored_file_is_work() {
    for path in [
        ".env",
        "conf/.env",
        "server.log",
        ".secrets/key.pem",
        ".scratch/notes.md",
        ".venv/notes.md",
        "dist/notes.md",
        "web/build/notes.md",
        "vendor/patched.rs",
    ] {
        let repo = Repo::with_worktree("ignored");
        repo.write(path, "secret\n");
        assert!(repo.holds_work(), "{path}");
        assert!(repo.remove().is_err(), "{path}");
        assert!(repo.folder.join(path).exists(), "{path}");
        assert!(repo.branch(), "{path}");
        assert!(GitWorktrees.clean(&repo.folder), "{path}");
    }
}

#[test]
fn ignored_build_output_is_no_work() {
    let repo = Repo::with_worktree("output");
    repo.write("target/debug/app", "built\n");
    repo.write("node_modules/a/index.js", "installed\n");
    repo.write("web/node_modules/a/index.js", "installed\n");
    repo.write("web/site/.next/cache/one", "built\n");
    repo.write("py/pkg/__pycache__/a.pyc", "built\n");
    repo.write(".DS_Store", "finder\n");
    repo.write("web/.DS_Store", "finder\n");
    assert!(!repo.holds_work());
    repo.remove().expect("removed");
    assert!(!repo.folder.exists());
    assert!(!repo.branch());
}

#[test]
fn a_git_that_failed_counts_as_work() {
    let repo = Repo::with_worktree("no-answer");
    std::fs::remove_dir_all(&repo.folder).unwrap();
    assert!(!repo.holds_work());
    let mended = break_git(&repo.project);
    assert!(repo.holds_work());
    mended();
    assert!(!repo.holds_work());
}

fn break_git(project: &Path) -> impl Fn() {
    let (head, away) = (project.join(".git/HEAD"), project.join(".git/HEAD.away"));
    std::fs::rename(&head, &away).unwrap();
    move || std::fs::rename(&away, &head).unwrap()
}

fn lose_objects(project: &Path) -> impl Fn() {
    let (objects, away) = (project.join(".git/objects"), project.join(".git/away"));
    std::fs::rename(&objects, &away).unwrap();
    std::fs::create_dir(&objects).unwrap();
    move || {
        std::fs::remove_dir_all(&objects).unwrap();
        std::fs::rename(&away, &objects).unwrap();
    }
}

fn blob(bytes: &[u8]) -> std::io::Result<Option<Vec<u8>>> {
    let next = next_blob(&mut std::io::BufReader::new(bytes))?;
    Ok(next.map(|blob| blob.bytes))
}

#[test]
fn a_blob_cut_short_is_an_error() {
    let long = format!("0a blob {}\n{}", MAX_READ + 10, "x".repeat(MAX_READ + 5));
    for cut in [
        "0a blob 10\nabc",
        "0a blob 3\nabc",
        "0a blob 12",
        "0a bl",
        long.as_str(),
    ] {
        let kind = blob(cut.as_bytes()).map_err(|e| e.kind());
        assert_eq!(
            kind.map(|got| got.map(|b| b.len())),
            Err(ErrorKind::UnexpectedEof),
            "{}",
            &cut[..cut.len().min(20)]
        );
    }
}

#[test]
fn only_a_blob_reads_as_a_file() {
    assert_eq!(blob(b"0a blob 3\nabc\n").unwrap(), Some(b"abc".to_vec()));
    assert_eq!(blob(b"0a blob 0\n\n").unwrap(), Some(Vec::new()));
    assert_eq!(blob(b"HEAD:none missing\n").unwrap(), None);
    for other in ["0a tree 3\nabc\n", "0a commit 3\nabc\n", "0a tag 3\nabc\n"] {
        assert_eq!(blob(other.as_bytes()).unwrap(), None, "{other}");
    }
}

#[test]
fn a_big_file_of_the_tree_is_counted_to_its_end() {
    let repo = Repo::new("big-blob");
    let line = "let x = 1;\n";
    let huge = MAX_COUNTED / line.len() + 1;
    for (name, lines) in [("big.rs", 10_000), ("huge.rs", huge)] {
        std::fs::write(repo.project.join(name), line.repeat(lines)).unwrap();
    }
    git(&repo.project, &["add", "-A"]);
    git(&repo.project, &["commit", "-q", "-m", "big"]);
    let base = ["update-ref", "refs/remotes/origin/main", "HEAD"];
    git(&repo.project, &base);
    let tree = GitWorktrees.tree(&repo.project, BASE).expect("a tree");
    assert_eq!(tree.lines("big.rs"), Some(10_000));
    assert_eq!(tree.lines("huge.rs"), None);
    assert_eq!(tree.lines("none.rs"), None);
    assert_eq!(tree.lines("Cargo.toml"), Some(1));
    let read = tree.read("big.rs", MAX_READ).unwrap();
    assert_eq!(read.len(), MAX_READ);
    assert_eq!(tree.failed(), None);
}

#[test]
fn a_committed_tree_says_git_tracks_all_it_lists() {
    let repo = Repo::new("tracked");
    let tree = GitWorktrees.tree(&repo.project, BASE).expect("a tree");
    assert!(tree.tracked(), "no .gitignore may hide a committed file");
}

#[test]
fn a_read_that_failed_is_told_apart_from_a_missing_file() {
    let repo = Repo::new("broken-blob");
    let tree = GitWorktrees.tree(&repo.project, BASE).expect("a tree");
    assert_eq!(tree.read("none.txt", 100), None);
    assert_eq!(tree.failed(), None);
    let broken = repo.project.with_file_name("broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join(".git"), "gitdir: nowhere\n").unwrap();
    let tree = GitWorktrees.tree(&broken, BASE).expect("a tree");
    assert_eq!(tree.read("Cargo.toml", 100), None);
    assert!(tree.failed().is_some());
}

#[test]
fn a_listing_that_failed_is_told_apart_from_a_clone_without_a_base() {
    let repo = Repo::new("listing");
    let listed = || {
        let tree = GitWorktrees.tree(&repo.project, BASE).expect("a tree");
        (tree.list().paths.len(), tree.failed().is_some())
    };
    assert_eq!(listed(), (2, false));
    let mended = lose_objects(&repo.project);
    assert_eq!(listed(), (0, true), "the objects are gone");
    mended();
    let mended = break_git(&repo.project);
    assert_eq!(listed(), (0, true), "git does not open the clone");
    mended();
    git(
        &repo.project,
        &["update-ref", "-d", "refs/remotes/origin/main"],
    );
    assert_eq!(listed(), (0, false), "origin/HEAD points at nothing");
    git(
        &repo.project,
        &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"],
    );
    assert_eq!(listed(), (0, false), "no origin/HEAD");
    let empty = repo.project.with_file_name("empty");
    std::fs::create_dir_all(&empty).unwrap();
    git(&empty, &["init", "-q", "-b", "main", "--template="]);
    let tree = GitWorktrees.tree(&empty, BASE).expect("a tree");
    assert_eq!(tree.list(), Listing::default());
    assert_eq!(tree.read("Cargo.toml", 100), None);
    assert_eq!(tree.failed(), None, "an empty repository");
}

#[test]
fn a_tree_that_failed_once_asks_git_no_more() {
    let repo = Repo::new("once");
    let mended = break_git(&repo.project);
    let read_first = GitWorktrees.tree(&repo.project, BASE).expect("a tree");
    assert_eq!(read_first.read("Cargo.toml", 100), None);
    let listed_first = GitWorktrees.tree(&repo.project, BASE).expect("a tree");
    assert_eq!(listed_first.list(), Listing::default());
    mended();
    for tree in [read_first, listed_first] {
        assert_eq!(tree.read("Cargo.toml", 100), None);
        assert_eq!(tree.list(), Listing::default());
        assert!(tree.failed().is_some());
    }
    let fresh = GitWorktrees.tree(&repo.project, BASE).expect("a tree");
    assert_eq!(
        fresh.read("Cargo.toml", 100).as_deref(),
        Some("[package]\n")
    );
}

struct Unreadable;

impl Files for Unreadable {
    fn list(&self) -> Listing {
        Listing::default()
    }

    fn read(&self, _path: &str, _max: usize) -> Option<String> {
        None
    }

    fn failed(&self) -> Option<String> {
        Some("unexpected end of file".to_string())
    }
}

struct Built {
    head: Option<String>,
}

impl Worktrees for Built {
    fn add(&self, _: &Path, _: &str, _: &Path, _: &str) -> Result<(), AddError> {
        Ok(())
    }

    fn head(&self, _folder: &Path) -> Option<String> {
        self.head.clone()
    }

    fn clean(&self, _folder: &Path) -> bool {
        true
    }

    fn tree(&self, _repo: &Path, _rev: &str) -> Option<Box<dyn Files>> {
        Some(Box::new(Unreadable))
    }
}

#[test]
fn a_built_commit_that_cannot_be_read_is_not_judged() {
    let tmp = TempDir::new("not-judged");
    let base = Some("a".repeat(40));
    for (head, why) in [
        (Some("b".repeat(40)), "unexpected end of file"),
        (None, "git rev-parse HEAD failed"),
    ] {
        let built = Built { head: head.clone() };
        let outcome = crate::checks_upgrades::committed(
            &built,
            "project",
            &tmp.path(""),
            base.clone(),
            0,
            "",
        );
        assert!(outcome.after.is_none());
        assert_eq!(outcome.head, head);
        assert_eq!(outcome.unread.expect("not judged").base, base);
        let error = outcome.error.expect("an error");
        assert!(error.contains(why), "{error}");
    }
}
