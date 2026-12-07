use super::*;

fn data_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-isolation-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_version_is_verified_only_after_it_is_recorded() {
    let dir = data_dir("record");
    assert!(!is_verified(&dir, "1.5.22"));
    assert!(record(&dir, "1.5.22"));
    assert!(is_verified(&dir, "1.5.22"));
    assert!(!is_verified(&dir, "1.5.23"));
    assert!(record(&dir, "1.5.23"));
    assert!(record(&dir, "1.5.23"));
    assert!(is_verified(&dir, "1.5.22"));
    assert!(is_verified(&dir, "1.5.23"));
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert_eq!(text.matches("1.5.23").count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_broken_file_verifies_nothing() {
    let dir = data_dir("broken");
    std::fs::write(dir.join(FILE), "not json").unwrap();
    assert!(!is_verified(&dir, "1.5.22"));
    assert!(record(&dir, "1.5.22"));
    assert!(is_verified(&dir, "1.5.22"));
    let _ = std::fs::remove_dir_all(&dir);
}
