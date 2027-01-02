use super::{main_root, place_in_main, project_root};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

struct Rig {
    base: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

impl Rig {
    fn new(tag: &str) -> Rig {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir().join(format!(
            "nl-project-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let base = std::fs::canonicalize(base).unwrap();
        Rig { base }
    }

    fn git(&self, dir: &Path, args: &[&str]) {
        let plain = |text: &str| text.strip_prefix(r"\\?\").unwrap_or(text).to_string();
        let args: Vec<String> = args.iter().map(|arg| plain(arg)).collect();
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "protocol.file.allow=always",
            ])
            .arg("-C")
            .arg(plain(dir.to_str().unwrap()))
            .args(&args)
            .env("GIT_CONFIG_GLOBAL", self.base.join("no-config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn repo(&self, name: &str) -> PathBuf {
        let repo = self.base.join(name);
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        std::fs::write(repo.join("sub").join("file"), "x\n").unwrap();
        self.git(&repo, &["init", "-q", "-b", "main"]);
        self.git(&repo, &["add", "."]);
        self.git(&repo, &["commit", "-q", "-m", "first"]);
        repo
    }

    fn worktree(&self, repo: &Path, at: &Path, branch: &str) -> PathBuf {
        let at_text = at.to_str().unwrap();
        self.git(repo, &["worktree", "add", "-q", "-b", branch, at_text]);
        std::fs::canonicalize(at).unwrap()
    }
}

#[test]
fn a_linked_worktree_belongs_to_its_main_checkout() {
    let r = Rig::new("linked");
    let main = r.repo("app");
    let beside = r.worktree(&main, &r.base.join("beside"), "beside");
    let within = r.worktree(&main, &main.join("trees").join("within"), "within");
    assert_eq!(project_root(&beside), main);
    assert_eq!(project_root(&within), main);
    assert_eq!(project_root(&main), main);
    assert_eq!(project_root(&beside.join("sub")), main.join("sub"));
    assert_eq!(project_root(&main.join("sub")), main.join("sub"));
    assert_eq!(main_root(&beside), Some(main.clone()));
}

#[test]
fn a_folder_the_main_checkout_does_not_have_belongs_to_the_main_checkout() {
    let r = Rig::new("new-folder");
    let main = r.repo("app");
    let tree = r.worktree(&main, &r.base.join("tree"), "tree");
    std::fs::create_dir_all(tree.join("added")).unwrap();
    assert_eq!(project_root(&tree.join("added")), main);
}

#[test]
fn a_new_package_with_its_own_checks_is_its_own_project_until_the_main_checkout_has_it() {
    let r = Rig::new("new-package");
    let main = r.repo("app");
    let tree = r.worktree(&main, &r.base.join("tree"), "tree");
    let checks = tree.join("added").join(".notchling");
    std::fs::create_dir_all(&checks).unwrap();
    std::fs::write(checks.join("checks.json"), "{}").unwrap();
    assert_eq!(project_root(&tree.join("added")), tree.join("added"));
    let place = Some(main.join("added"));
    assert_eq!(place_in_main(&tree.join("added")), place);
    assert_eq!(place_in_main(&main), None);
    std::fs::create_dir_all(main.join("added")).unwrap();
    assert_eq!(project_root(&tree.join("added")), main.join("added"));
}

#[test]
fn two_clones_stay_two_projects() {
    let r = Rig::new("clones");
    let main = r.repo("app");
    r.git(&r.base, &["clone", "-q", "app", "copy"]);
    let copy = r.base.join("copy");
    assert_eq!(project_root(&copy), copy);
    assert_eq!(project_root(&main), main);
}

#[test]
fn a_submodule_and_a_worktree_of_a_bare_repository_are_their_own_folders() {
    let r = Rig::new("own");
    let lib = r.repo("lib");
    let main = r.repo("app");
    r.git(
        &main,
        &["submodule", "add", "-q", lib.to_str().unwrap(), "lib"],
    );
    let inside = main.join("lib");
    assert_eq!(project_root(&inside), inside);
    r.git(&r.base, &["clone", "-q", "--bare", "app", "bare.git"]);
    let bare = r.base.join("bare.git");
    let tree = r.worktree(&bare, &r.base.join("of-bare"), "of-bare");
    assert_eq!(project_root(&tree), tree);
    assert_eq!(main_root(&tree), Some(tree.clone()));
    std::fs::create_dir_all(r.base.join("hidden")).unwrap();
    r.git(&r.base, &["clone", "-q", "--bare", "app", "hidden/.git"]);
    let hidden = r.base.join("hidden").join(".git");
    let tree = r.worktree(&hidden, &r.base.join("of-hidden"), "of-hidden");
    assert_eq!(project_root(&tree), tree);
}

#[test]
fn a_worktree_whose_main_checkout_is_gone_is_its_own_folder() {
    let r = Rig::new("gone");
    let main = r.repo("app");
    let tree = r.worktree(&main, &r.base.join("tree"), "tree");
    std::fs::remove_dir_all(&main).unwrap();
    assert_eq!(project_root(&tree), tree);
}

#[cfg(unix)]
#[test]
fn a_worktree_whose_main_checkout_cannot_be_read_is_its_own_folder() {
    use std::os::unix::fs::PermissionsExt;
    let r = Rig::new("unreadable");
    let main = r.repo("app");
    let tree = r.worktree(&main, &r.base.join("tree"), "tree");
    let shut = std::fs::Permissions::from_mode(0o000);
    std::fs::set_permissions(&main, shut).unwrap();
    let found = project_root(&tree);
    let open = std::fs::Permissions::from_mode(0o700);
    std::fs::set_permissions(&main, open).unwrap();
    assert_eq!(found, tree);
}

#[test]
fn a_folder_that_only_claims_to_be_a_worktree_is_its_own_project() {
    let r = Rig::new("claims");
    let main = r.repo("app");
    let tree = r.worktree(&main, &r.base.join("tree"), "tree");
    let claim = r.base.join("claim");
    std::fs::create_dir_all(&claim).unwrap();
    std::fs::copy(tree.join(".git"), claim.join(".git")).unwrap();
    assert_eq!(project_root(&claim), claim);
}
