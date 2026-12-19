use super::*;
use crate::disk::GB;
use std::path::Path;

#[derive(Default)]
struct Book {
    raised: Mutex<Vec<Item>>,
    withdrawn: Mutex<Vec<String>>,
    open: Mutex<Vec<Item>>,
}

impl Book {
    fn holding(items: Vec<Item>) -> Book {
        Book {
            open: Mutex::new(items),
            ..Book::default()
        }
    }

    fn mark_seen(&self, id: &str) {
        for item in self.open.lock().unwrap().iter_mut() {
            if item.id == id {
                item.seen = true;
            }
        }
    }
}

impl Notices for Book {
    fn raise(&self, item: Item) {
        self.raised.lock().unwrap().push(item.clone());
        let mut open = self.open.lock().unwrap();
        open.retain(|i| i.id != item.id);
        open.push(item);
    }

    fn withdraw(&self, id: &str) {
        self.withdrawn.lock().unwrap().push(id.to_string());
        self.open.lock().unwrap().retain(|i| i.id != id);
    }

    fn open_items(&self) -> Vec<Item> {
        self.open.lock().unwrap().clone()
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
    watch_over(Book::default())
}

fn watch_over(book: Book) -> (Arc<Book>, DiskWatch) {
    let book = Arc::new(book);
    let watch = DiskWatch::new(PathBuf::from("/nowhere"), Arc::new(Fake), book.clone());
    (book, watch)
}

fn left_open(id: &str, created_ms: i64) -> Item {
    let mut made = item(id, space(20).unwrap(), Thresholds::default(), created_ms);
    made.seen = true;
    made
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
fn a_change_under_five_gb_leaves_the_card_alone() {
    let (book, watch) = watch();
    watch.check(space(20), Thresholds::default(), 1000);
    watch.check(space(18), Thresholds::default(), 2000);
    watch.check(space(16), Thresholds::default(), 3000);
    watch.check(space(24), Thresholds::default(), 4000);
    assert_eq!(book.raised.lock().unwrap().len(), 1);
}

#[test]
fn a_change_of_five_gb_updates_the_same_card_keeping_seen_and_its_time() {
    let (book, watch) = watch();
    watch.check(space(20), Thresholds::default(), 1000);
    book.mark_seen("disk-low:1000");
    watch.check(space(15), Thresholds::default(), 2000);
    let raised = book.raised.lock().unwrap();
    assert_eq!(raised.len(), 2);
    assert_eq!(raised[1].id, "disk-low:1000");
    assert!(raised[1].detail.contains("15 GB"));
    assert!(raised[1].seen);
    assert_eq!(raised[1].created_ms, 1000);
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
fn after_a_restart_a_low_disk_adopts_the_open_card_instead_of_adding_one() {
    let (book, watch) = watch_over(Book::holding(vec![
        left_open("disk-low:100", 100),
        left_open("disk-low:500", 500),
    ]));
    watch.check(space(12), Thresholds::default(), 9000);
    assert_eq!(*book.withdrawn.lock().unwrap(), vec!["disk-low:100"]);
    let raised = book.raised.lock().unwrap();
    assert_eq!(raised.len(), 1);
    assert_eq!(raised[0].id, "disk-low:500");
    assert!(raised[0].detail.contains("12 GB"));
    assert!(raised[0].seen);
    assert_eq!(raised[0].created_ms, 500);
    let open = book.open_items();
    assert_eq!(open.len(), 1);
}

#[test]
fn after_a_restart_a_recovered_disk_withdraws_the_stale_card() {
    let (book, watch) = watch_over(Book::holding(vec![left_open("disk-low:100", 100)]));
    watch.check(space(300), Thresholds::default(), 9000);
    assert_eq!(*book.withdrawn.lock().unwrap(), vec!["disk-low:100"]);
    assert!(book.raised.lock().unwrap().is_empty());
    watch.check(space(300), Thresholds::default(), 10_000);
    assert_eq!(book.withdrawn.lock().unwrap().len(), 1);
}

#[test]
fn adoption_waits_for_a_readable_disk_and_ignores_other_cards() {
    let mut other = left_open("shell-stuck:s:1:5", 5);
    other.kind = Kind::ShellStuck;
    let (book, watch) = watch_over(Book::holding(vec![other, left_open("disk-low:100", 100)]));
    watch.check(None, Thresholds::default(), 9000);
    assert!(book.withdrawn.lock().unwrap().is_empty());
    watch.check(space(300), Thresholds::default(), 10_000);
    assert_eq!(*book.withdrawn.lock().unwrap(), vec!["disk-low:100"]);
}

#[test]
fn a_low_disk_card_stays_on_its_node() {
    let card = left_open("disk-low:1", 1);
    assert!(card.stays_on_node());
    assert!(notchling_engine::inbox::id_stays_on_node(&card.id));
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
