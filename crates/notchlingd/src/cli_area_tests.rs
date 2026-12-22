use super::*;
use std::collections::HashSet;

#[test]
fn every_area_file_is_registered() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cli");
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
fn every_area_command_is_joined_once_and_parses_to_itself() {
    let mut seen = HashSet::new();
    for command in AREAS.iter().flat_map(|a| a.iter()) {
        assert!(seen.insert(command.name), "{}", command.name);
        assert!(
            !crate::reads_cli::NAMES.contains(&command.name),
            "{} is also a read",
            command.name
        );
        assert_eq!(
            parse([command.name.to_string(), "word".to_string()]),
            Ok(Command::Run {
                name: command.name,
                args: vec!["word".into()]
            })
        );
    }
}
