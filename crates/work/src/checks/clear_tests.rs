use super::*;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::PathBuf;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-clear-{name}-{}", std::process::id())),
    );
    let _ = remove_tree(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(target_os = "macos")]
fn fixed(path: &Path) {
    let name = named(path.as_os_str()).unwrap();
    assert_eq!(
        unsafe { libc::lchflags(name.as_ptr(), libc::UF_IMMUTABLE) },
        0
    );
}

#[test]
fn a_tree_goes_with_its_links_and_what_they_point_to_stays() {
    let dir = temp("links");
    let kept = dir.join("kept");
    std::fs::create_dir_all(kept.join("inner")).unwrap();
    std::fs::write(kept.join("inner/file"), "x").unwrap();
    let tree = dir.join("tree");
    std::fs::create_dir_all(tree.join("a/b/c")).unwrap();
    std::fs::write(tree.join("a/b/file"), "x").unwrap();
    symlink(&kept, tree.join("a/link")).unwrap();
    symlink(kept.join("inner/file"), tree.join("a/b/file-link")).unwrap();
    remove_tree(&tree).unwrap();
    assert!(!tree.exists());
    assert!(kept.join("inner/file").exists());
}

#[test]
fn a_link_in_the_place_of_the_tree_is_removed_alone() {
    let dir = temp("root-link");
    let kept = dir.join("kept");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("file"), "x").unwrap();
    symlink(&kept, dir.join("tree")).unwrap();
    remove_tree(&dir.join("tree")).unwrap();
    assert!(dir.join("tree").symlink_metadata().is_err());
    assert!(kept.join("file").exists());
}

#[test]
fn folders_nobody_may_open_go_too() {
    let dir = temp("modes");
    let tree = dir.join("tree");
    std::fs::create_dir_all(tree.join("shut/inner")).unwrap();
    std::fs::write(tree.join("shut/inner/file"), "x").unwrap();
    for shut in ["shut/inner", "shut"] {
        let none = std::fs::Permissions::from_mode(0o000);
        std::fs::set_permissions(tree.join(shut), none).unwrap();
    }
    remove_tree(&tree).unwrap();
    assert!(!tree.exists());
}

#[cfg(target_os = "macos")]
#[test]
fn a_file_that_must_not_change_goes_and_the_file_behind_a_link_keeps_its_flag() {
    use std::os::macos::fs::MetadataExt;
    let dir = temp("flags");
    let kept = dir.join("kept");
    std::fs::write(&kept, "x").unwrap();
    let tree = dir.join("tree");
    std::fs::create_dir_all(tree.join("inner")).unwrap();
    std::fs::write(tree.join("inner/file"), "x").unwrap();
    symlink(&kept, tree.join("inner/link")).unwrap();
    for path in [
        kept.clone(),
        tree.join("inner/file"),
        tree.join("inner/link"),
        tree.join("inner"),
        tree.clone(),
    ] {
        fixed(&path);
    }
    remove_tree(&tree).unwrap();
    assert!(!tree.exists());
    assert_eq!(
        std::fs::metadata(&kept).unwrap().st_flags() & libc::UF_IMMUTABLE,
        libc::UF_IMMUTABLE
    );
    remove_tree(&kept).unwrap();
}

#[test]
fn a_very_deep_tree_goes_without_running_out_of_files() {
    let dir = temp("deep");
    let tree = dir.join("tree");
    std::fs::create_dir(&tree).unwrap();
    let mut at = folder(libc::AT_FDCWD, &named(tree.as_os_str()).unwrap()).unwrap();
    for _ in 0..600 {
        done(unsafe { libc::mkdirat(at.as_raw_fd(), c"d".as_ptr(), 0o700) }).unwrap();
        at = folder(at.as_raw_fd(), c"d").unwrap();
    }
    drop(at);
    remove_tree(&tree).unwrap();
    assert!(!tree.exists());
}

#[test]
fn nothing_there_is_fine() {
    let dir = temp("none");
    remove_tree(&dir.join("gone")).unwrap();
    remove_tree(&dir.join("gone/deeper")).unwrap();
}
