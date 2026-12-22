use super::*;

#[test]
fn every_area_file_is_joined_once() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/daemon/groups");
    let mut files: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .filter(|stem| stem != "mod")
        .collect();
    files.sort();
    let mut registered = AREA_NAMES.to_vec();
    registered.sort_unstable();
    assert_eq!(files, registered);
    assert_eq!(AREAS.len(), AREA_NAMES.len());
}
