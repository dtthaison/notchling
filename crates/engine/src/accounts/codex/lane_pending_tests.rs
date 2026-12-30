use super::super::lane_record::{read_record, session_account, set_session_account};
use super::*;
use serde_json::json;

const FIRST: &str = "019a5c3e-e000-7bbb-8ccc-000000000001";
const SECOND: &str = "019a5c3e-e000-7bbb-8ccc-000000000002";
const DAY: i64 = 20_770;

struct Room {
    root: PathBuf,
    lanes: Vec<PathBuf>,
    running: HashSet<String>,
    unpinned: HashSet<String>,
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Room {
    fn new(tag: &str) -> Room {
        let root = std::env::temp_dir().join(format!("nl-pending-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for dir in ["data", "work", "shared", "lane/sessions"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let lanes = vec![root.join("lane")];
        Room {
            root,
            lanes,
            running: HashSet::new(),
            unpinned: HashSet::new(),
        }
    }

    fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    fn work(&self) -> String {
        self.root.join("work").to_string_lossy().into_owned()
    }

    fn settle(&self, failed: Option<&str>) -> Settled {
        let (data, shared) = (self.data(), self.root.join("shared"));
        settle_pending_starts(&self.places(&data, &shared), failed)
    }

    fn blocks(&self, session: &str) -> StartBlock {
        let (data, shared) = (self.data(), self.root.join("shared"));
        pending_blocks_session(&self.places(&data, &shared), session).unwrap()
    }

    fn places<'a>(&'a self, data_dir: &'a Path, shared_sessions: &'a Path) -> StartPlaces<'a> {
        StartPlaces {
            data_dir,
            shared_sessions,
            lane_homes: &self.lanes,
            running: &self.running,
            unpinned: &self.unpinned,
        }
    }

    fn pend(&self, id: &str, at: i64, private: bool) {
        let entry = PendingStart {
            id: id.into(),
            account: "u-spare:ws-2".into(),
            organization: Some("acme".into()),
            folder: self.work(),
            lane_home: private.then(|| self.lanes[0].to_string_lossy().into_owned()),
            started_secs: u64::try_from(at).unwrap(),
            started_nanos: 0,
            session: None,
        };
        record_pending_start(&self.data(), entry).unwrap();
    }

    fn left(&self) -> usize {
        store::doc(&self.data(), PENDING_DOC)
            .unwrap()
            .map_or(0, |text| {
                let list: PendingStarts = serde_json::from_str(&text).unwrap();
                list.pending.len()
            })
    }

    fn rollout(&self, sessions: &str, session: &str, second: i64, source: &str) -> PathBuf {
        let day = self.root.join(sessions).join("2026/11/13");
        fs::create_dir_all(&day).unwrap();
        let clock = format!(
            "{:02}:{:02}:{:02}",
            second / 3600,
            second / 60 % 60,
            second % 60
        );
        let line = json!({
            "timestamp": format!("2026-11-13T{clock}.000Z"),
            "type": "session_meta",
            "payload": {"id": session, "cwd": self.work(), "source": source}
        });
        let name = format!(
            "rollout-2026-11-13T{}-{session}.jsonl",
            clock.replace(':', "-")
        );
        fs::write(day.join(&name), format!("{line}\n")).unwrap();
        day.join(name)
    }
}

fn at(second: i64) -> i64 {
    DAY * 86_400 + second
}

#[test]
fn the_fixture_day_is_the_day_its_seconds_name() {
    let room = Room::new("day");
    let file = room.rollout("shared", FIRST, 60, "exec");
    assert_eq!(birth_of(&file).unwrap().created, at(60) as f64);
}

#[test]
fn only_a_session_made_in_the_window_of_a_leftover_start_is_blocked() {
    let room = Room::new("window");
    let window = i64::try_from(START_WINDOW.as_secs()).unwrap();
    room.pend("one", at(3_600), false);
    for (second, blocked) in [
        (3_590, StartBlock::Free),
        (3_605, StartBlock::Unrecorded),
        (3_600 + window + 5, StartBlock::Free),
    ] {
        let file = room.rollout("shared", FIRST, second, "exec");
        assert_eq!(room.blocks(FIRST), blocked, "made at {second}");
        fs::remove_file(file).unwrap();
    }
    room.rollout("shared", SECOND, 3_605, "cli");
    assert_eq!(
        room.blocks(SECOND),
        StartBlock::Free,
        "opened in a terminal"
    );
}

#[test]
fn a_running_start_holds_only_what_it_may_have_made() {
    let mut room = Room::new("running");
    room.pend("one", at(3_600), false);
    room.running.insert("one".into());
    room.rollout("shared", FIRST, 3_605, "exec");
    room.rollout("shared", SECOND, 3_606, "exec");
    assert_eq!(room.blocks(FIRST), StartBlock::Starting);
    room.unpinned.insert(SECOND.into());
    assert_eq!(room.blocks(SECOND), StartBlock::Free);
}

#[test]
fn a_rollout_nobody_can_read_yet_is_held_by_a_shared_start_of_its_time() {
    let mut room = Room::new("unreadable");
    let now = i64::try_from(now_stamp().0).unwrap();
    let file = room.rollout("shared", FIRST, 3_605, "exec");
    fs::write(&file, "{\"timestamp\":\"2026-11-13T01").unwrap();
    room.pend("old", at(3_600), false);
    assert_eq!(room.blocks(FIRST), StartBlock::Free, "made long after it");
    room.pend("one", now, false);
    assert_eq!(room.blocks(FIRST), StartBlock::Unrecorded);
    assert!(room.settle(None).recorded.is_empty());
    assert_eq!(room.blocks(FIRST), StartBlock::Unrecorded, "still held");
    assert_eq!(room.left(), 1, "the old start is over");
    room.running.insert("one".into());
    assert_eq!(room.blocks(FIRST), StartBlock::Starting);
    room.unpinned.insert(FIRST.into());
    assert_eq!(room.blocks(FIRST), StartBlock::Free);
}

#[cfg(target_os = "macos")]
#[test]
fn a_leftover_start_waits_for_a_rollout_nobody_can_read_yet() {
    use std::os::macos::fs::FileTimesExt;
    let room = Room::new("unreadable-late");
    room.pend("one", at(3_600), false);
    let file = room.rollout("shared", FIRST, 3_605, "exec");
    let whole = fs::read(&file).unwrap();
    fs::write(&file, &whole[..20]).unwrap();
    let made = UNIX_EPOCH + Duration::from_secs(u64::try_from(at(3_605)).unwrap());
    let open = fs::File::options().write(true).open(&file).unwrap();
    open.set_times(fs::FileTimes::new().set_created(made))
        .unwrap();
    let settled = room.settle(None);
    assert!(!settled.waiting && settled.recorded.is_empty());
    assert_eq!(room.left(), 1);
    assert_eq!(room.blocks(FIRST), StartBlock::Unrecorded);

    fs::write(&file, &whole).unwrap();
    assert_eq!(room.settle(None).recorded, vec![FIRST.to_string()]);
    assert_eq!(room.left(), 0);
}

#[test]
fn an_unrecorded_session_of_a_lane_never_runs_on_the_active_account() {
    let mut room = Room::new("lane-only");
    room.rollout("lane/sessions", FIRST, 3_605, "exec");
    assert_eq!(room.blocks(FIRST), StartBlock::Unrecorded);
    assert_eq!(room.blocks(SECOND), StartBlock::Free);
    room.pend("one", at(3_600), true);
    room.running.insert("one".into());
    assert_eq!(room.blocks(FIRST), StartBlock::Starting);
}

#[test]
fn a_leftover_start_is_settled_by_the_session_it_made() {
    for (tag, sessions, private) in [("own", "lane/sessions", true), ("one", "shared", false)] {
        let room = Room::new(tag);
        room.rollout(sessions, FIRST, 3_605, "exec");
        room.pend("one", at(3_600), private);
        assert_eq!(room.settle(None).recorded, vec![FIRST.to_string()]);
        assert_eq!(room.left(), 0);
        let account = session_account(&room.data(), FIRST).unwrap();
        assert_eq!(account.as_deref(), Some("u-spare:ws-2"));
    }
}

#[test]
fn a_leftover_start_with_two_likely_sessions_keeps_both_blocked() {
    let room = Room::new("two");
    room.rollout("shared", FIRST, 3_605, "exec");
    room.rollout("shared", SECOND, 3_606, "exec");
    room.pend("one", at(3_600), false);
    assert!(room.settle(None).recorded.is_empty());
    assert_eq!(room.left(), 1);
    assert_eq!(room.blocks(FIRST), StartBlock::Unrecorded);
    set_session_account(&room.data(), SECOND, "u-other:ws-3").unwrap();
    assert_eq!(room.settle(None).recorded, vec![FIRST.to_string()]);
    assert_eq!(room.left(), 0);
}

#[test]
fn a_leftover_start_that_made_nothing_goes_when_its_window_is_over() {
    let mut room = Room::new("nothing");
    room.pend("old", at(3_600), false);
    let now = i64::try_from(now_stamp().0).unwrap();
    room.pend("young", now, false);
    room.pend("mine", at(3_600), false);
    room.running.insert("mine".into());
    let settled = room.settle(None);
    assert!(settled.waiting);
    assert!(settled.recorded.is_empty());
    assert_eq!(room.left(), 2);
    assert!(!room.settle(Some("young")).waiting);
    assert_eq!(
        room.left(),
        1,
        "a start that ended without a session is over"
    );
}

#[test]
fn a_named_start_is_recorded_later_or_cleared_with_its_session() {
    let room = Room::new("named");
    room.rollout("lane/sessions", FIRST, 3_605, "exec");
    for id in ["one", "two"] {
        room.pend(id, at(3_600), true);
    }
    mark_pending_start_failed(&room.data(), "one", Some(FIRST)).unwrap();
    mark_pending_start_failed(&room.data(), "two", Some(SECOND)).unwrap();
    assert_eq!(room.blocks(FIRST), StartBlock::Unrecorded);
    clear_pending_session(&room.data(), SECOND).unwrap();
    assert_eq!(room.left(), 1);
    assert_eq!(room.settle(None).recorded, vec![FIRST.to_string()]);
    assert_eq!(room.left(), 0);
    let entry = &read_record(&room.data()).sessions[0];
    assert_eq!(entry.organization.as_deref(), Some("acme"));
}
