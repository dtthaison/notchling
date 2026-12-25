#![cfg(unix)]
use super::{behind_as_lines, split};

#[test]
fn recognises_connectors_outside_quotes_and_escapes() {
    let parsed = split("one && two || three; printf '%s' 'a;b' | four \"c|d\"\nfive a\\;b \\| c");
    assert!(parsed.analysable);
    assert_eq!(
        parsed.parts,
        [
            "one",
            "two",
            "three",
            "printf '%s' 'a;b'",
            "four \"c|d\"",
            "five a\\;b \\| c"
        ]
    );
    let parsed = split("echo \"a\\\";b\" &&\n printf \"a\nb\";\n\n echo a\\\nb");
    assert!(parsed.analysable);
    assert_eq!(
        parsed.parts,
        ["echo \"a\\\";b\"", "printf \"a\nb\"", "echo a\\\nb"]
    );
    assert!(parsed.veto.iter().any(|part| part == "echo ab"));
}

#[test]
fn detects_opaque_shell_forms_without_executing_anything() {
    for command in [
        "eval 'echo hi'",
        r#"X=a e"v"al ok"#,
        "exec echo hi",
        "echo $(printf x)",
        r#"echo "$(printf x)"; echo "`printf x`""#,
        r#"sh -c "$SCRIPT""#,
        r#"bash -lc "${SCRIPT}""#,
        "echo ${value:-a;b}",
        "e{va,cho}l test",
        "bash -c $'echo test'",
        r#"bash "$FLAGS" 'echo hi'"#,
        "sh -c 'echo $(printf x)'",
        "echo hi <(printf x)",
        "echo hi >(cat)",
        "cat <<EOF\ntext\nEOF",
        "if true; then echo hi; fi",
        "$COMMAND hello",
        "echo hi & echo bye",
        "echo hi &&\n",
        "echo 'unfinished",
    ] {
        assert!(!split(command).analysable, "{command}");
    }
    for command in [
        r#"echo 'eval `x` $(x) <(x) <<x'"#,
        r#"echo "\`x\` \$(x)"; echo eval exec"#,
        r#"sh -c 'echo hi; printf bye'"#,
        "echo ok # eval ; `x`\necho also",
    ] {
        assert!(split(command).analysable, "{command}");
    }
}

#[test]
fn only_an_ampersand_that_puts_a_command_behind_becomes_a_line_break() {
    for (command, lines) in [
        ("a & b", "a \n b"),
        ("a 2>&1 &\nPID=$!", "a 2>&1 \n\nPID=$!"),
        ("a&b &", "a\nb \n"),
        ("a && b", "a && b"),
        ("a &> log", "a &> log"),
        ("a >& log", "a >& log"),
        ("a <&0", "a <&0"),
        ("a |& b", "a |& b"),
        (
            "echo '&' \"a & b\" \\& # c & d",
            "echo '&' \"a & b\" \\& # c & d",
        ),
        ("echo é & b", "echo é \n b"),
    ] {
        assert_eq!(behind_as_lines(command), lines, "{command}");
    }
}

#[test]
fn keeps_normalised_and_nested_commands_for_deny_and_ask() {
    let parsed = split("MODE=x /bin/git 'status'; sh -c 'echo hi; git diff'");
    assert!(parsed.analysable);
    for veto in ["git status", "echo hi", "git diff"] {
        assert!(parsed.veto.iter().any(|part| part == veto), "{veto}");
    }
}
