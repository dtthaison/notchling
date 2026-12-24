use crate::auto_hard_ask::{forms, path_ask, GIT_SETTINGS, SECRET_READ};
use crate::auto_shell::{DELETES, NOT_PLAIN, THROWS};
use crate::shell_confined::{ask, runs, Place};
use crate::shell_look_tests::{site, Site};
use crate::shell_loose::steps;
use std::os::unix::fs::symlink;
use std::time::{Duration, Instant};

const AGENTS: &str = "changes an agent's or the system's own settings";
const AT_ONCE: Duration = Duration::from_secs(2);

fn put(site: &Site, file: &str, text: &str) {
    let path = site.folder.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn decides(site: &Site, command: &str) -> Option<&'static str> {
    match steps(command, Some(&site.folder)) {
        Some(steps) => {
            ask(&steps, &site.place).or_else(|| crate::shell_hard::ask(command, Some(&site.folder)))
        }
        None => Some(NOT_PLAIN),
    }
}

fn each_decided(site: &Site, cases: &[(&str, &'static str)]) {
    let wrong: Vec<_> = cases
        .iter()
        .filter(|(command, why)| decides(site, command) != Some(*why))
        .collect();
    assert!(wrong.is_empty(), "not decided: {wrong:?}");
}

#[test]
fn an_edit_below_a_git_folder_is_the_users_to_decide() {
    let site = site();
    for path in [
        ".git",
        ".git/commondir",
        ".git/config.worktree",
        ".git/modules/dep/config",
        ".git/info/exclude",
        "sub/.GIT/objects/x",
        "a/b/.git",
    ] {
        assert_eq!(
            path_ask(Some(&site.folder), path),
            Some(GIT_SETTINGS),
            "{path}"
        );
    }
    for path in [".gitignore", "src/a.git", ".github-notes/a.txt"] {
        assert_eq!(path_ask(Some(&site.folder), path), None, "{path}");
    }
    each_decided(
        &site,
        &[
            ("echo x > .git/commondir", GIT_SETTINGS),
            ("tee .git/modules/dep/config < a.txt", GIT_SETTINGS),
            ("cp a.txt .git/config.worktree", GIT_SETTINGS),
        ],
    );
}

#[test]
fn git_is_not_free_where_its_folder_holds_commondir() {
    let site = site();
    site.all_free(&["git status", "git log --oneline"]);
    put(&site, ".git/commondir", "../c\n");
    site.none_free(&["git status", "git log --oneline", "git diff --stat"]);
}

#[test]
fn a_real_worktree_stays_free_and_a_made_up_one_is_not() {
    let mut site = site();
    site.git("worktree add -q ../wt -b wt");
    let main = site.folder.clone();
    let tree = main.with_file_name("wt");
    site.place = Place::new(&tree, &[], &[], None);
    site.folder = tree.clone();
    assert!(site.free("git status"));
    assert!(site.free("git log --oneline"));
    let shared = main.join(".git/worktrees/wt/commondir");
    std::fs::write(&shared, "../../../elsewhere\n").unwrap();
    std::fs::create_dir_all(main.join("elsewhere")).unwrap();
    assert!(!site.free("git status"));
    let made = main.with_file_name("made");
    std::fs::create_dir_all(made.join("worktrees/x")).unwrap();
    std::fs::write(made.join("worktrees/x/commondir"), "../..\n").unwrap();
    let dot = format!("gitdir: {}\n", made.join("worktrees/x").display());
    std::fs::write(tree.join(".git"), dot).unwrap();
    assert!(!site.free("git status"));
}

#[test]
fn describe_is_not_free_beside_a_submodule() {
    let site = site();
    site.all_free(&["git describe --always --dirty"]);
    site.git("update-index --add --cacheinfo 160000,0123456789012345678901234567890123456789,dep");
    site.none_free(&[
        "git describe --always --dirty",
        "git describe --always --broken",
        "git -C src describe --tags",
    ]);
}

#[test]
fn rg_takes_every_glob_before_every_iglob() {
    site().none_free(&[
        "rg --iglob .env -g '!.env' . .",
        "rg --iglob=.env --glob='!.env' -e . .",
    ]);
}

#[test]
fn a_link_in_the_path_read_as_text_is_followed() {
    let site = site();
    std::fs::create_dir_all(site.folder.join("src/deep")).unwrap();
    std::fs::create_dir_all(site.folder.join(".claude")).unwrap();
    symlink("src/deep", site.folder.join("d")).unwrap();
    symlink(".claude", site.folder.join("y")).unwrap();
    assert_eq!(path_ask(Some(&site.folder), "d/../y/a"), Some(AGENTS));
}

#[test]
fn a_backslash_in_a_name_is_part_of_the_links_name() {
    let site = site();
    std::fs::create_dir_all(site.folder.join(".claude")).unwrap();
    symlink(".claude", site.folder.join("x\\y")).unwrap();
    let given = "x\\y/settings.json";
    assert_eq!(path_ask(Some(&site.folder), given), Some(AGENTS));
    assert!(forms(Some(&site.folder), given)[2].ends_with(".claude/settings.json"));
}

#[test]
fn a_long_command_is_turned_down_before_it_is_read() {
    let site = site();
    let names: String = (0..20_000).map(|n| format!("a{n}=;")).collect();
    let value = "x".repeat(16_000);
    for command in [
        format!("{names}echo $a0"),
        format!("x={value}; echo{}", " $x".repeat(19_000)),
        format!("x={value}; echo{}", " $x".repeat(5_000)),
    ] {
        let started = Instant::now();
        assert_eq!(decides(&site, &command), Some(NOT_PLAIN));
        assert_eq!(
            crate::auto_shell::ask(&command, Some(&site.folder)),
            Some(NOT_PLAIN)
        );
        assert!(started.elapsed() < AT_ONCE, "{:?}", started.elapsed());
    }
}

#[test]
fn a_disguised_secret_read_is_the_users_to_decide() {
    let many: Vec<String> = (0..25).map(|n| format!("a{n}")).collect();
    let many = format!("for f in {} .env; do cat $f; done", many.join(" "));
    let site = site();
    each_decided(
        &site,
        &[
            ("echo `: # '` ; cat .env ; echo '`' # '", SECRET_READ),
            ("cat <<$'E'\nE\ncat .env\n$E", SECRET_READ),
            ("cat $\".env\"", SECRET_READ),
            ("f=a.txt; f=.env :; cat $f", SECRET_READ),
            ("f=a.txt; f[0]=.env; cat $f", SECRET_READ),
            ("f=a.txt; printf -vf .env; cat $f", SECRET_READ),
            ("f=a.txt; printf '%s%n' .env f; cat $f", SECRET_READ),
            (
                "for a in a b c d e f g; do for b in h i j k l m .env; do cat $a $b; done; done",
                SECRET_READ,
            ),
            (&many, SECRET_READ),
            ("cat $\".claude/made-up\"", AGENTS),
        ],
    );
}

#[test]
fn a_disguised_removal_is_the_users_to_decide() {
    let site = site();
    each_decided(
        &site,
        &[
            ("rm $\"--help\" made-up", DELETES),
            ("rm $'--help\\0' made-up", DELETES),
            ("rm $(made-up-tool) made-up", DELETES),
            ("rm $made_up made-up", DELETES),
            ("d=made-a; d=made-b :; rm $d", DELETES),
            ("d=made-a; d[0]=made-b; rm $d", DELETES),
            ("d=made-a; printf -vd made-b; rm $d", DELETES),
            ("ln -s ../src build/l; rm build/l/made-up", DELETES),
            ("mv src build/l && rm build/l/made-up", DELETES),
            ("rm build/*/made-up", DELETES),
            ("alias c*\nrm made-up", DELETES),
            ("export BASH_ENV=e.sh; rm made-up", DELETES),
            ("echo `: \"\"`; echo git reset --hard", THROWS),
        ],
    );
}

#[test]
fn a_hard_command_with_nothing_to_lose_is_left_to_the_reviewer() {
    let site = site();
    let hard = [
        "echo `date '+%s'`",
        "cat $\"a.txt\"",
        "IFS=,; f=a.txt; cat $f",
        "printf -v made x; cat a.txt",
        "cat <<$'E'\nx\n$E",
    ];
    site.none_free(&hard);
    for command in hard {
        assert_eq!(decides(&site, command), None, "{command}");
    }
}

#[test]
fn ordinary_commands_stay_as_they_were() {
    let site = site();
    site.all_free(&[
        "grep -n 'x$' a.txt",
        "grep -n \"x$\" a.txt",
        "echo \"cost: $\"",
        "printf '%s\\n' a",
    ]);
    for command in [
        "mv b.txt docs/b.txt",
        "rm made-up && mv a.txt made-up",
        "rm \"$made\" made-up",
    ] {
        assert_eq!(decides(&site, command), None, "{command}");
    }
}

#[test]
fn a_file_an_export_preloads_is_shown() {
    let site = site();
    put(&site, "e.sh", "true\n");
    for command in [
        "export BASH_ENV=e.sh; bash -c :",
        "declare -x BASH_ENV=e.sh",
        "readonly ENV=e.sh",
    ] {
        let found = runs(
            &steps(command, Some(&site.folder)).unwrap(),
            Some(&site.folder),
        );
        assert!(
            found.iter().any(|run| run.path.ends_with("e.sh")),
            "{command}"
        );
        site.none_free(&[command]);
    }
}
