use crate::topics;
use std::collections::HashSet;

#[test]
fn every_area_file_is_registered() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/wire/topics");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .filter(|stem| stem != "mod")
        .collect();
    files.sort();
    let mut registered: Vec<&str> = topics::AREAS.to_vec();
    registered.sort_unstable();
    assert_eq!(files, registered);
}

#[test]
fn no_topic_or_constant_is_listed_twice() {
    let mut names = HashSet::new();
    let mut values = HashSet::new();
    for line in topics::SOURCES.iter().flat_map(|source| source.lines()) {
        let name = line
            .strip_prefix("pub const ")
            .and_then(|rest| rest.split(':').next())
            .unwrap_or_else(|| panic!("not a constant: {line}"));
        assert!(names.insert(name), "{name}");
        if let Some(value) = line.split('"').nth(1) {
            assert!(values.insert(value), "{value}");
        }
    }
}
