use super::*;
use crate::shell_reader::flatten;
use std::path::Path;

fn seen(line: &str, command: &str) -> Vec<String> {
    let mut flat = Flat::default();
    flatten(line, &mut flat, 0).unwrap();
    let values = Values::of(&flat).unwrap();
    let raw = split(command).commands.remove(0);
    let read = values.readings(&raw, &Dirs::one(Some(Path::new("/project"))), &[]);
    read.into_iter().map(|cmd| cmd.words.join(" ")).collect()
}

#[test]
fn every_value_a_variable_may_have_is_tried() {
    for (line, found) in [
        ("d=build", vec!["rm build"]),
        ("d=build; d=src", vec!["rm build", "rm src"]),
        ("d=build; if x; then d=src; fi", vec!["rm build", "rm src"]),
        ("export d=build", vec!["rm build"]),
        ("for d in a b", vec!["rm a", "rm b"]),
        ("a=x; d=$a/y", vec!["rm x/y"]),
        ("a=x; a=z; d=$a/y", vec!["rm x/y", "rm z/y"]),
        ("a=x; b=$a/1; d=$b/2", vec!["rm x/1/2"]),
        ("ls", vec!["rm $d"]),
        ("dd=build", vec!["rm $d"]),
    ] {
        assert_eq!(seen(line, "rm $d"), found, "{line}");
    }
}

#[test]
fn a_value_that_cannot_be_known_stays_a_variable() {
    for line in [
        "read d",
        "read -r d",
        "read 'd?Name'",
        "printf -v d x",
        "mapfile -t d",
        "getopts ab d",
        "let d=1",
        "for d",
        "d=$d/x",
    ] {
        let found = seen(line, "rm $d");
        assert!(
            found.iter().all(|one| one.contains('$')),
            "{line}: {found:?}"
        );
        let found = seen(&format!("d=build; {line}"), "rm $d");
        assert!(
            found.iter().any(|one| one.contains('$')),
            "{line}: {found:?}"
        );
    }
    assert_eq!(seen("d=build; d+=/../src", "rm $d"), ["rm $d", "rm build"]);
}

#[test]
fn several_variables_are_combined_and_too_many_are_given_up() {
    assert_eq!(
        seen("a=1; a=2; b=3; b=4", "cp $a $b"),
        ["cp 1 3", "cp 1 4", "cp 2 3", "cp 2 4"]
    );
    let many: String = (0..30).map(|n| format!("a={n}; b={n}; ")).collect();
    assert_eq!(seen(&many, "cp $a $b"), ["cp $a $b"]);
    assert_eq!(seen("a=1", "cp $PWD/x $a"), ["cp /project/x 1"]);
}

#[test]
fn an_unquoted_value_is_also_read_as_the_shell_splits_it() {
    let words = |line: &str, command: &str| {
        let mut flat = Flat::default();
        flatten(line, &mut flat, 0).unwrap();
        let raw = split(command).commands.remove(0);
        let read = Values::of(&flat)
            .unwrap()
            .readings(&raw, &Dirs::unknown(), &[]);
        read.into_iter().map(|cmd| cmd.words).collect::<Vec<_>>()
    };
    assert_eq!(
        words("d='a b'", "rm $d"),
        [vec!["rm", "a", "b"], vec!["rm", "a b"]]
    );
    assert_eq!(words("d='a b'", "rm \"$d\""), [vec!["rm", "a b"]]);
    assert_eq!(
        words("d=", "rm $d x"),
        [vec!["rm", "x"], vec!["rm", "", "x"]]
    );
    assert_eq!(words("d=", "rm \"$d\" x"), [vec!["rm", "", "x"]]);
}

#[test]
fn a_value_that_grows_without_end_is_given_up() {
    let mut line = String::from("a=0123456789");
    for (name, from) in ('b'..='z').zip('a'..) {
        line.push_str(&format!("; {name}={}", format!("${from}").repeat(50)));
    }
    let found = seen(&line, "rm $z");
    assert!(found.iter().all(|one| one.contains('$')));
    assert!(found.iter().all(|one| one.len() < 64 * 1024));
}

#[test]
fn twenty_thousand_names_settle_at_once() {
    let names: String = (0..20_000).map(|n| format!("a{n}=$b{n};")).collect();
    let mut flat = crate::shell_reader::Flat::default();
    crate::shell_reader::flatten(&names, &mut flat, 0).unwrap();
    let started = std::time::Instant::now();
    super::Values::of(&flat).unwrap();
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(20), "{took:?}");
}
