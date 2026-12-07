use super::*;
use crate::delegate::test_support::scratch;

#[test]
fn a_new_changed_or_removed_file_is_a_change_and_nothing_is_not() {
    let root = scratch("changes");
    std::fs::write(root.join("a.txt"), "one").unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let before = take(&root);
    assert!(unchanged(&before, &root));
    std::fs::write(root.join("sub/b.txt"), "x").unwrap();
    assert!(!unchanged(&before, &root));
    std::fs::remove_file(root.join("sub/b.txt")).unwrap();
    assert!(unchanged(&before, &root));
    std::fs::write(root.join("a.txt"), "three").unwrap();
    assert!(!unchanged(&before, &root));
}

#[test]
fn build_and_git_folders_are_not_looked_at() {
    let root = scratch("changes-skip");
    std::fs::create_dir_all(root.join("target")).unwrap();
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let before = take(&root);
    std::fs::write(root.join("target/x"), "x").unwrap();
    std::fs::write(root.join(".git/y"), "y").unwrap();
    assert!(unchanged(&before, &root));
}

#[test]
fn an_unreadable_folder_is_never_called_unchanged() {
    let root = scratch("changes-gone").join("missing");
    let before = take(&root);
    assert!(before.is_none());
    assert!(!unchanged(&before, &root));
}
