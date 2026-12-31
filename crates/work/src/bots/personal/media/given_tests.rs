use super::super::home::BotHome;
use super::super::taint::RunMarks;
use super::given::{clear, files_of, TurnFiles, GIVEN_DIR, GIVEN_HEAD};
use super::sniff::{claimed_mime, extension_of};
use super::sniff_tests::{jpeg, png};
use super::store::{MediaStore, Put};
use super::tempfile::{self, TempDir};
use super::{MediaError, Origin, Trust};

struct Rig {
    _dir: TempDir,
    home: BotHome,
    store: MediaStore,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let home = BotHome::new(dir.path(), "personal", "assistant").unwrap();
    std::fs::create_dir_all(home.root()).unwrap();
    let store = MediaStore::for_bot(dir.path(), &home, None);
    Rig {
        _dir: dir,
        home,
        store,
    }
}

impl Rig {
    fn put(&mut self, bytes: &[u8], private: bool, trust: Trust) -> String {
        let mut put = Put::new(bytes, Origin::Owner, trust, 1);
        put.private = private;
        self.store.put(put).unwrap().item.id
    }

    fn given(&self) -> Vec<String> {
        let turns = std::fs::read_dir(self.home.root().join(GIVEN_DIR));
        let turns = turns.into_iter().flatten().flatten();
        turns
            .flat_map(|turn| files_of(&self.home, turn.file_name().to_str()).unwrap())
            .map(|(path, _)| path)
            .collect()
    }
}

#[test]
fn a_turn_has_its_own_files_and_no_other_until_it_ends() {
    let mut r = rig();
    let (one, two) = (png(8, 8), jpeg(8, 8));
    let first = r.put(&one, false, Trust::Owner);
    let second = r.put(&two, false, Trust::Owner);
    let files =
        TurnFiles::lay_out(&r.store, &r.home, ("t1", std::slice::from_ref(&first))).unwrap();
    let path = format!("given/t1/{first}.png");
    assert_eq!(
        files_of(&r.home, Some("t1")).unwrap(),
        [(path.clone(), one)]
    );
    assert!(files.lines().contains(GIVEN_HEAD));
    assert!(files.lines().contains(&format!("- {path} (image/png)\n")));
    assert!(files.marks().is_clean());
    drop(files);
    assert!(r.given().is_empty());
    let files =
        TurnFiles::lay_out(&r.store, &r.home, ("t2", std::slice::from_ref(&second))).unwrap();
    assert_eq!(r.given(), [format!("given/t2/{second}.jpg")]);
    drop(files);
    let none = TurnFiles::lay_out(&r.store, &r.home, ("t3", &[])).unwrap();
    assert_eq!(none.lines(), "");
    assert!(!r.home.root().join(GIVEN_DIR).join("t3").exists());
}

#[test]
fn the_marks_of_every_file_are_counted() {
    let mut r = rig();
    let private = r.put(&png(8, 8), true, Trust::Owner);
    let outside = r.put(&png(9, 9), false, Trust::Outside);
    let marks = |ids: &[String]| {
        let files = TurnFiles::lay_out(&r.store, &r.home, ("t1", ids)).unwrap();
        files.marks()
    };
    assert!(marks(std::slice::from_ref(&private)).private);
    assert_eq!(marks(std::slice::from_ref(&outside)), RunMarks::OUTSIDE);
    assert_eq!(marks(&[private, outside]), RunMarks::GUARDED);
}

#[test]
fn what_a_crash_left_is_gone_before_the_next_turn_and_at_a_start() {
    let r = rig();
    let left = r.home.root().join(GIVEN_DIR).join("t0");
    let leave = || {
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("m1.png"), b"x").unwrap();
    };
    leave();
    TurnFiles::lay_out(&r.store, &r.home, ("t1", &[])).unwrap();
    assert!(!left.exists());
    leave();
    clear(&r.home).unwrap();
    assert!(!r.home.root().join(GIVEN_DIR).exists());
}

#[cfg(unix)]
#[test]
fn a_link_the_run_put_there_is_removed_and_not_followed() {
    let mut r = rig();
    let id = r.put(&png(8, 8), false, Trust::Owner);
    let elsewhere = r.home.root().join("work");
    std::fs::create_dir_all(elsewhere.join("t1")).unwrap();
    std::fs::write(elsewhere.join("t1/mine"), b"x").unwrap();
    std::os::unix::fs::symlink(&elsewhere, r.home.root().join(GIVEN_DIR)).unwrap();
    let files = TurnFiles::lay_out(&r.store, &r.home, ("t1", &[id])).unwrap();
    assert_eq!(std::fs::read_dir(elsewhere.join("t1")).unwrap().count(), 1);
    drop(files);
    assert!(elsewhere.join("t1/mine").exists());
}

#[test]
fn a_file_that_is_gone_or_changed_gives_the_turn_none_at_all() {
    let mut r = rig();
    let good = r.put(&png(8, 8), false, Trust::Owner);
    let bad = r.put(&png(9, 9), false, Trust::Owner);
    let sha = r.store.get(&bad).unwrap().sha256.clone();
    std::fs::write(r.store.blob_path(&sha).unwrap(), b"other").unwrap();
    let lay = |ids: &[String]| TurnFiles::lay_out(&r.store, &r.home, ("t1", ids)).map(|_| ());
    assert_eq!(lay(&[good.clone(), bad]), Err(MediaError::Corrupt));
    assert!(r.given().is_empty());
    assert_eq!(lay(&[good, "nope".into()]), Err(MediaError::NotFound));
    assert!(r.given().is_empty());
}

#[test]
fn every_known_type_has_the_name_a_tool_knows_it_by() {
    for ext in ["png", "jpg", "gif", "webp", "pdf", "mp4", "docx", "csv"] {
        let mime = claimed_mime(ext).unwrap();
        assert_eq!(extension_of(mime), ext);
    }
    assert_eq!(extension_of("application/x-unknown"), "bin");
}
