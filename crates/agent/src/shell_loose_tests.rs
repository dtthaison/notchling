use super::*;

fn read_at(command: &str, folder: &Path) -> Vec<String> {
    let shown = |step: Step| {
        let mut text = step.cmd.words.join(" ");
        if step.many {
            text.push_str(" [many]");
        }
        if let Some(input) = step.input {
            text.push_str(&format!(" [input {}]", input.body.is_some()));
        }
        let text = text.replace('\u{1}', "nl-").replace('\u{2}', "|");
        let below = |dir: &Path| dir.strip_prefix(folder).map(Path::to_path_buf);
        match step.dir {
            Some(dir) if dir == folder => text,
            Some(dir) => format!("{}: {text}", below(&dir).unwrap_or(dir).display()),
            None => format!("?: {text}"),
        }
    };
    let steps = steps(command, Some(folder)).unwrap_or_else(|| panic!("not read: {command}"));
    let steps = steps.into_iter().map(shown);
    steps.filter(|step| !step.is_empty()).collect()
}

fn read(command: &str) -> Vec<String> {
    read_at(command, Path::new("/project"))
}

struct Project {
    _dir: tempfile::TempDir,
    at: PathBuf,
}

fn project() -> Project {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().canonicalize().unwrap();
    for name in ["sub/in", "build", "other"] {
        std::fs::create_dir_all(at.join(name)).unwrap();
    }
    Project { _dir: dir, at }
}

