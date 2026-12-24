use super::*;
use crate::shell_loose::steps;
use crate::shell_reads::only_looks;

struct Site {
    _root: tempfile::TempDir,
    folder: PathBuf,
    place: Place,
}

fn site(files: &[&str]) -> Site {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().canonicalize().unwrap();
    let folder = base.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(base.join("private.txt"), "x").unwrap();
    for file in files {
        let path = folder.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x\n").unwrap();
    }
    let place = Place::new(&folder, &[], &[], None);
    Site {
        _root: root,
        folder,
        place,
    }
}

impl Site {
    fn all(&self, commands: &[&str], free: bool) {
        for command in commands {
            let steps = steps(command, Some(&self.folder)).unwrap();
            let printed = Printed::by(&steps, &self.place);
            let looks = only_looks(&steps, &self.place, &printed);
            assert_eq!(looks, free, "{command}");
        }
    }
}

fn found(site: &Site, command: &str) -> (Option<String>, bool) {
    let steps = steps(command, Some(&site.folder)).unwrap();
    let printed = Printed::by(&steps, &site.place);
    (printed.secret(), printed.unsure)
}

const TREE: &[&str] = &[
    "grep -rn x .",
    "grep -Rn x",
    "grep --recursive x .",
    "grep -d recurse x .",
    "rg --hidden x",
    "rg -uu x .",
    "rg -. x",
    "rg --no-ignore x",
    "diff -r . src",
];
const LEVEL: &[&str] = &["cat .e*", "cat .en?", "head -5 .[a-z]*", "sed -n 1,5p .e*"];
const NAMED: &[&str] = &[
    "ls -la",
    "ls .e*",
    "find . -name '*.rs'",
    "grep -rn x src",
    "cat src/*.rs",
    "wc -l *",
    "git status",
    "git log --oneline",
    "git diff --stat",
];

#[test]
fn a_tree_without_secrets_may_be_printed() {
    let site = site(&["src/a.rs", "a.txt", ".hidden", ".env.example.dist/x"]);
    std::fs::remove_dir_all(site.folder.join(".env.example.dist")).unwrap();
    for commands in [TREE, LEVEL, NAMED] {
        site.all(commands, true);
    }
    site.all(&["rg x", "git diff", "git show", "git grep x"], true);
}

#[test]
fn a_file_with_a_secret_name_sends_what_would_print_it_to_the_reviewer() {
    let site = site(&["src/a.rs", "a.txt", ".env", ".gitignore"]);
    std::fs::write(site.folder.join(".gitignore"), ".env\n").unwrap();
    site.all(TREE, false);
    site.all(LEVEL, false);
    site.all(NAMED, true);
    site.all(&["rg x", "git diff", "git show", "git grep x"], true);
}

#[test]
fn a_secret_that_git_may_hold_is_never_free_to_print() {
    let site = site(&["src/a.rs", "deploy/server.pem"]);
    site.all(
        &[
            "rg x",
            "git diff",
            "git show HEAD~1",
            "git log -p",
            "git log --patch -2",
            "git grep x",
            "cat */*",
            "cat deploy/*",
        ],
        false,
    );
    site.all(&["rg x src", "cat src/*", "git log --stat"], true);
}

#[test]
fn a_link_that_leaves_the_project_and_a_huge_tree_are_not_free() {
    let site = site(&["src/a.rs", "data/a.txt"]);
    let private = site.folder.with_file_name("private.txt");
    std::os::unix::fs::symlink(private, site.folder.join("data/link.txt")).unwrap();
    site.all(&["cat data/*", "grep -rn x .", "grep -rn x data"], false);
    site.all(
        &[
            "cat src/*",
            "grep -rn x src",
            "ls data",
            "git diff",
            "git show",
        ],
        true,
    );
    let many = site.folder.join("many");
    std::fs::create_dir(&many).unwrap();
    for n in 0..ENTRIES_MAX {
        std::fs::File::create(many.join(n.to_string())).unwrap();
    }
    site.all(&["grep -rn x many"], false);
}

#[test]
fn the_secret_file_a_command_may_print_is_named() {
    let site = site(&["src/a.rs", "deploy/keys/server.pem"]);
    let pem = Some("deploy/keys/server.pem".to_string());
    for command in [
        "grep -rn x . | head -5",
        "cat deploy/*/*",
        "find . -type f -exec cat {} +",
        "git ls-files | xargs cat",
        "for d in src deploy; do grep -rn x $d; done",
        "python3 job.py; rg x",
        "cd deploy && grep -rn x .",
    ] {
        assert_eq!(found(&site, command), (pem.clone(), false), "{command}");
    }
    for command in ["grep -rn x src", "cat src/a.rs", "ls -R", "python3 job.py"] {
        assert_eq!(found(&site, command), (None, false), "{command}");
    }
    assert_eq!(found(&site, "cd $X && grep -rn x ."), (None, true));
}

#[test]
fn many_searches_share_one_limit() {
    let site = site(&["src/a.rs"]);
    let few: String = "grep -rn x src; ".repeat(20);
    assert_eq!(found(&site, &few), (None, false));
    let many: String = "grep -rn x src; ".repeat(ENTRIES_MAX / 2 + 1);
    assert_eq!(found(&site, &many), (None, true));
}
