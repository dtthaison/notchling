#![cfg(unix)]
use super::paths::confine;
use std::path::PathBuf;

fn roots(dir: &std::path::Path) -> Vec<PathBuf> {
    vec![dir.to_path_buf()]
}

#[test]
fn a_path_inside_the_folder_resolves_and_a_new_file_does_too() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    std::fs::write(cwd.join("a.txt"), "x").unwrap();
    assert_eq!(
        confine(&cwd, &roots(&cwd), "a.txt").unwrap(),
        cwd.join("a.txt")
    );
    assert_eq!(
        confine(&cwd, &roots(&cwd), "sub/dir/new.txt").unwrap(),
        cwd.join("sub/dir/new.txt")
    );
}

#[test]
fn dot_dot_and_absolute_paths_that_leave_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let other = tempfile::tempdir().unwrap();
    assert!(confine(&cwd, &roots(&cwd), "../x").is_err());
    assert!(confine(&cwd, &roots(&cwd), "sub/../../x").is_err());
    let abs = other.path().join("f");
    assert!(confine(&cwd, &roots(&cwd), abs.to_str().unwrap()).is_err());
    assert!(confine(&cwd, &roots(&cwd), "").is_err());
}

#[cfg(unix)]
#[test]
fn a_link_that_escapes_is_refused_even_for_a_new_file_below_it() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("secret"), "s").unwrap();
    std::os::unix::fs::symlink(other.path(), cwd.join("out")).unwrap();
    std::os::unix::fs::symlink(other.path().join("nowhere"), cwd.join("dangling")).unwrap();
    assert!(confine(&cwd, &roots(&cwd), "out/secret").is_err());
    assert!(confine(&cwd, &roots(&cwd), "out/new.txt").is_err());
    assert!(confine(&cwd, &roots(&cwd), "dangling").is_err());
    let two = vec![cwd.clone(), other.path().canonicalize().unwrap()];
    assert!(confine(&cwd, &two, "out/secret").is_ok());
}

#[cfg(unix)]
#[test]
fn a_link_that_stays_inside_is_fine() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().canonicalize().unwrap();
    std::fs::write(cwd.join("real"), "x").unwrap();
    std::os::unix::fs::symlink(cwd.join("real"), cwd.join("alias")).unwrap();
    assert_eq!(
        confine(&cwd, &roots(&cwd), "alias").unwrap(),
        cwd.join("real")
    );
}
