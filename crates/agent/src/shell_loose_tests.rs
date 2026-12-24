use super::*;

fn read(command: &str) -> Vec<String> {
    let folder = Path::new("/project");
    let shown = |step: Step| {
        let mut text = step.cmd.words.join(" ");
        if step.many {
            text.push_str(" [many]");
        }
        if let Some(input) = step.input {
            text.push_str(&format!(" [input {}]", input.body.is_some()));
        }
        match step.dir {
            Some(dir) if dir == folder => text,
            Some(dir) => format!("{}: {text}", dir.display()),
            None => format!("?: {text}"),
        }
    };
    let steps = steps(command, Some(folder)).unwrap_or_else(|| panic!("not read: {command}"));
    let steps = steps.into_iter().map(shown);
    steps.filter(|step| !step.is_empty()).collect()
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
        ("f() { a; }; f", vec!["f", "a", "f"]),
        ("function f { a; b; }", vec!["a", "b"]),
        ("function f() { a; }", vec!["a"]),
        ("coproc a b", vec!["a b"]),
        ("coproc N { a; }", vec!["a"]),
        ("repeat 3 a b", vec!["a b"]),
        ("noglob a *", vec!["a *"]),
        ("trap 'a; b' EXIT", vec!["a", "b", "trap a; b EXIT"]),
        ("trap - EXIT", vec!["trap - EXIT"]),
        ("alias x='a b'", vec!["a b", "alias x=a b"]),
    ] {
        assert_eq!(read(command), found, "{command}");
    }
}

#[test]
fn commands_inside_other_words_are_found() {
    for (command, found) in [
        ("echo $(a b)", vec!["echo $nl_part", "a b"]),
        (
            "echo \"x $(a \"$(b)\") y\"",
            vec!["echo x $nl_part y", "a $nl_part", "b"],
        ),
        ("echo `a b`", vec!["echo $nl_part", "a b"]),
        ("diff <(a) <(b)", vec!["diff $nl_part $nl_part", "a", "b"]),
        ("echo ${x:-$(a)}", vec!["echo $nl_part", "a"]),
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
        ("a > out.txt", vec!["a", "nl-writes-to out.txt"]),
        ("a >> 'my file'", vec!["a", "nl-writes-to my file"]),
        ("a 2>&1", vec!["a"]),
        ("a 2> err.txt | b", vec!["a", "nl-writes-to err.txt", "b"]),
        ("a &> all.txt", vec!["a", "nl-writes-to all.txt"]),
        ("a >| x", vec!["a", "nl-writes-to x"]),
        ("a < in.txt", vec!["a", "nl-reads-from in.txt"]),
        ("a 2>/dev/null", vec!["a", "nl-writes-to /dev/null"]),
        ("> out.txt a", vec!["a", "nl-writes-to out.txt"]),
        ("a > \"$X/out\"", vec!["a", "nl-writes-to $X/out"]),
        ("a > $(b)", vec!["a", "nl-writes-to $nl_part", "b"]),
    ] {
        assert_eq!(read(command), found, "{command}");
    }
}

#[test]
fn the_folder_and_the_variables_are_followed() {
    for (command, found) in [
        ("cd sub && a", vec!["cd sub", "/project/sub: a"]),
        (
            "cd sub; cd ..; a",
            vec!["cd sub", "/project/sub: cd ..", "a"],
        ),
        ("cd \"$X\" && a", vec!["cd $X", "?: a"]),
        ("cd - ; a", vec!["cd -", "?: a"]),
        ("D=sub; cd $D; a", vec!["cd sub", "/project/sub: a"]),
        ("D=out; rm -rf \"$D\"", vec!["rm -rf out"]),
        ("D=out; D=src; rm -rf $D", vec!["rm -rf out", "rm -rf src"]),
        ("for d in a b; do rm $d; done", vec!["rm a", "rm b"]),
        ("d=a; (d=b); rm $d", vec!["rm a", "rm b"]),
        ("rm -rf ${D}", vec!["rm -rf $D"]),
        (
            "bash -c 'cd sub && a'; b",
            vec!["cd sub", "/project/sub: a", "b"],
        ),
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
