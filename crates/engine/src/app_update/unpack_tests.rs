use super::unpack::{entries_ok, entry_ok, inspect, stays_inside};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn scratch() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let leaf = format!("nl-unpack-{}-{n}", std::process::id());
    let dir = std::env::temp_dir().join(leaf);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn zip_entries_with_parent_or_absolute_paths_are_refused() {
    assert!(entry_ok("Notchling.app/Contents/Info.plist"));
    assert!(entry_ok("Notchling.app/"));
    assert!(!entry_ok("../evil"));
    assert!(!entry_ok("Notchling.app/../../evil"));
    assert!(!entry_ok("/etc/evil"));
    assert!(!entry_ok(""));
    assert!(entries_ok("Notchling.app/\nNotchling.app/Contents/\n").is_ok());
    assert!(entries_ok("Notchling.app/\n../x\n").is_err());
}

#[test]
fn links_must_stay_inside_the_unpacked_folder() {
    let root = Path::new("unpacked");
    let versions = root.join("Notchling.app").join("Versions");
    let link = versions.join("Current");
    assert!(stays_inside(root, &link, Path::new("A")));
    assert!(stays_inside(root, &link, &Path::new("..").join("Other")));
    let up = Path::new("..").join("..").join("..").join("etc");
    assert!(!stays_inside(root, &link, &up));
    let absolute = std::env::temp_dir().join("etc");
    assert!(!stays_inside(root, &link, &absolute));
}

#[test]
fn the_unpacked_app_must_be_a_real_folder_within_the_size_cap() {
    let root = scratch();
    assert!(inspect(&root, "Notchling.app", 1024).is_err());
    let contents = root.join("Notchling.app").join("Contents");
    std::fs::create_dir_all(&contents).unwrap();
    std::fs::write(contents.join("Info.plist"), vec![0u8; 100]).unwrap();
    assert!(inspect(&root, "Notchling.app", 1024).is_ok());
    assert!(inspect(&root, "Notchling.app", 50).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_link_leaving_the_folder_or_a_linked_app_is_refused() {
    let root = scratch();
    let outside = scratch();
    std::os::unix::fs::symlink(&outside, root.join("Notchling.app")).unwrap();
    assert!(inspect(&root, "Notchling.app", 1024).is_err());
    std::fs::remove_file(root.join("Notchling.app")).unwrap();
    let contents = root.join("Notchling.app").join("Contents");
    std::fs::create_dir_all(&contents).unwrap();
    std::os::unix::fs::symlink(&outside, contents.join("escape")).unwrap();
    assert!(inspect(&root, "Notchling.app", 1024).is_err());
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&outside);
}
