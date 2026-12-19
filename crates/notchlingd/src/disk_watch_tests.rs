use super::*;
use crate::disk::GB;
use std::path::Path;

#[derive(Default)]
struct Book {
    raised: Mutex<Vec<Item>>,
    withdrawn: Mutex<Vec<String>>,
}

impl Notices for Book {
    fn raise(&self, item: Item) {
        self.raised.lock().unwrap().push(item);
    }

    fn withdraw(&self, id: &str) {
        self.withdrawn.lock().unwrap().push(id.to_string());
    }
}

struct Fake;

impl FreeSpace for Fake {
    fn space(&self, _path: &Path) -> Option<Space> {
        None
    }
}

fn space(free_gb: u64) -> Option<Space> {
    Some(Space {
        free: free_gb * GB,
        total: 500 * GB,
    })
}

fn watch() -> (Arc<Book>, DiskWatch) {
    let book = Arc::new(Book::default());
    let watch = DiskWatch::new(PathBuf::from("/nowhere"), Arc::new(Fake), book.clone());
    (book, watch)
}

#[test]
fn under_the_threshold_it_warns_once_naming_the_free_space() {
    let (book, watch) = watch();
    watch.check(space(20), Thresholds::default(), 1000);
    watch.check(space(20), Thresholds::default(), 2000);
    let raised = book.raised.lock().unwrap();
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].id, "disk-low:1000");
    assert_eq!(raised[0].kind, Kind::Notice);
    assert!(raised[0].detail.contains("20 GB"), "{}", raised[0].detail);
    assert!(raised[0].detail.contains("500 GB"), "{}", raised[0].detail);
}

#[test]
fn a_change_in_free_space_updates_the_same_item() {
    let (book, watch) = watch();
    watch.check(space(20), Thresholds::default(), 1000);
    watch.check(space(18), Thresholds::default(), 2000);
    let raised = book.raised.lock().unwrap();
    assert_eq!(raised.len(), 2);
    assert_eq!(raised[1].id, "disk-low:1000");
    assert!(raised[1].detail.contains("18 GB"));
}

#[test]
fn above_the_threshold_it_clears_itself_and_a_new_drop_raises_a_fresh_id() {
    let (book, watch) = watch();
    watch.check(space(20), Thresholds::default(), 1000);
    watch.check(space(31), Thresholds::default(), 2000);
    assert_eq!(*book.withdrawn.lock().unwrap(), vec!["disk-low:1000"]);
    watch.check(space(31), Thresholds::default(), 3000);
    assert_eq!(book.withdrawn.lock().unwrap().len(), 1);
    watch.check(space(10), Thresholds::default(), 4000);
    assert_eq!(book.raised.lock().unwrap()[1].id, "disk-low:4000");
}

#[test]
fn plenty_of_room_or_an_unreadable_disk_raises_nothing() {
    let (book, watch) = watch();
    watch.check(space(300), Thresholds::default(), 1000);
    watch.check(None, Thresholds::default(), 2000);
    watch.tick(3000);
    assert!(book.raised.lock().unwrap().is_empty());
    assert!(book.withdrawn.lock().unwrap().is_empty());
}

#[test]
fn the_threshold_is_the_setting() {
    let (book, watch) = watch();
    let thresholds = Thresholds {
        write_gb: 40,
        warn_gb: 50,
    };
    watch.check(space(45), thresholds, 1000);
    assert_eq!(book.raised.lock().unwrap().len(), 1);
    assert!(book.raised.lock().unwrap()[0].detail.contains("50 GB"));
}
