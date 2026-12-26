use super::lost::{asks_everywhere, started, tried_first, LOSES};
use super::*;

const AS_WRITTEN: &[(&str, &str)] = &[
    ("f=notes.txt; rm \"$f\"", "rm notes.txt"),
    ("f=notes.txt; rm $f", "rm notes.txt"),
    ("f=notes.txt && rm \"$f\"", "rm notes.txt"),
    ("f=notes; rm \"$f.txt\"", "rm notes.txt"),
    ("f=notes.txt; command rm \"$f\"", "command rm notes.txt"),
    ("R=rm; $R notes.txt", "rm notes.txt"),
    (
        "f=notes.txt; trap \"rm $f\" EXIT",
        "trap 'rm notes.txt' EXIT",
    ),
    ("f=notes.txt; mv other.txt \"$f\"", "mv other.txt notes.txt"),
    ("f=notes.txt; git checkout \"$f\"", "git checkout notes.txt"),
    ("f=notes.txt; truncate -s 0 $f", "truncate -s 0 notes.txt"),
    ("f=notes.txt; rm -f \"$f\"", "rm -f notes.txt"),
    ("f=\"my notes.txt\"; rm \"$f\"", "rm \"my notes.txt\""),
    ("f=notes; rm \"${f}.txt\"", "rm notes.txt"),
    ("f=notes.txt; sh -c \"rm $f\"", "sh -c 'rm notes.txt'"),
    (
        "f=notes.txt; if true; then rm \"$f\"; fi",
        "if true; then rm notes.txt; fi",
    ),
    (
        "true && f=notes.txt && rm \"$f\"; ls",
        "true && rm notes.txt; ls",
    ),
    (
        "git mv notes.txt x.txt && f=x.txt && rm \"$f\"",
        "git mv notes.txt x.txt && rm x.txt",
    ),
    (
        "echo y > notes.txt; f=notes.txt; rm \"$f\"",
        "echo y > notes.txt; rm notes.txt",
    ),
    (
        "for f in notes.txt other.txt; do rm \"$f\"; done",
        "rm notes.txt; rm other.txt",
    ),
    (
        "for f in notes.txt other.txt; do /bin/rm $f; done",
        "/bin/rm notes.txt; /bin/rm other.txt",
    ),
    (
        "for f in notes other; do rm -f \"$f.txt\"; done",
        "rm -f notes.txt; rm -f other.txt",
    ),
    (
        "for f in notes.txt; do mv other.txt \"$f\"; done",
        "mv other.txt notes.txt",
    ),
    (
        "for f in notes other; do mv $f.txt one.txt; done",
        "mv notes.txt one.txt; mv other.txt one.txt",
    ),
    (
        "for f in notes.txt; do truncate -s 0 $f; done",
        "truncate -s 0 notes.txt",
    ),
    (
        "for f in notes.txt; do git checkout \"$f\"; done",
        "git checkout notes.txt",
    ),
];

const PRINTED: &[(&str, &str)] = &[
    (
        "f=notes.txt; printf '%s\\n' \"$f\"; rm \"$f\"",
        "printf '%s\\n' notes.txt; rm notes.txt",
    ),
    (
        "f=notes.txt; printf \"$f\\n\"; rm \"$f\"",
        "printf 'notes.txt\\n'; rm notes.txt",
    ),
];

