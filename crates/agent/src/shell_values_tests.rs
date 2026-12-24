use super::*;
use std::path::Path;

fn seen(line: &str, command: &str) -> Vec<String> {
    let texts = [line.to_string()];
    let values = Values::of(&texts);
    let walk = Walk::new(Some(Path::new("/project")));
    let raw = split(command).commands.remove(0);
    let read = values.readings(&raw, &walk);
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
