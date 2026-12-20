use super::*;
use crate::sessions::testutil::TempDir;

fn store(dir: &TempDir) -> ChromeStore {
    ChromeStore::new(file(dir.root()))
}

#[test]
fn a_missing_file_holds_no_choices() {
    let dir = TempDir::new("codex-chrome");
    assert!(store(&dir).load().sessions.is_empty());
}

#[test]
fn a_saved_choice_comes_back_from_a_new_store() {
    let dir = TempDir::new("codex-chrome");
    let mut choices = Choices::default();
    choices.set("a", true);
    choices.set("b", false);
    assert!(store(&dir).save(&choices));
    let again = store(&dir).load();
    assert_eq!(again.sessions.get("a"), Some(&true));
    assert_eq!(again.sessions.get("b"), Some(&false));
}

#[test]
fn a_damaged_file_reads_as_empty() {
    let dir = TempDir::new("codex-chrome");
    let path = file(dir.root());
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, b"damaged").expect("write");
    assert!(store(&dir).load().sessions.is_empty());
}

#[test]
fn the_oldest_choices_go_first_and_the_new_one_stays() {
    let mut choices = Choices::default();
    for n in 0..=MAX_SESSIONS {
        choices.set(&format!("s{n:05}"), true);
    }
    choices.set("z-last", false);
    assert_eq!(choices.sessions.len(), MAX_SESSIONS);
    assert_eq!(choices.sessions.get("z-last"), Some(&false));
}

#[test]
fn saves_made_at_once_all_stay() {
    let dir = TempDir::new("codex-chrome");
    let store = store(&dir);
    let threads: Vec<_> = (0..16)
        .map(|n| {
            let store = store.clone();
            std::thread::spawn(move || {
                for round in 0..8 {
                    let name = format!("s-{n}-{round}");
                    assert!(store.update(|saved| saved.set(&name, true)));
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("joined");
    }
    assert_eq!(store.load().sessions.len(), 16 * 8);
}