#[test]
fn the_folder_is_followed_as_the_shell_does() {
    let dir = project();
    for (command, found) in [
        ("cd sub && a", vec!["cd sub", "sub: a"]),
        ("cd sub; a", vec!["cd sub", "sub: a"]),
        ("cd sub; cd ..; a", vec!["cd sub", "sub: cd ..", "a"]),
        ("cd new; a", vec!["cd new", "new: a", "a"]),
        ("cd new && a; b", vec!["cd new", "new: a", "new: b", "b"]),
        ("cd new || a; b", vec!["cd new", "a", "new: b", "b"]),
        ("cd new || exit 1; a", vec!["cd new", "exit 1", "new: a"]),
        ("true || cd sub; a", vec!["true", "cd sub", "a", "sub: a"]),
        ("(cd /tmp && ls); a", vec!["cd /tmp", "/tmp: ls", "a"]),
        ("(cd sub && b) && a", vec!["cd sub", "sub: b", "a"]),
        ("cd /tmp | true; a", vec!["cd /tmp", "true", "a", "/tmp: a"]),
        ("true | cd sub; a", vec!["true", "cd sub", "a", "sub: a"]),
        ("cd sub & a", vec!["cd sub", "sub: a", "a"]),
        ("cd sub && b & a", vec!["cd sub", "sub: b", "sub: a", "a"]),
        ("{ cd sub; b; }; a", vec!["cd sub", "sub: b", "sub: a"]),
        (
            "{ cd sub; b; } | c; a",
            vec!["cd sub", "sub: b", "c", "a", "sub: a"],
        ),
        (
            "if cd sub; then b; else c; fi; a",
            vec!["cd sub", "b", "sub: b", "c", "sub: c", "a", "sub: a"],
        ),
        (
            "if x; then cd sub; fi; a",
            vec!["x", "cd sub", "a", "sub: a"],
        ),
        ("if x; then exit 1; fi; a", vec!["x", "exit 1", "a"]),
        (
            "for d in sub build; do (cd $d && b); done; a",
            vec!["cd build", "cd sub", "build: b", "sub: b", "a"],
        ),
        (
            "for d in sub build; do b; cd $d; c; done; a",
            vec![
                "b",
                "?: b",
                "cd build",
                "?: cd build",
                "cd sub",
                "?: cd sub",
                "c",
                "?: c",
                "build: c",
                "sub: c",
                "a",
                "?: a",
                "build: a",
                "sub: a",
            ],
        ),
        (
            "for d in sub build; do cd $d && b && cd ..; done; a",
            vec![
                "cd build",
                "?: cd build",
                "cd sub",
                "?: cd sub",
                "build: b",
                "?: b",
                "sub: b",
                "build: cd ..",
                "?: cd ..",
                "sub: cd ..",
                "a",
                "?: a",
                "build: a",
                "sub: a",
            ],
        ),
        (
            "while read x; do b; done < list; a",
            vec!["read x", "b", "nl-reads-from list", "a"],
        ),
        (
            "f() { cd sub; }; f; a",
            vec!["cd sub", "f", "sub: f", "?: f", "a", "sub: a", "?: a"],
        ),
        ("f() { exit 1; }; a", vec!["exit 1", "a"]),
        (
            "function f { cd sub; b; }; a",
            vec!["cd sub", "b", "sub: b", "?: b", "a", "sub: a", "?: a"],
        ),
        (
            "case x in one) cd sub;; (two) b;; esac; a",
            vec!["cd sub", "two", "sub: two", "b", "sub: b", "a", "sub: a"],
        ),
        (
            "cd sub/none/..; a",
            vec!["cd sub/none/..", "?: a", "sub: a", "a"],
        ),
        ("cd sub/..; a", vec!["cd sub/..", "a"]),
        ("cd -P sub; a", vec!["cd -P sub", "?: a", "a"]),
        ("cd ~; a", vec!["cd ~", "?: a", "a"]),
        ("cd; a", vec!["cd", "?: a", "a"]),
        (
            "cd sub/in && cd ../.. && a",
            vec!["cd sub/in", "sub/in: cd ../..", "a"],
        ),
        ("cd \"$D\" && a", vec!["cd $D", "?: a"]),
        ("D=sub; cd $D; a", vec!["cd sub", "sub: a"]),
        (
            "D=\"sub in\"; cd $D; a",
            vec!["cd sub in", "cd sub in", "?: a", "sub in: a", "a"],
        ),
        ("cd x && (a; b) && c", vec!["cd x", "x: a", "x: b", "x: c"]),
        (
            "{ cd sub; a; } > x",
            vec!["cd sub", "sub: a", "sub: nl-writes-to x", "nl-writes-to x"],
        ),
        (
            "export CDPATH=/x; cd sub; a",
            vec![
                "export CDPATH=/x",
                "?: export CDPATH=/x",
                "cd sub",
                "?: cd sub",
                "sub: a",
                "?: a",
            ],
        ),
        (
            "set -o physical; cd sub; a",
            vec!["set -o physical", "cd sub", "?: cd sub", "sub: a", "?: a"],
        ),
        (
            "set -euo pipefail; cd sub; a",
            vec!["set -euo pipefail", "cd sub", "sub: a"],
        ),
        (
            "mv sub x; cd sub; a",
            vec!["mv sub x", "cd sub", "sub: a", "a"],
        ),
        (
            "mv sub x; cd sub && a",
            vec!["mv sub x", "cd sub", "sub: a"],
        ),
        (
            "cd build && b && cd - && a",
            vec!["cd build", "build: b", "build: cd -", "?: a"],
        ),
        ("time (cd sub; a); b", vec!["cd sub", "sub: a", "b"]),
        ("exit; a", vec!["exit", "a"]),
        (
            "a; exit; cd sub; b",
            vec!["a", "exit", "cd sub", "sub: b", "b"],
        ),
        ("\"{\" ; cd sub ; a", vec!["cd sub", "sub: a"]),
        (
            "[ -d sub ] && cd sub; a",
            vec!["[ -d sub ]", "cd sub", "sub: a", "a"],
        ),
        (
            "mkdir -p new && cd new && a",
            vec!["mkdir -p new", "cd new", "new: a"],
        ),
        (
            "until cd sub; do b; done; a",
            vec![
                "cd sub",
                "?: cd sub",
                "b",
                "?: b",
                "sub: b",
                "a",
                "?: a",
                "sub: a",
            ],
        ),
        ("x=$(cd sub; b); a", vec!["a", "cd sub", "sub: b", "b"]),
        (
            "cat <<EOF\n$(cd sub; b)\nEOF\na",
            vec!["cat [input true]", "a", "cd sub", "sub: b", "b"],
        ),
        (
            "cd sub; x=$(b); a",
            vec!["cd sub", "sub: ", "sub: a", "a", "b", "sub: b"],
        ),
    ] {
        assert_eq!(read_at(command, &dir.at), found, "{command}");
    }
}

