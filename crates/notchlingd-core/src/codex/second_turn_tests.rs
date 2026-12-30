use super::*;
use notchling_engine::bridge::foreign;
use notchling_engine::tools::codex::{history, writer};
use notchling_engine::transcript::codex;
use notchling_engine::transcript::model::ItemKind;
use std::time::SystemTime;

const HOUR_MS: i64 = 3_600_000;

fn said(text: &str) -> Value {
    json!({
        "timestamp": "2026-12-01T10:00:00.000Z",
        "type": "response_item",
        "payload": {
            "type": "message",
            "role": "assistant",
            "content": [{"type": "output_text", "text": text}]
        }
    })
}

fn modified_ms(file: &Path) -> i64 {
    let at = fs::metadata(file).unwrap().modified().unwrap();
    i64::try_from(
        at.duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

fn set_modified(file: &Path, at_ms: i64) {
    let at = SystemTime::UNIX_EPOCH + Duration::from_millis(u64::try_from(at_ms).unwrap());
    let open = fs::File::options().append(true).open(file).unwrap();
    open.set_modified(at).unwrap();
}

fn file_of(row: &Agent) -> PathBuf {
    PathBuf::from(row.transcript_path.as_deref().expect("a file"))
}

fn times(file: &Path, text: &str) -> usize {
    let read = codex::read(&file.to_string_lossy());
    let says = |kind: &ItemKind| matches!(kind, ItemKind::Assistant { text: t } if t == text);
    read.items.iter().filter(|item| says(&item.kind)).count()
}

impl Listing {
    fn on_the_phone(&self, session: &str, text: &str) -> usize {
        let id = format!("codex:{session}");
        self.now.set(self.now.get() + 60_000);
        let rows = self.every.rows_now(self.now.get());
        let row = rows.iter().find(|row| row.id == id).expect("on the phone");
        let read = codex::read(row.transcript_path.as_deref().expect("a file"));
        let told = foreign::messages(&read, &row.id, row.since_ms, false);
        let told = serde_json::to_string(&told).unwrap();
        told.matches(text).count()
    }
}

impl Rig {
    fn old_session(&self, session: &str) -> PathBuf {
        let at = wall_ms() - HOUR_MS;
        let file = write_rollout_at(&self.codex_home, &self.work, session, at);
        append(&file, &said("the first answer"));
        set_modified(&file, at);
        file
    }

    fn pinned_session(&self, session: &str) -> PathBuf {
        let file = self.old_session(session);
        set_session_account(&self.data_dir, session, SPARE_ID).unwrap();
        file
    }

    fn in_lane(&self, session: &str) -> Option<PathBuf> {
        find_rollout(&self.spare_home().join("sessions"), session)
    }

    fn second_turn(&self, session: &str) -> PathBuf {
        self.spawner.push(FakeRun::held(&[TURN_STARTED]));
        self.codex.start_turn(session, "and then", None).unwrap();
        self.in_lane(session).expect("the turn has its own copy")
    }

    fn follow_a_second_turn(&self, shared: &Path) {
        let lanes = self.codex.store_lanes().unwrap().clone();
        let listing = self.listing(lanes, Some(self.codex.clone()));
        let before = listing.row(SESSION_1).expect("listed before its turn");
        assert_eq!(file_of(&before), shared);
        let first = codex::read(&shared.to_string_lossy()).items;

        let lane = self.second_turn(SESSION_1);
        let row = listing.row(SESSION_1).expect("listed while its turn runs");
        assert_eq!(file_of(&row), lane, "the turn writes there");
        assert_eq!(row.group, AgentGroup::Working);
        assert_eq!(row.since_ms, before.since_ms, "nothing was said yet");
        let id = format!("codex:{SESSION_1}");
        let begun = self.room.inner.named(topics::SESSION_CHANGED);
        let begun = begun.last().expect("told of its start");
        assert_eq!(begun["row"]["transcriptPath"], json!(lane), "{begun}");

        append(&lane, &said("from the lane"));
        let row = listing.row(SESSION_1).expect("still listed");
        assert_eq!(times(&file_of(&row), "from the lane"), 1);
        assert_eq!(listing.on_the_phone(SESSION_1, "from the lane"), 1);
        let long = fs::metadata(&lane).unwrap().len();
        assert_eq!(self.codex.mark(&id), Some(long));
        let shown = codex::read(&lane.to_string_lossy()).items;
        assert_eq!(shown[..first.len()], first[..]);

        let written = wall_ms() - HOUR_MS / 2;
        set_modified(&lane, written);
        assert!(self.codex.runs().stop(SESSION_1));
        self.wait_idle();
        assert!(!lane.exists(), "its history came home");
        let row = listing.row(SESSION_1).expect("listed after its turn");
        assert_eq!(file_of(&row), shared);
        assert_eq!(row.since_ms, written, "the time of the last message");
        assert_eq!(modified_ms(shared), written);
        assert_eq!(times(shared, "from the lane"), 1);
        assert_eq!(listing.on_the_phone(SESSION_1, "from the lane"), 1);
        assert_eq!(codex::read(&shared.to_string_lossy()).items, shown);
    }
}

#[test]
fn a_second_turn_is_followed_in_its_lane_and_then_at_home() {
    let r = Rig::new("second-turn", true, false);
    let shared = r.pinned_session(SESSION_1);
    r.follow_a_second_turn(&shared);
}

#[test]
fn a_moved_session_is_followed_in_its_new_lane_and_then_at_home() {
    let r = Rig::new("second-moved", true, false);
    let shared = r.old_session(SESSION_1);
    let to = json!({"id": format!("codex:{SESSION_1}"), "account": r.slug(SPARE_ID)});
    r.codex.move_session(&to).unwrap();
    r.follow_a_second_turn(&shared);
}

#[test]
fn a_daemon_restarted_in_a_second_turn_reads_the_lane() {
    let r = Rig::new("second-restart", true, false);
    let shared = r.pinned_session(SESSION_1);
    fs::create_dir_all(r.codex_home.join("thread-writer-locks")).unwrap();
    let still_writing = writer::lock(&r.codex_home, SESSION_1).unwrap();
    fs::create_dir_all(r.spare_home()).unwrap();
    let staged = history::stage_session(&r.codex_home, &r.spare_home(), SESSION_1).unwrap();
    let lane = staged.lane_file;

    let (codex, lanes) = r.restarted();
    let listing = r.listing(lanes, Some(codex.clone()));
    let row = listing.row(SESSION_1).expect("listed after the restart");
    assert_eq!(file_of(&row), shared, "both say the same");

    append(&lane, &said("from the lane"));
    let row = listing.row(SESSION_1).expect("still listed");
    assert_eq!(file_of(&row), lane);
    assert_eq!(listing.on_the_phone(SESSION_1, "from the lane"), 1);
    let id = format!("codex:{SESSION_1}");
    let long = fs::metadata(&lane).unwrap().len();
    assert_eq!(codex.mark(&id), Some(long));
    assert!(codex.bring_histories_home(), "somebody still writes it");
    assert!(lane.is_file());

    append(&lane, &said("the last words"));
    drop(still_writing);
    assert!(!codex.bring_histories_home());
    assert!(!lane.exists());
    let row = listing.row(SESSION_1).expect("listed at home");
    assert_eq!(file_of(&row), shared);
    assert_eq!(times(&shared, "from the lane"), 1);
    assert_eq!(times(&shared, "the last words"), 1);
}

#[test]
fn a_put_off_second_turn_comes_home_by_itself() {
    let r = Rig::new("second-put-off", true, false);
    let shared = r.pinned_session(SESSION_1);
    let lanes = r.codex.store_lanes().unwrap().clone();
    let listing = r.listing(lanes, Some(r.codex.clone()));
    r.codex.keep_histories();
    let lane = r.second_turn(SESSION_1);
    append(&lane, &said("from the lane"));
    fs::create_dir_all(r.spare_home().join("thread-writer-locks")).unwrap();
    let still_writing = writer::lock(&r.spare_home(), SESSION_1).unwrap();
    assert!(r.codex.runs().stop(SESSION_1));
    r.wait_idle();
    assert!(lane.is_file(), "put off");
    assert_eq!(times(&shared, "from the lane"), 0);
    let row = listing.row(SESSION_1).expect("listed while it waits");
    assert_eq!(file_of(&row), lane);

    drop(still_writing);
    let until = Instant::now() + Duration::from_secs(20);
    while lane.exists() {
        assert!(Instant::now() < until, "it never came home");
        std::thread::yield_now();
    }
    r.codex.close();
    let row = listing.row(SESSION_1).expect("listed at home");
    assert_eq!(file_of(&row), shared);
    assert_eq!(times(&shared, "from the lane"), 1);
}

#[test]
fn a_child_put_off_after_a_second_turn_comes_home_too() {
    let r = Rig::new("second-child", true, false);
    let shared = r.pinned_session(SESSION_1);
    let lane = r.second_turn(SESSION_1);
    append(&lane, &said("from the lane"));
    let child = write_rollout_at(&r.spare_home(), &r.work, SESSION_2, wall_ms());
    let meta = json!({
        "type": "session_meta",
        "payload": {"id": SESSION_2, "cwd": r.work, "parent_thread_id": SESSION_1}
    });
    fs::write(&child, format!("{meta}\n")).unwrap();
    fs::create_dir_all(r.spare_home().join("thread-writer-locks")).unwrap();
    let still_writing = writer::lock(&r.spare_home(), SESSION_2).unwrap();
    assert!(r.codex.runs().stop(SESSION_1));
    r.wait_idle();
    assert_eq!(times(&shared, "from the lane"), 1);
    assert!(child.is_file(), "put off");
    assert!(r.codex.bring_histories_home(), "put off again");

    drop(still_writing);
    assert!(!r.codex.bring_histories_home());
    assert!(!child.exists());
    assert!(find_rollout(&r.shared_sessions(), SESSION_2).is_some());
}

#[test]
fn copies_that_went_apart_are_read_at_home_and_left_alone() {
    let r = Rig::new("second-apart", true, false);
    let shared = r.pinned_session(SESSION_1);
    fs::create_dir_all(r.spare_home()).unwrap();
    let staged = history::stage_session(&r.codex_home, &r.spare_home(), SESSION_1).unwrap();
    append(&staged.lane_file, &said("from the lane, and a long one"));
    append(&shared, &said("at home"));
    let (codex, lanes) = r.restarted();
    let listing = r.listing(lanes, Some(codex.clone()));
    let row = listing.row(SESSION_1).expect("listed");
    assert_eq!(file_of(&row), shared);
    assert!(!codex.bring_histories_home());
    assert!(staged.lane_file.is_file());
    assert_eq!(times(&shared, "at home"), 1);
}

#[test]
fn leftover_starts_are_settled_while_acting_is_off_and_nothing_is_copied() {
    let r = Rig::new("second-off", true, false);
    let start = r.start_of("left-4");
    r.fresh_lanes()
        .begin_pending_start(&start, Some(&r.spare_home()), false)
        .unwrap();
    let lane = write_rollout_at(&r.spare_home(), &r.work, SESSION_1, wall_ms() + 1_000);
    let acting = Arc::new(Acting::in_memory(false));
    let (codex, lanes) = r.restarted_with(acting.clone());
    let listing = r.listing(lanes, Some(codex.clone()));
    assert!(!codex.bring_histories_home());
    let account = session_account(&r.data_dir, SESSION_1).unwrap();
    assert_eq!(account.as_deref(), Some(SPARE_ID));
    let row = listing.row(SESSION_1).expect("listed while acting is off");
    assert_eq!(file_of(&row), lane);
    assert!(find_rollout(&r.shared_sessions(), SESSION_1).is_none());

    acting.set(true);
    assert!(!codex.bring_histories_home());
    assert!(!lane.exists());
    assert!(find_rollout(&r.shared_sessions(), SESSION_1).is_some());
}

#[test]
fn a_full_round_tells_what_it_brought_before_the_next() {
    let r = Rig::new("second-many", true, false);
    for n in 0..33 {
        r.left_in_lane(&format!("019a5c3e-d100-7bbb-8ccc-0000000004{n:02}"));
    }
    let (codex, lanes) = r.restarted();
    let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = told.clone();
    lanes.on_away_changed(Arc::new(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    assert!(codex.bring_histories_home(), "one is left");
    assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(!codex.bring_histories_home());
    assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 2);
}
