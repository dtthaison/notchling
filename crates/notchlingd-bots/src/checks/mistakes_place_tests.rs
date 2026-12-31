use super::*;
use crate::checks_mistakes::place::mount_of;

fn made_on(r: &Rig, disk: &Path) -> (String, PathBuf) {
    let project = repo(&disk.join("project"));
    hits(r, &project);
    let id = card_id(&project.display().to_string(), PRINT);
    assert!(open_card(r, &id), "{:?}", r.inbox.items());
    (id, project)
}

#[test]
fn a_card_stays_when_its_disk_left_an_empty_mount_folder_behind() {
    let r = rig("card-mount-left");
    let disk = r.dir.join("disk");
    let (id, project) = made_on(&r, &disk);
    let mut item = r.inbox.own_item(&id).unwrap();
    item.open.as_mut().unwrap()["mount"] = json!(disk.display().to_string());
    r.inbox.raise(item, None);
    std::fs::remove_dir_all(&project).unwrap();
    r.checks.sweep();
    assert!(open_card(&r, &id), "{:?}", r.inbox.items());
    assert_eq!(row_of(&r, PRINT)["state"], "proposed");
}

#[test]
fn a_deleted_clone_on_a_disk_that_is_still_there_closes_its_card() {
    let r = rig("card-mount-same");
    let (id, project) = made_on(&r, &r.dir.join("disk"));
    std::fs::remove_dir_all(&project).unwrap();
    r.checks.sweep();
    assert_eq!(r.inbox.own_item(&id).unwrap().state, State::Withdrawn);
}

#[test]
fn a_mount_is_found_from_the_nearest_folder_that_is_there() {
    let media = Path::new("media");
    let disk = media.join("disk");
    let code = disk.join("code");
    let clone = code.join("project");
    let mounted = |at: &Path| match at {
        at if at == disk || at == code => Some(2),
        at if at == media || at.as_os_str().is_empty() => Some(1),
        _ => None,
    };
    assert_eq!(mount_of(&clone, mounted), Some(disk.clone()));
    let unmounted = |at: &Path| (at != code && at != clone).then_some(1);
    assert_eq!(mount_of(&clone, unmounted), Some(PathBuf::new()));
    assert_eq!(mount_of(&clone, |_| None), None);
}