#[test]
fn what_another_shell_runs_is_read_too() {
    let dir = project();
    for (command, found) in [
        ("bash -eo pipefail -c 'wipe src'", vec!["wipe src"]),
        ("bash -c -e 'wipe src' a b", vec!["wipe src"]),
        ("bash -o pipefail wipe.sh", vec!["bash -o pipefail wipe.sh"]),
        ("bash wipe.sh <<< y", vec!["bash wipe.sh [input true]"]),
        ("bash <<< 'a b'", vec!["a b"]),
        ("bash -s x <<EOF\na\nEOF", vec!["a"]),
        (
            "find . -exec sh -c 'wipe \"$1\"' _ {} \\;",
            vec![
                "wipe  [many]",
                "wipe $nl-part [many]",
                "wipe _ [many]",
                "wipe {} [many]",
                "find . -exec sh -c wipe \"$1\" _ {} ; [many]",
            ],
        ),
        (
            "sh -c 'cat \"$1\"' _ .env",
            vec!["cat ", "cat $nl-part", "cat .env", "cat _"],
        ),
        (
            "find . -execdir wipe {} +",
            vec!["?: wipe {} [many]", "find . -execdir wipe {} + [many]"],
        ),
        (
            "fd x -x wipe now",
            vec!["wipe now [many]", "fd x -x wipe now [many]"],
        ),
        (
            "trap 'cd /; a' EXIT; b",
            vec!["cd /", "?: cd /", "/: a", "trap cd /; a EXIT", "b", "?: b"],
        ),
    ] {
        assert_eq!(read_at(command, &dir.at), found, "{command}");
    }
}

#[test]
fn a_wrapper_with_long_options_hides_nothing() {
    let dir = project();
    for (command, found) in [
        ("env -C ~/x ls", vec!["?: ls"]),
        ("env -i A=1 ls", vec!["ls"]),
        ("env - ls", vec!["ls"]),
        ("arch -x86_64 wipe src", vec!["wipe src"]),
        ("xcrun -sdk macosx wipe src", vec!["wipe src"]),
        ("timeout --kill-after 5 10 wipe src", vec!["wipe src"]),
        ("/usr/bin/time -o out wipe src", vec!["wipe src"]),
        ("nice --adjustment 5 wipe src", vec!["wipe src"]),
        (
            "echo a | xargs --max-args 2 wipe",
            vec!["echo a", "wipe [many]"],
        ),
        ("command cd sub; a", vec!["cd sub", "sub: a"]),
        ("env cd sub; a", vec!["cd sub", "a", "sub: a"]),
        ("repeat 3 cd sub; a", vec!["cd sub", "a", "sub: a", "?: a"]),
        ("coproc { cd sub; }; a", vec!["cd sub", "a", "sub: a"]),
    ] {
        assert_eq!(read_at(command, &dir.at), found, "{command}");
    }
}

#[test]
fn every_word_the_shell_makes_is_seen() {
    let dir = project();
    for (command, found) in [
        ("c='wipe src'; $c", vec!["wipe src", "wipe src"]),
        (
            "d='/tmp/x src'; wipe $d",
            vec!["wipe /tmp/x src", "wipe /tmp/x src"],
        ),
        ("D=sr; Dc=build; wipe \"$D\"c", vec!["wipe src"]),
        ("nl_part=build; wipe $(b)", vec!["wipe $nl-part", "b"]),
        ("x=; wipe $x src", vec!["wipe src", "wipe  src"]),
        (
            "wipe $@ src",
            vec!["wipe src", "wipe  src", "wipe $nl-part src"],
        ),
        ("wipe \"$1\"", vec!["wipe ", "wipe $nl-part"]),
        ("wipe /tmp/x.$$", vec!["wipe /tmp/x.0"]),
        ("cat ${F:-.env}", vec!["cat $F", "cat .env"]),
        ("cat .{env,}", vec!["cat .env ."]),
        (
            "cat {x,~/.docker/config.json}",
            vec!["cat x ~/.docker/config.json"],
        ),
        ("find . {-print,}", vec!["find . -print [many]"]),
        (": ${F:=.env}; cat $F", vec![": .env", "cat .env"]),
        ("cat ${F:?not set}", vec!["cat $F"]),
        ("a=(x y); b", vec!["b"]),
        ("((i++)); a", vec!["a"]),
        ("for ((i=0;i<3;i++)); do a; done", vec!["a"]),
        ("echo $((1+2))", vec!["echo $nl-part"]),
        ("a |& b", vec!["a", "b"]),
        ("> out.txt", vec!["nl-writes-to out.txt"]),
        (
            "if a > x; then b; fi 2> err",
            vec!["nl-writes-to x", "a", "b", "nl-writes-to err"],
        ),
        ("(a) > x", vec!["a", "nl-writes-to x"]),
        ("{ a; } > x", vec!["a", "nl-writes-to x"]),
        ("diff <(a) <(b)", vec!["diff $nl-part $nl-part", "a", "b"]),
        ("$x a", vec!["$x a"]),
        ("!(a)", vec!["a"]),
        ("echo \"$X\"y", vec!["echo $X|y"]),
        ("'}' ; a", vec!["a", "?: a"]),
        ("a &&\nb", vec!["a", "b"]),
        ("echo a\\'b", vec!["echo a'b"]),
        ("echo $'a\\'b' ; c", vec!["echo a'b", "c"]),
        ("echo $'a\\u41' ; c", vec!["echo $nl-part", "c"]),
    ] {
        assert_eq!(read_at(command, &dir.at), found, "{command}");
    }
}

