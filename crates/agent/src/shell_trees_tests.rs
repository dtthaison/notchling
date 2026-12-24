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
            let looks = only_looks(command, &steps, &self.place, &printed);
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
    "grep -Rn x .",
    "grep -rn x",
    "grep --recursive x .",
    "grep -d recurse x .",
    "rg --hidden x",
    "rg -uu x .",
    "rg -. x",
    "rg --no-ignore x",
    "diff -r . src",
];
const LEVEL: &[&str] = &["cat .e*", "cat .en?", "head -5 .e[a-z]*", "sed -n 1,5p .e*"];
const NAMED: &[&str] = &[
    "ls -la",
    "ls .e*",
    "find . -name '*.rs'",
    "grep -rn x src",
    "cat src/*.rs",
    "cat *",
    "cat */*",
    "grep -n x *",
    "wc -l *",
];

#[test]
fn a_tree_without_secrets_may_be_printed() {
    let site = site(&["src/a.rs", "a.txt", ".hidden", ".env.example.dist/x"]);
    std::fs::remove_dir_all(site.folder.join(".env.example.dist")).unwrap();
    for commands in [TREE, LEVEL, NAMED] {
        site.all(commands, true);
    }
    site.all(&["rg x"], true);
}

#[test]
fn a_file_with_a_secret_name_sends_what_would_print_it_to_the_reviewer() {
    let site = site(&["src/a.rs", "a.txt", ".env", ".gitignore"]);
    std::fs::write(site.folder.join(".gitignore"), ".env\n").unwrap();
    site.all(TREE, false);
    site.all(LEVEL, false);
    site.all(NAMED, true);
    site.all(&["rg x"], true);
    std::fs::write(site.folder.join(".rgignore"), "!.env\n").unwrap();
    site.all(&["rg x"], false);
    std::fs::remove_file(site.folder.join(".rgignore")).unwrap();
    std::fs::write(site.folder.join("server.pem"), "x\n").unwrap();
    std::fs::write(site.folder.join(".ignore"), "server.pem\n").unwrap();
    site.all(&["rg x"], true);
    std::fs::write(site.folder.join(".rgignore"), "!server.pem\n").unwrap();
    site.all(&["rg x"], false);
}

#[test]
fn a_search_is_judged_by_the_files_it_can_reach() {
    let site = site(&[
        "src/a.rs",
        ".env",
        ".hidden",
        "keys/server.pem",
        ".git/HEAD",
    ]);
    let free = [
        "rg x",
        "rg x -g '*.rs'",
        "rg -g '!keys' x",
        "rg --glob='*.{rs,md}' x",
        "rg --hidden -g '*.rs' x",
        "rg -uu -g '*.rs' x",
        "grep -rn x . --include='*.rs'",
        "grep -rn --include='*.rs' --include '*.md' x .",
        "grep -rn --include='*.rs' --exclude='a*' x .",
        "grep -rn --exclude-dir=.git --include='*.rs' x .",
    ];
    std::fs::write(site.folder.join(".gitignore"), "keys\n").unwrap();
    site.all(&free, true);
    let ignored = "rg --hidden x";
    site.all(&[ignored], false);
    std::fs::write(site.folder.join(".gitignore"), "keys\n.env\n").unwrap();
    site.all(&[ignored, "rg -. x"], true);
    site.all(
        &[
            "rg -uu x",
            "rg -u x",
            "rg -g '.env' x",
            "rg -g '*' --hidden x",
            "rg --iglob '!*.PEM' -u x",
            "rg --glob='.*' x",
            "rg -g '!*.rs' -uu x",
            "grep -rn --exclude='*.o' --include='*.rs' x .",
            "grep -rn --include='*' x .",
            "grep -rn --include='*v' x .",
            "grep -rn --include='s*' x keys",
            "grep -rn --include='keys/*' x .",
            "grep -rn --exclude='*.rs' x .",
        ],
        false,
    );
    std::fs::write(site.folder.join(".gitignore"), ".env\n").unwrap();
    site.all(&["rg x", "rg -g '*.pem' x", "rg --iglob '*.PEM' x"], false);
    site.all(&["rg -g '!*.pem' x", "rg -g '*.rs' -g '*.md' x"], true);
}

#[test]
fn only_what_a_wildcard_can_name_is_looked_at() {
    let site = site(&["a.txt", "notes.pem.md", "server.pem", ".env", "src/a.rs"]);
    site.all(&["cat *.txt", "cat a*", "cat n*.md", "cat ?.txt"], true);
    site.all(
        &[
            "cat *",
            "cat s*",
            "cat *.pem",
            "cat *.PEM",
            "cat ??????.pem",
            "cat [a-z]*",
            "cat *[a-z]",
            "cat server.p[e]m",
            "cat .*",
            "cat .e*",
            "cat .[a-z]nv",
            "cat ./.e*",
            "cat *//.e*",
        ],
        false,
    );
}

#[test]
fn a_secret_in_plain_sight_is_never_free_to_print() {
    let site = site(&["src/a.rs", "deploy/server.pem"]);
    site.all(&["rg x", "cat */*", "cat deploy/*", "rg x deploy"], false);
    site.all(&["rg x src", "cat src/*", "ls deploy/*"], true);
}

#[test]
fn a_link_that_leaves_the_project_and_a_huge_tree_are_not_free() {
    let site = site(&["src/a.rs", "data/a.txt"]);
    let private = site.folder.with_file_name("private.txt");
    std::os::unix::fs::symlink(private, site.folder.join("data/link.txt")).unwrap();
    site.all(&["cat data/*", "grep -Rn x .", "grep -RSn x data"], false);
    site.all(
        &["grep -rn x .", "grep -rn x data", "rg x", "rg x data"],
        true,
    );
    site.all(&["cat src/*", "grep -rn x src", "ls data"], true);
    std::os::unix::fs::symlink(site.folder.join("data"), site.folder.join("more")).unwrap();
    site.all(&["cat src/* more/a.txt", "ls *"], true);
    site.all(&["cat */a.txt", "grep -Rn x src more"], false);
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
