use super::*;

#[test]
fn a_list_that_cannot_be_read_says_every_folder_is_in_use() {
    let folder = std::env::temp_dir().join(format!("nl-pids-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    assert!(Pids::of(Vec::new).in_folder(&folder));
    #[cfg(unix)]
    assert!(!Pids::of(|| vec![std::process::id()]).in_folder(&folder));
    let _ = std::fs::remove_dir_all(&folder);
}