const TEMPORARY: &[&str] = &[
    "T=$(mktemp); echo x > \"$T\"; rm \"$T\"",
    "T=$(mktemp); rm -f \"$T\"",
    "T=`mktemp`; rm $T",
    "T=\"$(mktemp)\"; rm \"$T\"",
    "T=$(mktemp) || exit 1; rm \"$T\"",
    "T=$(mktemp) && sort notes.txt > \"$T\" && cat \"$T\" && rm \"$T\"",
    "T=$(mktemp -t made); rm \"$T\"",
    "T=$(mktemp /tmp/made.XXXXXX); rm \"$T\"",
    "T=$(mktemp -p /tmp made.XXXXXX); rm \"$T\"",
    "T=$(mktemp \"${TMPDIR:-/tmp}/made.XXXXXX\"); rm \"$T\"",
    "T=$(mktemp); sed 's/x/y/' notes.txt > \"$T\" && mv \"$T\" notes.txt",
    "T=$(mktemp); cat > \"$T\" <<E\nT=${MADE}\nE\nrm \"$T\"",
    "D=$(mktemp -d); echo x > \"$D/x\"; rm \"$D/x\"",
    "D=$(mktemp -d); for f in a b; do rm \"$D/$f\"; done",
    "D=$(mktemp -d); rm \"$D\"/*",
    "D=$(mktemp -d); rmdir \"$D\"",
    "T=$(mktemp); export T; rm \"$T\"",
    "sh -c 'T=$(mktemp); rm \"$T\"'",
    "trap 'T=$(mktemp); rm \"$T\"' EXIT",
];

const ASKED_BEFORE: &[&str] = &[
    "D=$(mktemp -d); rm -r \"$D\"",
    "D=$(mktemp -d); rm -rf \"$D\"",
    "D=$(mktemp -d); trap 'rm -rf \"$D\"' EXIT; echo x > \"$D/x\"",
    "D=$(mktemp -d); trap \"rm -rf $D\" EXIT; echo x > \"$D/x\"",
    "T=$(mktemp); trap 'rm \"$T\"' EXIT; echo x > \"$T\"",
    "T=$(mktemp); trap 'rm -f $T' EXIT; echo x > \"$T\"",
    "A=$(mktemp); B=$(mktemp); diff \"$A\" \"$B\"; rm \"$A\" \"$B\"",
    "f=notes.txt; rm -r \"$f\"",
    "f=.git; rm -r \"$f\"",
    "f=.git/config; rm \"$f\"",
    "f=notes.txt; git checkout -- \"$f\"",
    "f=notes.txt; git restore \"$f\"",
    "for f in notes.txt other.txt; do rm -r \"$f\"; done",
    "for f in notes.txt other.txt; do git checkout -- \"$f\"; done",
];

const STILL_UNKNOWN: &[&str] = &[
    "f=other.txt; f=notes.txt; rm \"$f\"",
    "f=other.txt; f+=x; rm \"$f\"",
    "if true; then f=notes.txt; fi; rm \"$f\"",
    "for i in 1 2; do f=notes.txt; done; rm \"$f\"",
    "while true; do f=notes.txt; rm \"$f\"; done",
    "(f=notes.txt); rm \"$f\"",
    "g() { f=notes.txt; }; g; rm \"$f\"",
    "f=notes.txt & rm \"$f\"",
    "f=notes.txt && { true; } & rm \"$f\"",
    "f=notes.txt | cat; rm \"$f\"",
    "true || f=notes.txt; rm \"$f\"",
    "cat list && f=notes.txt; rm \"$f\"",
    "cat list && f=notes.txt > out.txt; rm \"$f\"",
    "cat list && f=notes.txt || rm \"$f\"",
    "rm \"$f\"; f=notes.txt",
    "g() { rm \"$f\"; }; f=notes.txt; g",
    "f=notes.txt rm \"$f\"",
    "f=notes.txt; f=other.txt : ; rm \"$f\"",
    "f=notes.txt; read -r f; rm \"$f\"",
    "f=notes.txt; read -r \"$MADE\"; rm \"$f\"",
    "n=f; f=notes.txt; read -r $n; rm \"$f\"",
    "R=read; f=notes.txt; $R f; rm \"$f\"",
    "f=notes.txt; unset f; rm \"$f\"",
    "f=notes.txt; printf -v f other.txt; rm \"$f\"",
    "f=notes.txt; : $((f = 5)); rm \"$f\"",
    "f=notes.txt; ((f++)); rm \"$f\"",
    "n=f; f=notes.txt; : $(($n = 5)); rm \"$f\"",
    "f=notes.txt; let 'f = 5'; rm \"$f\"",
    "f=notes.txt; [[ 'f=5' -eq 5 ]]; rm \"$f\"",
    "f=notes.txt; echo \"${MADE:f=5}\"; rm \"$f\"",
    "f=notes.txt; echo ${MADE[f=5]}; rm \"$f\"",
    "f=notes.txt; . ./list; rm \"$f\"",
    "f=notes.txt; export $(cat list); rm \"$f\"",
    "f=notes.txt; declare -n r=f; r=other.txt; rm \"$f\"",
    "f=notes.txt; trap 'f=other.txt' USR1; rm \"$f\"",
    "f=notes.txt; trap 'read -r f' USR1; rm \"$f\"",
    "f=notes.txt; g=$f; rm \"$g\"",
    "f='*.txt'; rm $f",
    "REPLY=notes.txt; read -r; rm \"$REPLY\"",
    "for f in notes.txt; do true; done; rm \"$f\"",
    "for f in notes.txt; do read -r f; rm \"$f\"; done",
    "for f in notes.txt *.md; do rm \"$f\"; done",
    "for f in notes.txt $(cat list); do rm \"$f\"; done",
    "for i in 1 2; do for f in notes.txt; do rm \"$f\"; done; done",
    "f=notes.txt; rm \"$f\" \"$MADE\"",
    "f=notes.txt; echo x {f}> out.txt; rm \"$f\"",
];

