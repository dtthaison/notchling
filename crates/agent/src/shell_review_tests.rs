use crate::auto_hard_ask::SECRET_READ;
use crate::auto_shell::NOT_PLAIN;
use crate::shell_confined::{ask, runs};
use crate::shell_look_tests::{site, Site, MARK};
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
    let scratch = site.folder.with_file_name("scratch");
    let command = command.replace("SCRATCH", &scratch.to_string_lossy());
    match steps(&command, Some(&site.folder)) {
        Some(steps) => ask(&steps, &site.place),
        None => Some(NOT_PLAIN),
    }
}

fn all_decided(site: &Site, commands: &[&str], why: Option<&str>) {
    for command in commands {
        assert_eq!(decides(site, command), why, "{command:?}");
    }
}

fn run_names(site: &Site, command: &str) -> Vec<String> {
    let steps = steps(command, Some(&site.folder)).unwrap();
    let mut names: Vec<String> = runs(&steps, Some(&site.folder))
        .into_iter()
        .filter(|run| run.path.is_file())
        .map(|run| {
            let below = run.path.strip_prefix(&site.folder);
            below.unwrap_or(&run.path).display().to_string()
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn a_folder_that_holds_a_head_may_be_a_repository() {
    let site = site();
    put(&site, "sub/HEAD", "ref: refs/heads/main\n");
    put(&site, "sub/commondir", "c\n");
    site.none_free(&[
        "git -C sub status",
        "cd sub && git log --oneline",
        "git -C sub ls-files",
    ]);
    put(&site, "sub/deep/a.rs", "x\n");
    site.none_free(&["git -C sub/deep status"]);
    site.all_free(&["git status", "git -C src status"]);
    put(&site, "HEAD", "x\n");
    site.none_free(&["git status", "git -C src status"]);
}

#[test]
fn a_printf_that_may_set_a_variable_is_never_free() {
    let site = site();
    site.none_free(&[
        "printf '%n' PATH; ls",
        "printf 'ab%5n' PATH",
        "printf '%s%n' x PATH",
        "printf '%ln' X",
        "printf '%*d' 1 2",
        "printf '%' x",
        "printf * PATH",
    ]);
    site.all_free(&[
        "printf '%s\\n' a b",
        "printf '%5.2f%%\\n' 1",
        "printf '%-10s|%+d|%#x %03o\\n' a 1 2 3",
        "printf '%c%b%q%e%g' a b c 1 2 || true",
        "printf 'no conversions\\n'",
    ]);
}

#[test]
fn a_link_is_followed_before_the_dots_that_come_after_it() {
    let site = site();
    symlink(".", site.folder.join("l")).unwrap();
    site.none_free(&[
        "cat l/../private.txt",
        "head -1 l/../private.txt",
        "cat l/../*",
        "ls l/..",
        "grep -r TOKEN l/..",
        "git -C l/.. status",
    ]);
    site.all_free(&["cat l/a.txt", "cat src/../a.txt"]);
}

#[test]
fn a_path_through_a_link_and_dots_is_judged_where_it_leads() {
    let site = site();
    let scratch = site.folder.with_file_name("scratch");
    std::fs::create_dir_all(site.folder.join(".claude/deep")).unwrap();
    symlink(site.folder.join(".claude/deep"), scratch.join("l")).unwrap();
    all_decided(
        &site,
        &[
            "tee SCRATCH/l/../a < a.txt",
            "echo x > SCRATCH/l/../a",
            "env -C SCRATCH/l/.. tee a < a.txt",
        ],
        Some(AGENTS),
    );
    std::fs::create_dir_all(site.folder.join("src/deep")).unwrap();
    symlink("src/deep", site.folder.join("d")).unwrap();
    put(&site, "src/x.sh", "true\n");
    put(&site, "x.sh", "true\n");
    assert_eq!(run_names(&site, "bash d/../x.sh"), ["src/x.sh"]);
}

#[test]
fn git_reads_dots_as_text_so_both_places_count() {
    let site = site();
    put(&site, "keys/server.pem", "a\n");
    put(&site, "src/keys/a.txt", "a\n");
    std::fs::create_dir_all(site.folder.join("src/deep")).unwrap();
    symlink("src/deep", site.folder.join("d")).unwrap();
    site.git("add keys src/keys");
    site.git("commit -q -m keys");
    put(&site, "keys/server.pem", &format!("{MARK}\n"));
    site.none_free(&["git diff -- d/../keys", "git diff HEAD -- d/../keys"]);
}

#[test]
fn a_folder_given_to_diff_is_looked_through() {
    let site = site();
    site.none_free(&[
        "diff -N docs .",
        "diff docs .",
        "diff . docs",
        "diff -N d* .",
    ]);
    site.all_free(&["diff docs src", "diff a.txt b.txt", "diff -r docs src"]);
    put(&site, "docs/.env", &format!("TOKEN={MARK}\n"));
    site.none_free(&["diff docs src", "diff -N do* a.txt", "diff -N */ a.txt"]);
}

#[test]
fn only_the_searchs_own_options_narrow_what_it_prints() {
    let site = site();
    site.none_free(&[
        "rg -uu '-eg|.' .",
        "grep -r -e --include=x.rs -e . .",
        "rg -uu -e -g*.rs .",
        "grep -r --exclude-dir --include=x.rs . .",
    ]);
    site.all_free(&[
        "grep -rn --include='*.rs' -e main src",
        "rg -g '*.rs' -e main",
    ]);
}

#[test]
fn a_carriage_return_is_part_of_its_word() {
    let site = site();
    all_decided(
        &site,
        &["echo a\r#; cat .env", "echo a \r#; cat .env"],
        Some(SECRET_READ),
    );
}

#[test]
fn a_backtick_inside_backticks_is_read() {
    all_decided(
        &site(),
        &[
            "echo `echo \\`cat .env\\``",
            "echo \"`echo \\`cat .env\\``\"",
            "echo \"`cat \\\".env\\\"`\"",
            "cat <<E\n`echo \\`cat .env\\``\nE",
        ],
        Some(SECRET_READ),
    );
}

#[test]
fn an_escaped_or_quoted_character_belongs_to_the_delimiter() {
    all_decided(
        &site(),
        &[
            "cat <<E\\ F\nE F\ncat .env\nE",
            "cat <<\"E\\\"F\"\nE\"F\ncat .env\nE",
            "cat <<E\\;F\nE;F\ncat .env\nE",
        ],
        Some(SECRET_READ),
    );
}

#[test]
fn a_dollar_quoted_word_is_decoded() {
    let site = site();
    all_decided(
        &site,
        &[
            "cat $'.env'",
            "cat $'\\x2eenv'",
            "cat $'\\056env'",
            "cat $'.e\\x6ev'",
            "echo $(cat $'\\'' .env)",
        ],
        Some(SECRET_READ),
    );
    all_decided(&site, &["tee $'.claude/a' < a.txt"], Some(AGENTS));
    all_decided(
        &site,
        &["cat $'a.txt'", "cat $'it\\'s'", "echo $'\\u41' $'a\\0b'"],
        None,
    );
}

#[test]
fn a_command_that_defines_an_alias_cant_be_read() {
    all_decided(
        &site(),
        &[
            "alias cd=:\ncd /usr && tee .claude/a",
            "alias x=ls\nx a.txt",
            "command alias x=ls",
            "a='x=ls'; alias $a",
            "alias \"$(cat a.txt)\"",
        ],
        Some(NOT_PLAIN),
    );
    all_decided(&site(), &["alias", "alias ll", "unalias ll"], None);
}

#[test]
fn what_ifs_holds_splits_a_variable_too() {
    let site = site();
    all_decided(
        &site,
        &[
            "IFS=,; f=a,.env; cat $f",
            "export IFS=:; f=a:.env; cat $f",
            "IFS=, :; f=a,.env; cat $f",
            "IFS=x; f=ax.env; cat $f",
            ": ${IFS:=,}; f=a,.env; cat $f",
            "for IFS in ,; do f=a,.env; cat $f; done",
            "IFS=,; d=a,.env; for f in $d; do cat \"$f\"; done",
            "old=$IFS; IFS=,; f=a,.env; cat $f; IFS=$old",
        ],
        Some(SECRET_READ),
    );
    all_decided(
        &site,
        &["IFS=,; d=a,.claude/a; tee $d < a.txt"],
        Some(AGENTS),
    );
    all_decided(
        &site,
        &[
            "IFS=$(cat a.txt); cat a.txt",
            "IFS=$SOMETHING; cat a.txt",
            "read IFS < a.txt; cat a.txt",
            "printf -v IFS x; cat a.txt",
            "IFS+=,; cat a.txt",
        ],
        Some(NOT_PLAIN),
    );
    all_decided(
        &site,
        &[
            "while IFS= read -r line; do echo \"$line\"; done < a.txt",
            "IFS=, read -r a b < a.txt; cat a.txt",
            "IFS=$(cat a.txt) read -r a; cat a.txt",
            "IFS=$'\\n'; f=a.txt; cat $f",
            "old=$IFS; IFS=,; f=a.txt,b.txt; cat $f; IFS=$old",
        ],
        None,
    );
}

#[test]
fn the_words_one_command_can_stand_for_are_bounded() {
    let site = site();
    let numbered = |count: usize| {
        let words: Vec<String> = (0..count).map(|n| format!("a{n}")).collect();
        words.join(" ")
    };
    let same = vec!["x"; 65].join(" ");
    for command in [
        format!("sh -c 'cat $1' _ {same}"),
        format!("sh -c 'cat $@' _ {} .env", numbered(30)),
        format!("sh -c 'echo{}' _ {}", " $1".repeat(200), numbered(20)),
    ] {
        assert_eq!(decides(&site, &command), Some(NOT_PLAIN), "{command}");
    }
    for command in [
        format!("sh -c 'echo \"$1\" \"$@\"' _ {}", numbered(20)),
        "sh -c 'echo \"$1\"' _ a.txt".to_string(),
    ] {
        assert_eq!(decides(&site, &command), None, "{command}");
    }
    let started = Instant::now();
    let many = format!("sh -c 'echo{}' _ {}", " $1".repeat(2000), numbered(2000));
    assert_eq!(decides(&site, &many), Some(NOT_PLAIN));
    let assigned: String = (0..20_000).map(|n| format!("x={n}; ")).collect();
    decides(&site, &format!("{assigned}echo $x"));
    let long = format!("x=a; echo $x{}", " b".repeat(30_000));
    assert_eq!(decides(&site, &long), Some(NOT_PLAIN));
    assert!(started.elapsed() < AT_ONCE, "{:?}", started.elapsed());
}

#[test]
fn a_great_many_brace_marks_are_turned_down_at_once() {
    let site = site();
    let started = Instant::now();
    let commas = format!("echo {}", ",".repeat(200_000));
    assert_eq!(decides(&site, &commas), Some(NOT_PLAIN));
    assert!(started.elapsed() < AT_ONCE, "{:?}", started.elapsed());
}

#[test]
fn the_reviewer_is_shown_what_a_tool_runs() {
    let site = site();
    for file in [
        "cmd/x/main.go",
        "cmd/x/util.go",
        "cmd/x/util_test.go",
        "tests/t.py",
        "e.sh",
        "h.js",
        "app.js",
        "r.rb",
        "x.rb",
        "p.pm",
        "x.pl",
        "s.py",
        "x.py",
    ] {
        put(&site, file, "x\n");
    }
    let go = ["cmd/x/main.go", "cmd/x/util.go"];
    for (command, files) in [
        ("go run ./cmd/x", &go[..]),
        ("cd cmd/x && go run .", &go[..]),
        ("go run -race ./cmd/x -v", &go[..]),
        ("python3 -m pytest tests/t.py::one -q", &["tests/t.py"][..]),
        ("python3 -m unittest tests/t.py", &["tests/t.py"][..]),
        ("python3 -m unittest tests.t", &["tests/t.py"][..]),
        ("BASH_ENV=e.sh bash -c :", &["e.sh"][..]),
        ("env BASH_ENV=e.sh bash -c 'ls src'", &["e.sh"][..]),
        ("ENV=e.sh sh -c :", &["e.sh"][..]),
        (
            "NODE_OPTIONS=--require=./h.js node app.js",
            &["app.js", "h.js"][..],
        ),
        (
            "NODE_OPTIONS='--max-old-space-size=1 -r ./h.js' npm -v",
            &["h.js"][..],
        ),
        ("RUBYOPT=-r./r ruby x.rb", &["r.rb", "x.rb"][..]),
        ("PERL5OPT='-I. -Mp' perl x.pl", &["p.pm", "x.pl"][..]),
        ("PYTHONSTARTUP=s.py python3 x.py", &["s.py", "x.py"][..]),
    ] {
        assert_eq!(run_names(&site, command), files, "{command}");
    }
}

#[test]
fn git_is_not_free_where_it_would_run_inside_another_repository() {
    let site = site();
    site.all_free(&["git status", "git diff --stat"]);
    site.git("update-index --add --cacheinfo 160000,0123456789012345678901234567890123456789,dep");
    site.none_free(&[
        "git status",
        "git diff",
        "git diff --stat",
        "git diff a.txt",
        "git -C src status",
    ]);
    site.all_free(&["git log --oneline", "git ls-files"]);
}

#[test]
fn a_search_that_stays_free_beside_a_link_out_prints_nothing_of_it() {
    let site = site();
    put(&site, "data/a.txt", "x\n");
    let private = site.folder.with_file_name("private.txt");
    symlink(private, site.folder.join("data/link.txt")).unwrap();
    site.all_free(&[
        "grep -rn TOKEN data || true",
        "grep -rn x data",
        "rg TOKEN data || true",
    ]);
}

#[test]
fn a_wildcard_hands_rg_the_folders_it_would_have_ignored() {
    let site = site();
    std::fs::remove_file(site.folder.join("link.txt")).unwrap();
    put(&site, ".gitignore", ".env\ncerts/\n");
    put(&site, "certs/server.pem", MARK);
    site.all_free(&["rg KEY", "rg fn src/*.rs"]);
    site.none_free(&["rg BEGIN *", "rg BEGIN c*", "rg -g '!certs' BEGIN *"]);
    std::fs::create_dir_all(site.folder.join("packages/app")).unwrap();
    let link = site.folder.join("packages/app/certs");
    std::os::unix::fs::symlink("../../certs", link).unwrap();
    site.none_free(&["rg BEGIN packages/app/*", "rg BEGIN packages/app/c*"]);
}

#[test]
fn a_type_makes_rg_print_a_hidden_file() {
    let site = site();
    put(&site, ".env.yaml", MARK);
    site.all_free(&["rg KEY", "rg -T yaml KEY", "rg --files"]);
    site.none_free(&[
        "rg -t yaml KEY",
        "rg -tyaml KEY",
        "rg --type yaml KEY",
        "rg --type=yaml KEY",
        "rg -g '*.yaml' KEY",
        "rg --type-add 'made:*.yaml' -t made KEY",
    ]);
}
