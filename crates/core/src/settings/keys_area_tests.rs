use super::*;
use std::collections::HashSet;

#[test]
fn every_area_file_is_registered() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/settings/keys");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let mut registered = AREA_NAMES.to_vec();
    registered.sort_unstable();
    assert_eq!(files, registered);
}

#[test]
fn every_area_key_is_in_the_joined_list_once() {
    let joined: Vec<&str> = KEYS.iter().map(|k| k.name).collect();
    let areas: Vec<&str> = AREAS
        .iter()
        .flat_map(|a| a.iter())
        .map(|k| k.name)
        .collect();
    assert_eq!(joined, areas);
    let mut seen = HashSet::new();
    for name in joined {
        assert!(seen.insert(name), "{name}");
    }
}