const NOT_TEMPORARY: &[&str] = &[
    "T=$(mktemp ./x.XXXXXX); rm \"$T\"",
    "T=$(mktemp x.XXXXXX); rm \"$T\"",
    "T=$(mktemp -p . x.XXXXXX); rm \"$T\"",
    "T=$(mktemp /tmp/../x.XXXXXX); rm \"$T\"",
    "T=$(mktemp -u); rm \"$T\"",
    "T=$(mktemp; echo x); rm \"$T\"",
    "T=$(mktemp); T=notes.txt; rm \"$T\"",
    "if true; then T=$(mktemp); fi; rm \"$T\"",
    "mktemp() { echo notes.txt; }; T=$(mktemp); rm \"$T\"",
    "PATH=.; T=$(mktemp); rm \"$T\"",
    "export TMPDIR=.; T=$(mktemp); rm \"$T\"",
    "IFS=/; T=$(mktemp); rm $T",
    "D=$(mktemp -d); rm \"$D/../x\"",
    "D=$(mktemp -d); rm \"$D\"/.*/x",
    "D=$(mktemp -d); rm \"$D/$MADE\"",
    "rm \"$(mktemp)\"",
    "d=$(mktemp -d /tmp); rm -f \"$d\"notes.txt",
    "T=$(mktemp); rm \"$T.bak\"",
    "D=$(mktemp -d); rm \"$D/a/b\"",
    "D=$(mktemp -d); truncate -s 0 \"$D/made/up.txt\"",
    "mktemp() { echo notes.txt; }; trap 'T=$(mktemp); rm \"$T\"' EXIT",
    "mktemp() { echo notes.txt; }; export -f mktemp; sh -c 'T=$(mktemp); rm \"$T\"'",
    "mk\\\ntemp() { echo notes.txt; }; T=$(mktemp); rm \"$T\"",
    "mk\\\ntemp() { echo notes.txt; }; trap 'T=$(mktemp); rm \"$T\"' EXIT",
    "sh -c 'mktemp() { echo notes.txt; }; T=$(mktemp); rm \"$T\"'",
    "sh -c 'mk'temp'() { echo notes.txt; }; T=$(mktemp); rm \"$T\"'",
    "PATH=. sh -c 'T=$(mktemp); rm \"$T\"'",
    "export TMPDIR=.; sh -c 'T=$(mktemp); rm \"$T\"'",
    "trap '. ./list' USR1; T=$(mktemp); rm \"$T\"",
    "hash -p ./list mk''temp; T=$(mktemp); rm \"$T\"",
    "hash -p ./list \"$MADE\"; T=$(mktemp); rm \"$T\"",
    "v=$(echo -v); printf $v PATH %s .; T=$(mktemp); rm \"$T\"",
];

