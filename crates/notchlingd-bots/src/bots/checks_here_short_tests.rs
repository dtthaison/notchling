use super::*;
use crate::bots_checks::tests::temp;

fn places(tag: &str) -> (PathBuf, PathBuf) {
    let dir = std::fs::canonicalize(temp(tag)).unwrap();
    let (notes, parent) = (dir.join("notes"), dir.join("parent"));
    std::fs::create_dir(&parent).unwrap();
    (notes, parent)
}

fn names(folder: &Path) -> Vec<String> {
    let all = entries(folder);
    all.iter().map(|path| named(path).to_string()).collect()
}

#[test]
fn a_short_folder_has_a_random_name_and_goes_with_its_note() {
    let (notes, parent) = places("short-one");
    let one = ShortFolder::new(&notes, &parent).unwrap();
    let two = ShortFolder::new(&notes, &parent).unwrap();
    assert_ne!(one.at, two.at);
    assert!(plain(named(&one.at)) && plain(named(&two.at)));
    assert_eq!(names(&notes).len(), 2);
    std::fs::write(one.at.join("file"), "x").unwrap();
    drop(one);
    assert_eq!(names(&notes), [named(&two.at)]);
    assert_eq!(names(&parent), [named(&two.at)]);
    drop(two);
    assert!(names(&notes).is_empty() && names(&parent).is_empty());
}

#[test]
fn a_socket_in_the_folder_of_a_room_has_room_for_its_name() {
    let longest = short_root()
        .join(new_name().unwrap())
        .join("10")
        .join("nlt.XXXXXX");
    if cfg!(target_os = "macos") {
        assert!(longest.as_os_str().len() <= 44, "{longest:?}");
    }
}

#[cfg(unix)]
#[test]
fn nobody_else_may_open_it() {
    use std::os::unix::fs::PermissionsExt;
    let (notes, parent) = places("short-mode");
    let own = ShortFolder::new(&notes, &parent).unwrap();
    let mode = std::fs::metadata(&own.at).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[cfg(unix)]
#[test]
fn a_name_somebody_took_is_never_used_and_what_is_there_stays() {
    let (notes, parent) = places("short-taken");
    let away = parent.join("away");
    std::fs::create_dir(&away).unwrap();
    let taken = ["nl-00000000000a", "nl-00000000000b"];
    std::fs::create_dir(parent.join(taken[0])).unwrap();
    std::os::unix::fs::symlink(&away, parent.join(taken[1])).unwrap();
    for name in taken {
        let refused = ShortFolder::named(name, &notes, &parent).err().unwrap();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert!(names(&notes).is_empty());
        assert!(parent.join(name).exists());
    }
}

#[cfg(unix)]
#[test]
fn what_a_crash_left_goes_and_what_nobody_noted_stays() {
    let (notes, parent) = places("short-crash");
    let left = ShortFolder::new(&notes, &parent).unwrap();
    std::fs::create_dir(left.at.join("0")).unwrap();
    std::mem::forget(left);
    std::fs::create_dir(parent.join("nl-0123456789ab")).unwrap();
    std::fs::write(notes.join("nl-00000000000c"), "").unwrap();
    std::fs::write(parent.join("nl-00000000000d"), "x").unwrap();
    std::fs::write(notes.join("nl-00000000000d"), "").unwrap();
    std::fs::create_dir(parent.join("odd")).unwrap();
    std::fs::write(notes.join("odd"), "").unwrap();
    assert!(remove_left(&notes, &parent));
    assert!(names(&notes).is_empty());
    let mut stays = names(&parent);
    stays.sort();
    assert_eq!(stays, ["nl-00000000000d", "nl-0123456789ab", "odd"]);
}

#[cfg(unix)]
#[test]
fn a_folder_that_can_not_be_removed_keeps_its_note() {
    use std::os::unix::fs::PermissionsExt;
    let (notes, parent) = places("short-stays");
    let left = ShortFolder::new(&notes, &parent).unwrap();
    std::mem::forget(left);
    let mode = |bits| {
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    mode(0o500);
    let first = remove_left(&notes, &parent);
    let kept = names(&notes).len();
    mode(0o700);
    assert!(!first);
    assert_eq!(kept, 1);
    assert!(remove_left(&notes, &parent));
    assert!(names(&notes).is_empty() && names(&parent).is_empty());
}
