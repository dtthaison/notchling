use crate::auto_hard_ask::{forms, path_ask, GIT_SETTINGS, SECRET_READ};
use crate::auto_shell::{DELETES, NOT_PLAIN, THROWS};
use crate::shell_confined::{ask, runs, Place};
use crate::shell_look_tests::{site, Site};
use crate::shell_loose::steps;
use std::os::unix::fs::symlink;
use std::time::{Duration, Instant};

const AGENTS: &str = "changes an agent's or the system's own settings";
const AT_ONCE: Duration = Duration::from_secs(20);

fn put(site: &Site, file: &str, text: &str) {
    let path = site.folder.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn decides(site: &Site, command: &str) -> Option<&'static str> {
    match steps(command, Some(&site.folder)) {
        Some(steps) => {
            let hard = || crate::shell_hard::ask(command, Some(&site.folder));
            let loses = || crate::shell_lost::ask(&steps, &site.place, true);
            ask(&steps, &site.place).or_else(hard).or_else(loses)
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
    for command in ["mv b.txt docs/b.txt", "rm made-up && mv a.txt made-up"] {
        assert_eq!(decides(&site, command), None, "{command}");
    }
    let named = "rm \"$made\" made-up";
    assert_eq!(decides(&site, named), Some(crate::shell_lost::LOSES));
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

#[test]
fn a_loop_sets_its_variable_unseen_and_is_never_free() {
    let site = site();
    let loops = [
        "for PATH in bin\ndo\nls\ndone",
        "for PATH in .venv/bin\ndo\npip3 --version\ndone",
        "for HOME in src\ndo\nls\ndone",
        "for x in a b; ls",
        "if true; then for PATH in bin\ndo\nls\ndone\nfi",
        "fo\\\nr PATH in bin\ndo\nls\ndone",
        "select PATH in bin\ndo\nls\ndone",
        "in\nls",
    ];
    site.none_free(&loops);
    for command in loops {
        assert_eq!(decides(&site, command), None, "{command:?}");
    }
    site.none_free(&[
        "read PATH < a.txt; ls",
        "while\nread PATH\ndo\nls\ndone < a.txt",
        "getopts a PATH; ls",
        "until\nPATH=bin\ndo\nls\ndone",
        "function f\nfor PATH in bin\ndo\nls\ndone",
        "case a in a) PATH=bin;; esac; ls",
    ]);
}

#[test]
fn a_removal_beside_a_move_asks_only_for_what_was_moved_there() {
    let site = site();
    for command in [
        "sed 's/a/b/' a.txt > a.tmp && mv a.tmp a.txt && rm b.bak",
        "mv a.txt b.txt && rm made-up",
        "ln -s ../src made-up && rm made-up.old",
        "mv a.tmp a.txt && rm *.bak",
        "mv src/a.rs build/a.rs && rm build/*.txt",
        "mv a.txt docs/a.txt && cd src && rm made-up",
    ] {
        assert_eq!(decides(&site, command), None, "{command}");
    }
    each_decided(
        &site,
        &[
            ("mv src/a.rs build/x && rm build/x", DELETES),
            ("mv src/a.rs build && rm build/a.rs", DELETES),
            ("mv src/a.rs build/a.rs && rm build/*.rs", DELETES),
            ("mv src/a.rs build/a.rs && rm build/*", DELETES),
            ("mv src build/l && cd build && rm l/a.rs", DELETES),
            ("cd build && ln -s ../src && rm src/a.rs", DELETES),
            ("mv src build/l && rm build/l/../made-up", DELETES),
            ("ln -s ../src build/l && rm BUILD/L/made-up", DELETES),
            ("mv a.txt \"$made\" && rm made-up", DELETES),
            ("mv src build/l && cd \"$made\" && rm made-up", DELETES),
            ("mv src build/l && rm \"$made\"", DELETES),
            ("mv src build/l && made-up-tool | xargs rm", DELETES),
            ("mv src build/l && cd build/l && rm a.rs", DELETES),
            ("mv a.txt build/a.txt && p='build/*' && rm $p", DELETES),
        ],
    );
}

#[test]
fn a_setting_that_loads_no_file_is_not_a_preload() {
    let site = site();
    for command in [
        "export NODE_OPTIONS=--max-old-space-size=4096; echo .env",
        "export NODE_OPTIONS=\"$NODE_OPTIONS --no-warnings\"; echo .env",
        "export ENV=production; echo .env",
        "declare -x ENV=staging; echo .env",
    ] {
        assert_eq!(decides(&site, command), None, "{command}");
    }
    each_decided(
        &site,
        &[
            (
                "export NODE_OPTIONS='--require ./x.js'; echo .env",
                SECRET_READ,
            ),
            ("export NODE_OPTIONS=--import=tsx; echo .env", SECRET_READ),
            (
                "export NODE_OPTIONS=\"-r dotenv/config\"; echo .env",
                SECRET_READ,
            ),
            ("export NODE_OPTIONS+=' --loader x'; echo .env", SECRET_READ),
            (
                "export NODE_OPTIONS=--openssl-config=./x; echo .env",
                SECRET_READ,
            ),
            ("export NODE_OPTIONS=$made; echo .env", SECRET_READ),
            (
                "export NODE_OPTIONS=\"$NODE_OPTIONS_MORE\"; echo .env",
                SECRET_READ,
            ),
            ("export NODE_OPTIONS; echo .env", SECRET_READ),
            ("export ENV=./e.sh; echo .env", SECRET_READ),
            ("readonly ENV=e.sh; echo .env", SECRET_READ),
        ],
    );
}

#[test]
fn removing_a_lock_git_left_is_not_a_change_of_its_settings() {
    let site = site();
    for command in ["rm .git/index.lock", "unlink .git/HEAD.lock"] {
        assert_eq!(decides(&site, command), None, "{command}");
        let exact = crate::auto_shell::ask(command, Some(&site.folder));
        assert_eq!(exact, None, "{command}");
    }
    put(&site, ".git/config.bak", "x\n");
    symlink("config", site.folder.join(".git/made.lock")).unwrap();
    each_decided(
        &site,
        &[
            ("rm .git/config", GIT_SETTINGS),
            ("rm .git/hooks/pre-commit", GIT_SETTINGS),
            ("rm .git/refs/heads/main.lock", GIT_SETTINGS),
            ("rm .git/index.lock .git/config", GIT_SETTINGS),
            ("rm .git/made.lock", GIT_SETTINGS),
            ("rm .git/$made.lock", GIT_SETTINGS),
            ("echo x > .git/index.lock", GIT_SETTINGS),
        ],
    );
}

#[test]
fn ifs_set_for_one_read_and_a_delimiter_hide_nothing() {
    let site = site();
    for command in [
        "while IFS=, read -r id_user name; do echo \"$name\"; done < a.txt",
        "IFS=: read -r id_user < a.txt",
        "IFS=\"|\" read -r id_user < a.txt",
        "IFS=' ' read -r id_user < a.txt",
        "IFS= read -r id_user < a.txt",
        "echo `date '+%s'`; cut --delimiter=, -f1 a.txt",
    ] {
        assert_eq!(decides(&site, command), None, "{command}");
    }
    each_decided(
        &site,
        &[
            ("export IFS=, read; echo .env", SECRET_READ),
            ("export a=\\; IFS=, read; echo .env", SECRET_READ),
            (": ${IFS=, read}; echo .env", SECRET_READ),
            ("IFS=, ; echo .env", SECRET_READ),
            ("IFS=, read x; old=$IFS; echo .env", SECRET_READ),
            ("echo `date '+%s'`; made-up-tool --delete a.txt", DELETES),
        ],
    );
}

#[test]
fn a_removal_that_walks_folders_takes_them_whole() {
    let takes = |words: &[&str]| {
        let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
        crate::shell_hard::takes_whole_folders(&words)
    };
    assert!(takes(&["rm", "-r", "made-up"]));
    assert!(takes(&["rm", "-fR", "made-up"]));
    assert!(takes(&["rm", "--recursive", "made-up"]));
    assert!(takes(&["find", "made-up"]));
    assert!(takes(&["git", "clean"]));
    assert!(!takes(&["rm", "made-up"]));
    assert!(!takes(&["unlink", "made-up"]));
}
