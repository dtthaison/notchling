use super::*;
use crate::disk::folders::{write, Job, Merged, Procs, Recorded};
use crate::disk::pause::tests::Calls;
use crate::disk::GB;
use std::path::Path;

#[derive(Default)]
struct Book {
    responders: Mutex<Vec<Arc<dyn Responder>>>,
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

    fn raise_acting(&self, item: Item, responder: Arc<dyn Responder>) {
        self.responders.lock().unwrap().push(responder);
        self.raise(item);
    }

    fn withdraw(&self, id: &str) {
        self.withdrawn.lock().unwrap().push(id.to_string());
        self.open.lock().unwrap().retain(|i| i.id != id);
    }

    fn kept_items(&self) -> Vec<Item> {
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
        pause_gb: 10,
    };
    watch.check(space(45), thresholds, 1000);
    assert_eq!(book.raised.lock().unwrap().len(), 1);
    assert!(book.raised.lock().unwrap()[0].detail.contains("50 GB"));
}

struct NoJobs;

impl Procs for NoJobs {
    fn alive(&self, _job: &Job) -> bool {
        false
    }
}

struct AllMerged;

impl Merged for AllMerged {
    fn merged(&self, _worktree: &Path, _branch: &str) -> bool {
        true
    }
}

fn recorded(data: &Path, root: &Path, name: &str, bytes: usize, at: i64) {
    let target = root.join(name);
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("blob"), vec![1u8; bytes]).unwrap();
    assert!(write(
        data,
        &Recorded {
            target: target.to_string_lossy().into_owned(),
            worktree: root.join("no-tree").to_string_lossy().into_owned(),
            branch: Some("agent/x".to_string()),
            recorded_ms: at,
            jobs: Vec::new(),
        }
    ));
}

fn with_cleaner(data: &tempfile::TempDir, root: &tempfile::TempDir) -> (Arc<Book>, DiskWatch) {
    let (book, watch) = watch();
    let cleaner = Cleaner::new(
        data.path().to_path_buf(),
        root.path().to_path_buf(),
        Arc::new(AllMerged),
        Arc::new(NoJobs),
    );
    (book, watch.with_cleaner(cleaner))
}

#[test]
fn clean_on_the_paused_card_says_what_happened() {
    let dir = tempfile::tempdir().unwrap();
    let press = |name: Option<&str>| {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        if let Some(name) = name {
            recorded(data.path(), root.path(), name, 10_000, 1);
        }
        let buttons = PausedButtons {
            pause: Pause::new(dir.path().to_path_buf(), Arc::new(Calls::default())),
            clean: Some(Cleaner::new(
                data.path().to_path_buf(),
                root.path().to_path_buf(),
                Arc::new(AllMerged),
                Arc::new(NoJobs),
            )),
            why: Default::default(),
        };
        assert!(!buttons.answered(&Item::default(), ActionId::Discard));
        buttons.refusal_note()
    };
    assert_eq!(
        press(Some("a")).as_deref(),
        Some(notchling_locale::inbox::refused_clean())
    );
    assert_eq!(
        press(None).as_deref(),
        Some(notchling_locale::disk::clean_nothing_now())
    );
}

#[test]
fn the_warning_names_the_three_biggest_folders_and_offers_clean() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    for (name, bytes, at) in [
        ("a", 10_000, 1),
        ("b", 400_000, 2),
        ("c", 200_000, 3),
        ("d", 100_000, 4),
        ("e", 50_000, 5),
    ] {
        recorded(data.path(), root.path(), name, bytes, at);
    }
    let (book, watch) = with_cleaner(&data, &root);
    watch.check(space(20), Thresholds::default(), 1000);
    let raised = book.raised.lock().unwrap();
    let card = &raised[0];
    let detail = &card.detail;
    let at = |n: &str| {
        let sep = std::path::MAIN_SEPARATOR;
        detail.find(&format!("{sep}{n}")).unwrap_or(usize::MAX)
    };
    assert!(at("b") < at("c") && at("c") < at("d"), "{detail}");
    assert_eq!(at("a"), usize::MAX, "{detail}");
    assert_eq!(at("e"), usize::MAX, "{detail}");
    assert_eq!(card.actions.len(), 2);
    assert_eq!(card.actions[0].id, ActionId::Discard);
    assert!(card.actions[0].primary);
    assert_eq!(card.actions[1].id, ActionId::Done);
    assert!(!card.actions[1].primary);
    let responders = book.responders.lock().unwrap();
    assert_eq!(responders.len(), 1);
    assert!(responders[0].answered(card, ActionId::Done));
}

#[test]
fn nothing_to_clean_leaves_only_done() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let (book, watch) = with_cleaner(&data, &root);
    watch.check(space(20), Thresholds::default(), 1000);
    let card = book.raised.lock().unwrap()[0].clone();
    let offered: Vec<ActionId> = card.actions.iter().map(|a| a.id).collect();
    assert_eq!(offered, [ActionId::Done]);
    let responders = book.responders.lock().unwrap();
    assert!(responders[0].answered(&card, ActionId::Done));
}