const SET_BY_PRINTF: &[&str] = &[
    "v=$(echo -v); x=scratch.txt; printf $v x %s notes.txt; rm -f \"$x\"",
    "v=$(echo -v); x=scratch.txt; echo a > scratch.txt; printf $v x %s notes.txt; rm \"$x\"",
    "v=$(echo -v); x=scratch.txt; printf $v x %s notes.txt; git checkout \"$x\"",
    "v=-v; x=scratch.txt; printf $v x %s notes.txt; rm \"$x\"",
    "x=scratch.txt; printf $MADE x %s notes.txt; rm \"$x\"",
    "x=scratch.txt; printf \"$(cat list)\" x %s notes.txt; rm \"$x\"",
    "x=scratch.txt; builtin printf $MADE x %s notes.txt; rm \"$x\"",
    "x=scratch.txt; printf -v \"$MADE\" %s notes.txt; rm \"$x\"",
    "x=scratch.txt; printf [-]v x %s notes.txt; rm \"$x\"",
];

fn outside(command: &str) -> [Option<String>; 2] {
    let mut online = started();
    let place = Place::new(online.folder.path(), &[], &[], None);
    online.reach(false, place);
    [started().shell(false, command), online.shell(true, command)]
}

fn asked_for_a_known_name(command: &str) -> Vec<String> {
    let new = |held: &String| held.contains(LOSES);
    let inside = started().shell(true, command);
    let beyond = outside(command).into_iter().flatten().filter(new);
    let held = inside.into_iter().chain(beyond);
    held.map(|held| format!("{command}: {held}")).collect()
}

#[test]
fn a_name_set_once_to_a_written_word_is_judged_as_that_word() {
    let mut missed = Vec::new();
    for (command, written) in AS_WRITTEN.iter().chain(PRINTED) {
        assert_eq!(started().shell(true, written), None, "{written}");
        missed.extend(asked_for_a_known_name(command));
        let named = outside(command);
        let mut both = outside(written).into_iter().zip(named);
        if both.any(|(written, named)| written.is_some() && named.is_none()) {
            missed.push(format!("asks less than {written}: {command}"));
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn a_file_mktemp_made_may_be_removed() {
    let missed: Vec<String> = TEMPORARY
        .iter()
        .flat_map(|command| asked_for_a_known_name(command))
        .collect();
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn a_path_that_may_not_be_temporary_stays_with_the_user() {
    asks_everywhere(NOT_TEMPORARY, LOSES);
}

#[test]
fn a_known_name_keeps_every_other_rule() {
    for command in ASKED_BEFORE {
        assert!(started().shell(true, command).is_some(), "{command}");
        assert!(started().shell(false, command).is_some(), "{command}");
    }
}

#[test]
fn a_name_that_may_be_another_stays_with_the_user() {
    asks_everywhere(STILL_UNKNOWN, LOSES);
}

#[test]
fn a_name_printf_may_have_set_stays_with_the_user() {
    asks_everywhere(SET_BY_PRINTF, LOSES);
    let decoy = "v=$(echo -v); x=/tmp/made-up; printf $v x %s notes.txt; rm -rf \"$x\"";
    assert!(started().shell(true, decoy).is_some());
    assert!(started().shell(false, decoy).is_some());
}

#[test]
fn a_loop_over_written_names_is_tried_in_the_sandbox_first() {
    for command in [
        "for f in notes.txt other.txt; do rm \"$f\"; done",
        "T=$(mktemp); echo x > \"$T\"; rm \"$T\"",
    ] {
        for field in ["unsandboxed", "network"] {
            assert!(tried_first(&mut started(), command, field), "{command}");
        }
    }
}
