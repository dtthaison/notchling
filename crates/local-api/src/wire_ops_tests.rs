use crate::ops;
use std::collections::HashSet;

fn lines(source: &str) -> Vec<(String, String)> {
    source
        .lines()
        .map(|line| {
            let name = line
                .strip_prefix("pub const ")
                .and_then(|rest| rest.split(':').next())
                .unwrap_or_else(|| panic!("not a constant: {line}"));
            let op = line.split('"').nth(1).unwrap_or_else(|| panic!("{line}"));
            (name.to_owned(), op.to_owned())
        })
        .collect()
}

#[test]
fn each_family_file_lists_its_ops_sorted() {
    for source in ops::SOURCES {
        let ops: Vec<String> = lines(source).into_iter().map(|(_, op)| op).collect();
        assert!(!ops.is_empty());
        assert!(ops.windows(2).all(|w| w[0] < w[1]), "{ops:?}");
    }
}

#[test]
fn no_op_or_constant_is_listed_twice() {
    let mut names = HashSet::new();
    let mut seen = HashSet::new();
    for source in ops::SOURCES {
        for (name, op) in lines(source) {
            assert!(names.insert(name.clone()), "{name}");
            assert!(seen.insert(op.clone()), "{op}");
        }
    }
}