fn on_the_inbox() -> (crate::inbox_ops_tests::Rig, DiskWatch) {
    let inbox = crate::inbox_ops_tests::rig();
    let watch = DiskWatch::new(PathBuf::from("nowhere"), Arc::new(Fake), inbox.ops.clone());
    (inbox, watch)
}

fn shown_ids(inbox: &crate::inbox_ops_tests::Rig) -> Vec<String> {
    let open = Notices::open_items(inbox.ops.as_ref()).into_iter();
    open.map(|item| item.id).collect()
}

fn press_done(inbox: &crate::inbox_ops_tests::Rig, id: &str) {
    let reply = inbox.ops.decide(id, ActionId::Done, "mac").unwrap();
    assert!(reply.answered);
    assert!(shown_ids(inbox).is_empty());
}

#[test]
fn done_closes_the_warning_when_there_is_no_cleaner() {
    let (inbox, watch) = on_the_inbox();
    watch.check(space(20), Thresholds::default(), 1000);
    press_done(&inbox, "disk-low:1000");
}

#[test]
fn after_done_only_a_lower_step_warns_again() {
    let (inbox, watch) = on_the_inbox();
    watch.check(space(20), Thresholds::default(), 1000);
    press_done(&inbox, "disk-low:1000");
    for (free, at) in [(18, 2000), (26, 3000), (21, 4000), (16, 5000)] {
        watch.check(space(free), Thresholds::default(), at);
        assert!(shown_ids(&inbox).is_empty(), "{free}");
    }
    watch.check(space(15), Thresholds::default(), 6000);
    assert_eq!(shown_ids(&inbox), ["disk-low:6000"]);
    watch.check(space(10), Thresholds::default(), 7000);
    assert_eq!(shown_ids(&inbox), ["disk-low:6000"]);
    watch.check(space(31), Thresholds::default(), 8000);
    assert!(shown_ids(&inbox).is_empty());
}

fn restarted(inbox: &crate::inbox_ops_tests::Rig) -> (crate::inbox_ops_tests::Rig, DiskWatch) {
    assert!(inbox.ops.flush_within(Duration::from_secs(120)));
    let mut next = crate::inbox_ops_tests::rig();
    let clock = next.clock.clone();
    next.ops = InboxOps::with_clock(
        inbox.dir.clone(),
        next.room.clone(),
        Arc::new(move || clock.load(std::sync::atomic::Ordering::SeqCst)),
    );
    assert_eq!(next.ops.load(), None);
    let watch = DiskWatch::new(PathBuf::from("nowhere"), Arc::new(Fake), next.ops.clone());
    (next, watch)
}

#[test]
fn done_is_kept_until_space_is_five_gb_over_the_limit() {
    let (inbox, watch) = on_the_inbox();
    watch.check(space(29), Thresholds::default(), 1000);
    press_done(&inbox, "disk-low:1000");
    for (free, at) in [(30, 2000), (29, 3000), (34, 4000), (29, 5000)] {
        watch.check(space(free), Thresholds::default(), at);
        assert!(shown_ids(&inbox).is_empty(), "{free}");
    }
    watch.check(space(35), Thresholds::default(), 6000);
    watch.check(space(29), Thresholds::default(), 7000);
    assert_eq!(shown_ids(&inbox), ["disk-low:7000"]);
}

#[test]
fn done_is_kept_over_a_restart() {
    let (inbox, watch) = on_the_inbox();
    watch.check(space(29), Thresholds::default(), 1000);
    press_done(&inbox, "disk-low:1000");
    let (next, watch) = restarted(&inbox);
    for (free, at) in [(29, 2000), (32, 3000), (29, 4000)] {
        watch.check(space(free), Thresholds::default(), at);
        assert!(shown_ids(&next).is_empty(), "{free}");
    }
    watch.check(space(24), Thresholds::default(), 5000);
    assert_eq!(shown_ids(&next), ["disk-low:5000"]);
}

#[test]
fn a_forgotten_done_stays_forgotten_over_a_restart() {
    let (inbox, watch) = on_the_inbox();
    watch.check(space(29), Thresholds::default(), 1000);
    press_done(&inbox, "disk-low:1000");
    watch.check(space(35), Thresholds::default(), 2000);
    let (next, watch) = restarted(&inbox);
    watch.check(space(29), Thresholds::default(), 3000);
    assert_eq!(shown_ids(&next), ["disk-low:3000"]);
}