#[test]
fn every_command_of_a_line_is_found() {
    for (command, found) in [
        ("ls -la", vec!["ls -la"]),
        ("a && b || c; d & e | f", vec!["a", "b", "c", "d", "e", "f"]),
        ("a\nb\n\n# a note\nc # more", vec!["a", "b", "c"]),
        ("(a; b) && { c; d; }", vec!["a", "b", "c", "d"]),
        ("! a; time b; nohup c &", vec!["a", "b", "c"]),
        (
            "if a; then b; elif c; then d; else e; fi",
            vec!["a", "b", "c", "d", "e"],
        ),
        ("for f in x y; do rm \"$f\"; done", vec!["rm x", "rm y"]),
        (
            "while read -r l; do echo \"$l\"; done < list",
            vec!["read -r l", "echo $l", "nl-reads-from list"],
        ),
        ("until a; do b; done", vec!["a", "b"]),
        ("case \"$x\" in one) a;; *) b;; esac", vec!["a", "*", "b"]),
        ("f() { a; }; f", vec!["a", "f"]),
        ("function f { a; b; }", vec!["a", "b"]),
        ("function f() { a; }", vec!["a"]),
        ("coproc a b", vec!["a b"]),
        ("coproc N { a; }", vec!["a"]),
        ("repeat 3 a b", vec!["a b"]),
        ("noglob a *", vec!["a *"]),
        (
            "trap 'a; b' EXIT",
            vec!["a", "?: a", "b", "?: b", "trap a; b EXIT"],
        ),
        ("trap - EXIT", vec!["trap - EXIT"]),
        ("alias x='a b'", vec!["a b", "?: a b", "alias x=a b"]),
    ] {
        assert_eq!(read(command), found, "{command}");
    }
}

#[test]
fn commands_inside_other_words_are_found() {
    for (command, found) in [
        ("echo $(a b)", vec!["echo $nl-part", "a b"]),
        (
            "echo \"x $(a \"$(b)\") y\"",
            vec!["echo x $nl-part y", "a $nl-part", "b"],
        ),
        ("echo `a b`", vec!["echo $nl-part", "a b"]),
        ("diff <(a) <(b)", vec!["diff $nl-part $nl-part", "a", "b"]),
        ("echo ${x:-$(a)}", vec!["echo $nl-part", "a"]),
        ("echo '$(a)' '`b`'", vec!["echo $(a) `b`"]),
        ("cat <<EOF\n$(a)\nEOF", vec!["cat [input true]", "a"]),
        ("cat <<'EOF'\n$(a)\nEOF", vec!["cat [input true]"]),
        ("bash -c 'a; b'", vec!["a", "b"]),
        ("zsh -lc \"a && b\"", vec!["a", "b"]),
        ("sh <<'EOF'\na\nb\nEOF", vec!["a", "b"]),
        ("sh <<< 'a b'", vec!["a b"]),
    ] {
        assert_eq!(read(command), found, "{command}");
    }
}

#[test]
fn a_command_that_runs_another_shows_the_other() {
    for (command, found) in [
        ("env A=1 B=2 a b", vec!["a b"]),
        ("env -u X a", vec!["a"]),
        ("timeout 20 a", vec!["a"]),
        ("timeout -k 5 20 a", vec!["a"]),
        ("nice -n 5 a b", vec!["a b"]),
        ("command a", vec!["a"]),
        ("command -v a", vec![]),
        ("perl -e 'alarm shift; exec @ARGV' 20 a b", vec!["a b"]),
        ("perl -e 'print 1' a", vec!["perl -e print 1 a"]),
        ("ls | xargs -n 1 a b", vec!["ls", "a b [many]"]),
        (
            "find . -name x -exec a {} \\;",
            vec!["a {} [many]", "find . -name x -exec a {} ; [many]"],
        ),
        (
            "find . -exec a {} + -exec b {} +",
            vec![
                "a {} [many]",
                "b {} [many]",
                "find . -exec a {} + -exec b {} + [many]",
            ],
        ),
    ] {
        assert_eq!(read(command), found, "{command}");
    }
}

