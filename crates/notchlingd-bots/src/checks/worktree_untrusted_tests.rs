use super::super::checks_mistakes_build_tests::{git, Repo, BRANCH};
use super::tests::{place, Place};
use super::*;
use crate::checks_mistakes_build::{GitWorktrees, Worktrees};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, SystemTime};

const DENY: (&str, &str) = ("deny.toml", "[bans]\n");

pub(crate) struct Planted {
    script: PathBuf,
    marker: PathBuf,
}

fn script(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub(crate) fn same_size_edit(file: &Path, text: &str) {
    assert_eq!(std::fs::read(file).unwrap().len(), text.len());
    std::fs::write(file, text).unwrap();
    let later = SystemTime::now() + Duration::from_secs(90);
    let open = std::fs::File::options().write(true).open(file).unwrap();
    open.set_modified(later).unwrap();
}

impl Planted {
    fn new(p: &Place) -> Planted {
        Planted::at(&p.repo.project.with_file_name("planted"))
    }

    pub(crate) fn at(dir: &Path) -> Planted {
        let marker = dir.join("ran");
        let script_at = dir.join("program");
        let text = format!("echo ran >> '{}'\ncat", marker.display());
        script(&script_at, &text);
        Planted {
            script: script_at,
            marker,
        }
    }

    fn arm(&self, repo: &Path) {
        let program = self.script.display().to_string();
        for key in ["core.fsmonitor", "filter.x.clean", "diff.external"] {
            git(repo, &["config", key, &program]);
        }
        let info = repo.join(".git/info");
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(info.join("attributes"), "* filter=x\n").unwrap();
    }

    pub(crate) fn repository(&self, at: &Path) -> String {
        std::fs::create_dir_all(at).unwrap();
        git(at, &["init", "-q", "-b", "main", "--template="]);
        std::fs::write(at.join("n.txt"), "one\n").unwrap();
        git(at, &["add", "n.txt"]);
        git(at, &["commit", "-q", "-m", "nested"]);
        self.arm(at);
        same_size_edit(&at.join("n.txt"), "two\n");
        git(at, &["status", "--porcelain"]);
        assert!(self.ran(), "the planted program can't run at all");
        std::fs::remove_file(&self.marker).unwrap();
        git(at, &["-c", "core.fsmonitor=false", "status", "--porcelain"]);
        assert!(self.ran(), "the planted filter can't run at all");
        std::fs::remove_file(&self.marker).unwrap();
        same_size_edit(&at.join("n.txt"), "six\n");
        git(
            at,
            &[
                "-c",
                "core.fsmonitor=false",
                "rev-parse",
                "--verify",
                "HEAD",
            ],
        )
    }

    pub(crate) fn ran(&self) -> bool {
        self.marker.exists()
    }

    fn every_later_call(&self, p: &Place) {
        let (project, folder) = (&p.repo.project, &p.repo.folder);
        let _ = GitWorktrees.changed(folder);
        assert!(!self.ran(), "changed ran the planted program");
        assert!(GitWorktrees.holds_work(project, BRANCH, folder));
        assert!(!self.ran(), "holds_work ran the planted program");
        assert!(GitWorktrees.remove(project, BRANCH, folder).is_err());
        assert!(!self.ran(), "remove ran the planted program");
        assert!(folder.join(DENY.0).exists());
    }
}

fn refused(said: Result<(), NotCommitted>, why: &str) {
    match said {
        Err(NotCommitted::Refused(said)) => assert!(said.contains(why), "{said}"),
        other => panic!("{why}: {other:?}"),
    }
}

#[test]
fn a_repository_the_job_made_is_refused_and_never_entered() {
    for staged in [false, true] {
        let p = place("nested");
        let planted = Planted::new(&p);
        planted.repository(&p.repo.folder.join("foo"));
        p.write(DENY.0, DENY.1);
        if staged {
            p.git(&["add", "foo", DENY.0]);
        }
        assert!(!planted.ran());
        refused(p.commit(), "foo");
        assert!(!planted.ran(), "the commit ran the planted program");
        assert_eq!(p.head(), p.base);
        planted.every_later_call(&p);
    }
}

#[test]
fn a_repository_without_a_commit_is_refused_with_its_name() {
    let p = place("nested-empty");
    p.write("made/here/src/lib.rs", "pub fn a() {}\n");
    let made = p.repo.folder.join("made/here");
    git(&made, &["init", "-q", "--template="]);
    refused(p.commit(), "made/here");
    assert_eq!(p.head(), p.base);
}

#[test]
fn a_link_the_job_committed_itself_is_never_entered() {
    let p = place("nested-committed");
    let planted = Planted::new(&p);
    planted.repository(&p.repo.folder.join("foo"));
    p.git(&["add", "foo"]);
    p.git(&["commit", "-q", "-m", "its own"]);
    p.write(DENY.0, DENY.1);
    assert_eq!(p.commit(), Ok(()));
    assert!(!planted.ran(), "the commit ran the planted program");
    assert_eq!(GitWorktrees.changed(&p.repo.folder), Ok(false));
    planted.every_later_call(&p);
}

#[test]
fn a_repository_where_the_project_has_a_submodule_is_never_entered() {
    let p = place("submodule");
    let planted = Planted::new(&p);
    let sub = p.repo.folder.join("sub");
    let at = planted.repository(&sub);
    let link = format!("160000,{at},sub");
    let away = p.repo.project.with_file_name("away");
    std::fs::rename(&sub, &away).unwrap();
    p.git(&["update-index", "--add", "--cacheinfo", &link]);
    p.git(&["commit", "-q", "-m", "a submodule"]);
    let base = p.head();
    std::fs::remove_dir(&sub).ok();
    std::fs::rename(&away, &sub).unwrap();
    p.write(DENY.0, DENY.1);
    assert_eq!(p.commit_from(Some(&base)), Ok(()));
    assert!(!planted.ran(), "the commit ran the planted program");
    assert_eq!(
        p.git(&["diff", "--name-only", &base, "HEAD"]),
        DENY.0,
        "only the job's own file"
    );
    planted.every_later_call(&p);
}

#[test]
fn a_moved_submodule_is_refused_with_its_name() {
    let p = place("submodule-moved");
    let old = "1111111111111111111111111111111111111111";
    let link = format!("160000,{old},sub");
    p.git(&["update-index", "--add", "--cacheinfo", &link]);
    p.git(&["commit", "-q", "-m", "a submodule"]);
    let base = p.head();
    let planted = Planted::new(&p);
    planted.repository(&p.repo.folder.join("sub"));
    p.write(DENY.0, DENY.1);
    refused(p.commit_from(Some(&base)), "sub");
    assert!(!planted.ran(), "the commit ran the planted program");
    assert_eq!(p.head(), base);
}

#[test]
fn a_folder_that_points_at_the_jobs_own_repository_runs_nothing() {
    let p = place("own-repository");
    let planted = Planted::new(&p);
    let own = p.repo.project.with_file_name("own");
    planted.repository(&own);
    git(&own, &["branch", "-m", BRANCH]);
    let pointer = format!("gitdir: {}\n", own.join(".git").display());
    std::fs::write(p.repo.folder.join(".git"), pointer).unwrap();
    std::fs::copy(own.join("n.txt"), p.repo.folder.join("n.txt")).unwrap();
    same_size_edit(&p.repo.folder.join("n.txt"), "ten\n");
    p.write(DENY.0, DENY.1);
    refused(p.commit(), "no longer on the job's own branch");
    assert!(!planted.ran(), "the commit ran the planted program");
    let (project, folder) = (&p.repo.project, &p.repo.folder);
    assert!(GitWorktrees.holds_work(project, BRANCH, folder));
    assert!(!planted.ran(), "holds_work ran the planted program");
    assert!(GitWorktrees.remove(project, BRANCH, folder).is_err());
    assert!(!planted.ran(), "remove ran the planted program");
    assert!(folder.join(DENY.0).exists());
}

#[test]
fn a_git_folder_the_job_made_beside_the_projects_own_is_refused() {
    let p = place("own-git-dir");
    let planted = Planted::new(&p);
    let shared = p.repo.project.join(".git");
    git(
        &p.repo.project,
        &["config", "extensions.worktreeConfig", "true"],
    );
    let own = PathBuf::from(p.git(&["rev-parse", "--absolute-git-dir"]));
    let fake = p.repo.folder.join("fake");
    std::fs::create_dir_all(&fake).unwrap();
    for name in ["HEAD", "index"] {
        std::fs::copy(own.join(name), fake.join(name)).unwrap();
    }
    std::fs::write(fake.join("commondir"), format!("{}\n", shared.display())).unwrap();
    let pointer = format!("gitdir: {}\n", fake.display());
    std::fs::write(p.repo.folder.join(".git"), pointer).unwrap();
    let program = planted.script.display().to_string();
    p.git(&["config", "--worktree", "filter.x.clean", &program]);
    assert!(fake.join("config.worktree").exists());
    p.write(".gitattributes", "*.toml filter=x\n");
    same_size_edit(&p.repo.folder.join("Cargo.toml"), "[Package]\n");
    refused(p.commit(), "no longer on the job's own branch");
    assert!(!planted.ran(), "the commit ran the planted program");
    assert!(GitWorktrees.holds_work(&p.repo.project, BRANCH, &p.repo.folder));
    assert!(!planted.ran(), "holds_work ran the planted program");
}

#[test]
fn a_hook_the_job_put_where_the_project_keeps_its_hooks_does_not_run() {
    let p = place("hooks-folder");
    let planted = Planted::new(&p);
    git(&p.repo.project, &["config", "core.hooksPath", ".githooks"]);
    for name in ["post-index-change", "pre-commit"] {
        let text = format!("echo ran >> '{}'", planted.marker.display());
        script(&p.repo.folder.join(".githooks").join(name), &text);
    }
    p.write(DENY.0, DENY.1);
    same_size_edit(&p.repo.folder.join("Cargo.toml"), "[package]\n");
    planted.every_later_call(&p);
    assert_eq!(p.commit(), Ok(()));
    assert!(!planted.ran(), "the commit ran the planted hook");
}

#[test]
fn a_filter_of_the_users_own_still_works() {
    for global in [false, true] {
        let p = place("own-filter");
        let filter = "sed s/plain/stored/";
        match global {
            true => {
                let config = p.home().join("gitconfig");
                std::fs::write(config, format!("[filter \"own\"]\n\tclean = {filter}\n")).unwrap();
            }
            false => {
                git(&p.repo.project, &["config", "filter.own.clean", filter]);
            }
        }
        p.write(".gitattributes", "*.big filter=own\n");
        p.write("one.big", "plain\n");
        assert_eq!(p.commit(), Ok(()));
        assert_eq!(p.git(&["show", "HEAD:one.big"]), "stored", "{global}");
    }
}

#[test]
fn a_folder_of_the_project_is_in_its_place() {
    let p = place("in-place");
    let elsewhere = Repo::with_worktree("in-place-other");
    assert_eq!(p.in_place(&p.repo.project), Ok(true));
    assert_eq!(p.in_place(&elsewhere.project), Ok(false));
    p.git(&["checkout", "-q", "--detach"]);
    assert_eq!(p.in_place(&p.repo.project), Ok(true));
}