#[test]
fn a_warning_nobody_closed_is_back_after_a_restart() {
    let (inbox, watch) = on_the_inbox();
    watch.check(space(29), Thresholds::default(), 1000);
    press_done(&inbox, "disk-low:1000");
    watch.check(space(24), Thresholds::default(), 2000);
    let (next, watch) = restarted(&inbox);
    watch.check(space(24), Thresholds::default(), 3000);
    assert_eq!(shown_ids(&next), ["disk-low:3000"]);
}

fn pausing(pids: &[u32]) -> (Arc<Book>, DiskWatch, Arc<Calls>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let calls = Arc::new(Calls::default());
    *calls.running.lock().unwrap() = pids.to_vec();
    let pause = Pause::new(dir.path().to_path_buf(), calls.clone());
    let (book, watch) = watch();
    (book, watch.with_pause(pause), calls, dir)
}

#[test]
fn under_ten_gb_the_jobs_stop_and_a_card_offers_resume() {
    let (book, watch, calls, _dir) = pausing(&[21, 22]);
    watch.check(space(8), Thresholds::default(), 1000);
    assert_eq!(*calls.stopped.lock().unwrap(), [21, 22]);
    let raised = book.raised.lock().unwrap();
    let card = raised
        .iter()
        .find(|i| i.id.starts_with("disk-paused:"))
        .unwrap();
    assert_eq!(card.actions[0].id, ActionId::Continue);
    assert!(card.stays_on_node());
}

#[test]
fn the_card_goes_and_the_jobs_continue_when_space_is_back() {
    let (book, watch, calls, _dir) = pausing(&[21]);
    watch.check(space(8), Thresholds::default(), 1000);
    watch.check(space(60), Thresholds::default(), 2000);
    assert_eq!(*calls.resumed.lock().unwrap(), [21]);
    assert!(book
        .withdrawn
        .lock()
        .unwrap()
        .contains(&"disk-paused:1000".to_string()));
}

#[test]
fn pressing_resume_continues_the_jobs_and_they_are_not_stopped_again() {
    let (book, watch, calls, _dir) = pausing(&[21]);
    watch.check(space(8), Thresholds::default(), 1000);
    let card = book
        .raised
        .lock()
        .unwrap()
        .iter()
        .find(|i| i.id.starts_with("disk-paused:"))
        .cloned()
        .unwrap();
    let responder = book.responders.lock().unwrap()[0].clone();
    assert!(responder.answered(&card, ActionId::Continue));
    watch.check(space(8), Thresholds::default(), 2000);
    assert_eq!(*calls.resumed.lock().unwrap(), [21]);
    assert_eq!(calls.stopped.lock().unwrap().len(), 1);
}

#[test]
fn no_running_jobs_means_no_paused_card() {
    let (book, watch, calls, _dir) = pausing(&[]);
    watch.check(space(8), Thresholds::default(), 1000);
    assert!(calls.stopped.lock().unwrap().is_empty());
    assert!(book
        .raised
        .lock()
        .unwrap()
        .iter()
        .all(|i| !i.id.starts_with("disk-paused:")));
}

#[test]
fn the_watch_keeps_the_reserve_by_the_free_space() {
    let dir = tempfile::tempdir().unwrap();
    let book = Arc::new(Book::default());
    let reserve = Reserve::sized(dir.path(), 1024);
    let file = reserve.path().to_path_buf();
    let watch =
        DiskWatch::new(dir.path().to_path_buf(), Arc::new(Fake), book).with_reserve(reserve);
    watch.check(space(80), Thresholds::default(), 1000);
    assert!(file.is_file());
    watch.check(space(20), Thresholds::default(), 2000);
    assert!(file.is_file());
    watch.check(space(9), Thresholds::default(), 3000);
    assert!(!file.exists());
    watch.check(space(30), Thresholds::default(), 4000);
    assert!(!file.exists());
    watch.check(space(60), Thresholds::default(), 5000);
    assert!(file.is_file());
}

struct Told(std::sync::mpsc::Sender<()>);

impl FreeSpace for Told {
    fn space(&self, _path: &Path) -> Option<Space> {
        let _ = self.0.send(());
        None
    }
}

#[test]
fn a_watch_that_is_finished_looks_no_more_and_one_let_go_ends_by_itself() {
    let (tell, told) = std::sync::mpsc::channel();
    let probe = Arc::new(Told(tell));
    let wait = Duration::from_secs(10);
    let start = || {
        let watch = DiskWatch::new(
            PathBuf::from("nowhere"),
            probe.clone(),
            Arc::default() as Arc<Book>,
        );
        let watching = Arc::new(watch).spawn(Arc::new(|| 0));
        told.recv_timeout(wait).expect("it looks at once");
        watching
    };
    start().finish();
    assert_eq!(Arc::strong_count(&probe), 1, "its thread is over");
    drop(start());
    let began = std::time::Instant::now();
    while Arc::strong_count(&probe) > 1 {
        assert!(began.elapsed() < wait, "its thread goes on");
        std::thread::yield_now();
    }
}
