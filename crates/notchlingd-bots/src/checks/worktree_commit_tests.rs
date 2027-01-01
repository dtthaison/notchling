use super::super::checks_mistakes_build_tests::{git, Repo, BRANCH};
use super::*;
use std::os::unix::fs::{symlink, PermissionsExt};

const SECRET: &str = "password = \"not-a-real-one\"\n";

pub(super) struct Place {
    pub(super) repo: Repo,
    pub(super) base: String,
}

pub(super) fn place(tag: &str) -> Place {
    let repo = Repo::with_worktree(&format!("commit-{tag}"));
    let base = git(&repo.folder, &["rev-parse", "HEAD"]);
    Place { repo, base }
}

impl Place {
    pub(super) fn write(&self, name: &str, text: &str) {
        let path = self.repo.folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub(super) fn git(&self, args: &[&str]) -> String {
        git(&self.repo.folder, args)
    }

    pub(super) fn home(&self) -> PathBuf {
        let home = self.repo.folder.parent().unwrap().join("home");
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    pub(super) fn with_env<T>(&self, run: impl FnOnce(Env<'_>) -> T) -> T {
        let home = self.home();
        let config = home.join("gitconfig");
        run(&[
            ("HOME", home.as_os_str()),
            ("GIT_CONFIG_GLOBAL", config.as_os_str()),
            ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
        ])
    }

    pub(super) fn in_place(&self, project: &Path) -> Result<bool, String> {
        self.with_env(|env| in_place(project, &self.repo.folder, env))
    }

    pub(super) fn commit_from(&self, base: Option<&str>) -> Result<(), NotCommitted> {
        let work = Work {
            project: &self.repo.project,
            folder: &self.repo.folder,
            branch: BRANCH,
            base,
            message: "upgrade rust.rustfmt",
        };
        self.with_env(|env| commit(&work, env))
    }

    pub(super) fn commit(&self) -> Result<(), NotCommitted> {
        self.commit_from(Some(&self.base))
    }

    pub(super) fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"])
    }

    fn refused(&self, why: &str) {
        let before = self.head();
        match self.commit() {
            Err(NotCommitted::Refused(said)) => assert!(said.contains(why), "{said}"),
            other => panic!("{why}: {other:?}"),
        }
        assert_eq!(self.head(), before, "{why}");
        assert_eq!(self.git(&["diff", "--cached", "--name-only"]), "", "{why}");
    }
}

#[test]
fn what_changed_is_one_commit_without_the_ignored_files() {
    let p = place("all");
    p.git(&["config", "user.name", "Ada"]);
    p.git(&["config", "user.email", "ada@example.com"]);
    p.write("Cargo.toml", "[package]\nname = \"one\"\n");
    p.write("src/lib one.rs", "pub fn a() {}\n");
    p.write("run.log", "noise\n");
    std::fs::remove_file(p.repo.folder.join(".gitignore")).unwrap();
    p.write(".gitignore", "*.log\n");
    assert_eq!(p.commit(), Ok(()));
    assert_eq!(p.git(&["rev-parse", "HEAD~1"]), p.base);
    assert_eq!(
        p.git(&["log", "-1", "--format=%s|%b|%an|%ae|%cn|%ce"]),
        "upgrade rust.rustfmt||Ada|ada@example.com|Ada|ada@example.com"
    );
    assert_eq!(
        p.git(&["diff", "--name-only", &p.base, "HEAD"]),
        ".gitignore\nCargo.toml\nsrc/lib one.rs"
    );
    assert_eq!(p.git(&["status", "--porcelain"]), "");
    assert_eq!(
        p.git(&["symbolic-ref", "HEAD"]),
        "refs/heads/notchling-checks/one"
    );
    let head = p.head();
    assert_eq!(p.commit(), Ok(()), "nothing changed");
    assert_eq!(p.head(), head);
}

#[test]
fn a_repository_without_a_user_gets_a_local_name() {
    let p = place("nobody");
    p.write("deny.toml", "[bans]\n");
    assert_eq!(p.commit(), Ok(()));
    let who = p.git(&["log", "-1", "--format=%an|%ae|%cn|%ce"]);
    let ours = "Notchling|checks@notchling.invalid";
    assert_eq!(who, format!("{ours}|{ours}"));
}

#[test]
fn no_hook_and_no_signing_program_runs() {
    let p = place("hooks");
    let ran = p.repo.project.join("ran");
    let script = p.repo.project.join(".git/hooks/pre-commit");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    let text = format!("#!/bin/sh\ntouch '{}'\nexit 1\n", ran.display());
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    for hook in ["commit-msg", "post-commit", "post-index-change"] {
        std::fs::copy(&script, script.with_file_name(hook)).unwrap();
    }
    p.git(&["config", "commit.gpgsign", "true"]);
    p.git(&["config", "gpg.program", &script.display().to_string()]);
    p.write("deny.toml", "[bans]\n");
    assert_eq!(p.commit(), Ok(()));
    assert_ne!(p.head(), p.base);
    assert!(!ran.exists());
}

#[test]
fn a_file_that_looks_like_a_secret_stops_the_commit() {
    for (name, text) in [
        ("config/app.toml", SECRET),
        (".env.local", "PORT=1\n"),
        ("keys/server.pem", "x\n"),
        ("Cargo.toml", SECRET),
    ] {
        let p = place("secret");
        p.write("deny.toml", "[bans]\n");
        p.write(name, text);
        p.refused(name);
        assert!(p.repo.folder.join("deny.toml").exists());
        assert!(p.repo.folder.join(name).exists());
    }
    let p = place("example");
    p.write(".env.example", "PORT=1\n");
    assert_eq!(p.commit(), Ok(()));
}

fn with_a_password(tag: &str) -> Place {
    let mut p = place(tag);
    p.write("app.toml", &format!("[db]\n{SECRET}"));
    p.git(&["add", "app.toml"]);
    p.git(&["commit", "-q", "-m", "a value in the base"]);
    p.base = p.head();
    p
}

#[test]
fn a_value_the_same_file_held_before_is_no_new_secret() {
    for text in [
        "[db]\n    password = \"not-a-real-one\"\n",
        "[db]\npassword='not-a-real-one'\nport = 1\n",
        "db.password = \"not-a-real-one\"\n",
    ] {
        let p = with_a_password("held");
        p.write("app.toml", text);
        assert_eq!(p.commit(), Ok(()), "{text}");
        assert_ne!(p.head(), p.base);
    }
}

#[test]
fn a_key_that_was_only_indented_is_no_new_secret() {
    let key = |indent: &str| {
        let lines = [
            "-----BEGIN PRIVATE KEY-----",
            "bm90LWEta2V5",
            "-----END PRIVATE KEY-----",
        ];
        lines.map(|line| format!("{indent}{line}\n")).concat()
    };
    let mut p = place("held-key");
    p.write("app.yaml", &format!("key: |\n{}", key("  ")));
    p.git(&["add", "app.yaml"]);
    p.git(&["commit", "-q", "-m", "a key in the base"]);
    p.base = p.head();
    p.write("app.yaml", &format!("key: |\n{}", key("    ")));
    assert_eq!(p.commit(), Ok(()));
}

#[test]
fn a_new_value_is_still_a_secret_beside_one_that_was_there() {
    for (name, text) in [
        ("app.toml", "[db]\npassword = \"another-one\"\n"),
        ("app.toml", "[db]\npassword = \"not-a-real\"\n"),
        (
            "app.toml",
            "[db]\n  password = \"not-a-real-one\"\n  token = \"another-one\"\n",
        ),
        ("Cargo.toml", SECRET),
    ] {
        let p = with_a_password("held-new");
        p.write("app.toml", "[db]\n");
        p.write(name, text);
        p.refused(name);
    }
}

#[test]
fn a_file_git_shows_no_text_of_is_checked_too() {
    let p = place("hidden");
    p.write(".gitattributes", "*.toml -diff\n");
    p.write("app.toml", SECRET);
    p.refused("app.toml");
    let p = place("binary");
    p.write("app.dat", &format!("\0\n{SECRET}"));
    p.refused("app.dat");
}

#[test]
fn a_link_out_of_the_folder_is_committed_as_a_link() {
    let p = place("link");
    let outside = p.repo.project.with_file_name("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("note.txt"), SECRET).unwrap();
    symlink(&outside, p.repo.folder.join("folder")).unwrap();
    symlink(outside.join("note.txt"), p.repo.folder.join("file")).unwrap();
    assert_eq!(p.commit(), Ok(()));
    let tree = p.git(&["ls-tree", "-r", "HEAD"]);
    for name in ["folder", "file"] {
        let row = tree.lines().find(|l| l.ends_with(&format!("\t{name}")));
        assert!(row.is_some_and(|row| row.starts_with("120000 ")), "{tree}");
    }
    assert!(!tree.contains("note.txt"), "{tree}");
}

#[test]
fn a_folder_that_left_its_branch_or_its_base_is_not_committed() {
    let moves: [&[&str]; 2] = [
        &["checkout", "-q", "-b", "another"],
        &["checkout", "-q", "--detach"],
    ];
    for args in moves {
        let p = place("moved");
        p.git(args);
        p.write("deny.toml", "[bans]\n");
        p.refused("no longer on the job's own branch");
    }
    let p = place("off-base");
    let amend = [
        "commit",
        "-q",
        "--amend",
        "--allow-empty",
        "-m",
        "rewritten",
    ];
    p.git(&amend);
    let head = p.head();
    assert_eq!(p.commit(), Err(NotCommitted::OffBase), "a clean folder");
    p.write("deny.toml", "[bans]\n");
    assert_eq!(p.commit(), Err(NotCommitted::OffBase));
    assert_eq!(p.head(), head);
    let p = place("no-base");
    p.write("deny.toml", "[bans]\n");
    assert!(matches!(p.commit_from(None), Err(NotCommitted::Refused(_))));
    assert_eq!(p.head(), p.base);
}

#[test]
fn a_folder_that_points_at_another_repository_is_not_committed() {
    let p = place("pointer");
    let other = Repo::new("commit-other");
    git(&other.project, &["checkout", "-q", "-b", BRANCH]);
    let before = git(&other.project, &["rev-parse", "HEAD"]);
    let pointer = format!("gitdir: {}\n", other.project.join(".git").display());
    std::fs::write(p.repo.folder.join(".git"), pointer).unwrap();
    p.write("deny.toml", "[bans]\n");
    let work = Work {
        project: &p.repo.project,
        folder: &p.repo.folder,
        branch: BRANCH,
        base: Some(&before),
        message: "upgrade rust.rustfmt",
    };
    let nowhere = p.repo.project.join("no.gitconfig");
    let env: [(&str, &OsStr); 2] = [
        ("HOME", p.repo.project.as_os_str()),
        ("GIT_CONFIG_GLOBAL", nowhere.as_os_str()),
    ];
    let said = commit(&work, &env);
    assert!(matches!(said, Err(NotCommitted::Refused(_))), "{said:?}");
    assert_eq!(git(&other.project, &["rev-parse", "HEAD"]), before);
}

#[test]
fn a_change_too_big_to_check_is_not_committed() {
    let p = place("big");
    p.write("big.txt", &"0123456789abcde\n".repeat(OUTPUT_MAX / 16 + 1));
    p.refused("too big");
}

#[test]
fn a_commit_git_could_not_make_can_be_tried_again() {
    let p = place("locked");
    p.write("deny.toml", "[bans]\n");
    let lock = PathBuf::from(p.git(&["rev-parse", "--git-path", "index.lock"]));
    std::fs::write(&lock, "").unwrap();
    let said = p.commit();
    assert!(matches!(said, Err(NotCommitted::Unsaved(_))), "{said:?}");
    assert_eq!(p.head(), p.base);
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(p.commit(), Ok(()));
    assert_ne!(p.head(), p.base);
}
