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

#[test]
fn every_family_file_is_registered() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wire/ops");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .filter(|stem| stem != "mod")
        .collect();
    files.sort();
    let mut registered: Vec<String> = ops::FAMILIES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    registered.sort();
    assert_eq!(files, registered);
}