#[test]
fn redirects_are_steps_of_their_own() {
    for (command, found) in [
        ("a > out.txt", vec!["nl-writes-to out.txt", "a"]),
        ("a >> 'my file'", vec!["nl-writes-to my file", "a"]),
        ("a 2>&1", vec!["a"]),
        ("a 2> err.txt | b", vec!["nl-writes-to err.txt", "a", "b"]),
        ("a &> all.txt", vec!["nl-writes-to all.txt", "a"]),
        ("a >| x", vec!["nl-writes-to x", "a"]),
        ("a < in.txt", vec!["nl-reads-from in.txt", "a"]),
        ("a 2>/dev/null", vec!["nl-writes-to /dev/null", "a"]),
        ("> out.txt a", vec!["nl-writes-to out.txt", "a"]),
        ("a > \"$X/out\"", vec!["nl-writes-to $X/out", "a"]),
        ("a > $(b)", vec!["nl-writes-to $nl-part", "a", "b"]),
    ] {
        assert_eq!(read(command), found, "{command}");
    }
}

#[test]
fn the_variables_are_followed() {
    for (command, found) in [
        ("cd sub && a", vec!["cd sub", "sub: a"]),
        ("cd \"$X\" && a", vec!["cd $X", "?: a"]),
        ("cd - ; a", vec!["cd -", "?: a", "a"]),
        ("D=out; wipe \"$D\"", vec!["wipe out"]),
        ("D=out; D=src; wipe $D", vec!["wipe out", "wipe src"]),
        ("for d in a b; do wipe $d; done", vec!["wipe a", "wipe b"]),
        ("d=a; (d=b); wipe $d", vec!["wipe a", "wipe b"]),
        ("wipe ${D}", vec!["wipe $D"]),
        ("a=.e; wipe ${a}nv", vec!["wipe .env"]),
        ("a=.e; wipe \"${a}\"nv", vec!["wipe .env"]),
        ("a=.e; wipe \"${a}nv\"", vec!["wipe .env"]),
        ("a=.e; wipe x/${a}nv", vec!["wipe x/.env"]),
        ("a=.e; b=nv; wipe $a$b", vec!["wipe .env"]),
        ("a=.e; b=nv; wipe ${a}${b}", vec!["wipe .env"]),
        ("a=.e; b=${a}nv; wipe $b", vec!["wipe .env"]),
        ("wipe ${a:-.e}nv", vec!["wipe $a|nv", "wipe .env"]),
        (
            "bash -c 'wipe ${1}nv' _ .e",
            vec!["wipe nv", "wipe $nl-part|nv", "wipe .env", "wipe _nv"],
        ),
        (
            "bash -c 'wipe $1nv' _ .e",
            vec!["wipe nv", "wipe $nl-part|nv", "wipe .env", "wipe _nv"],
        ),
        ("wipe .en{v..v} {b..a}", vec!["wipe .env a b"]),
        ("bash -c 'cd sub && a'; b", vec!["cd sub", "sub: a", "b"]),
    ] {
        assert_eq!(read(command), found, "{command}");
    }
}

#[test]
fn a_line_that_goes_on_is_read_as_one() {
    for (command, found) in [
        ("a \\\n  b", vec!["a b"]),
        ("a \\\n# it's\nb # '", vec!["a", "b"]),
        ("a\\\nb", vec!["ab"]),
        (
            "cat <<EOF\nx\\\nEOF\n'\nEOF\nb",
            vec!["cat [input true]", "b"],
        ),
        ("cat <<'EOF'\nx\\\nEOF\nb", vec!["cat [input true]", "b"]),
        ("a {b,#} c", vec!["a b # c"]),
        ("a # b \\\nc", vec!["a", "c"]),
    ] {
        assert_eq!(read(command), found, "{command}");
    }
}

#[test]
fn what_it_cannot_read_is_not_guessed() {
    let folder = Path::new("/project");
    for command in [
        "echo 'open",
        "echo \"open",
        "echo $(open",
        "echo `open",
        "cat <<EOF\nopen",
        "bash -c $X",
        "bash -c \"$X\"",
    ] {
        assert!(steps(command, Some(folder)).is_none(), "{command}");
    }
    let deep = format!("{}a{}", "$(".repeat(9), ")".repeat(9));
    assert!(steps(&deep, Some(folder)).is_none());
    let long = "a; ".repeat(MAX_STEPS + 1);
    assert!(steps(&long, Some(folder)).is_none());
}
