use super::*;
use crate::every_session::{EverySession, CODEX};
use crate::layout::Layout;
use notchling_engine::accounts::codex::store::lane::{
    record_pending_start, PendingStart, PENDING_DOC,
};
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_engine::tools::codex::list::find_rollout;
use notchling_engine::tools::codex::turn_lane::{LaneIssue, StartAccount, TurnAccount, TurnLanes};
use std::io::Write;

const SESSION_NEW: &str = "019a5c3e-d100-7bbb-8ccc-000000000203";
const SESSION_NEXT: &str = "019a5c3e-d100-7bbb-8ccc-000000000204";

pub(super) fn wall_ms() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, doy - (153 * mp + 2) / 5 + 1)
}

pub(super) fn write_rollout_at(home: &Path, work: &Path, session: &str, at_ms: i64) -> PathBuf {
    let (y, m, d) = civil(at_ms.div_euclid(86_400_000));
    let of_day = at_ms.rem_euclid(86_400_000);
    let (hour, minute) = (of_day / 3_600_000, of_day / 60_000 % 60);
    let (second, ms) = (of_day / 1_000 % 60, of_day % 1_000);
    let day = home.join(format!("sessions/{y:04}/{m:02}/{d:02}"));
    fs::create_dir_all(&day).unwrap();
    let meta = json!({
        "timestamp": format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z"),
        "type": "session_meta",
        "payload": {"id": session, "cwd": work.display().to_string(), "source": "exec"}
    });
    let asked = json!({
        "timestamp": format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z"),
        "type": "event_msg",
        "payload": {"type": "user_message", "message": "first words"}
    });
    let file = day.join(format!(
        "rollout-{y:04}-{m:02}-{d:02}T{hour:02}-{minute:02}-{second:02}-{session}.jsonl"
    ));
    fs::write(&file, format!("{meta}\n{asked}\n")).unwrap();
    file
}

fn append(file: &Path, line: &Value) {
    let mut open = fs::OpenOptions::new().append(true).open(file).unwrap();
    writeln!(open, "{line}").unwrap();
}

fn wait_done(codex: &CodexOps) {
    let until = Instant::now() + Duration::from_secs(10);
    while codex.runs().active() > 0 {
        assert!(Instant::now() < until, "the turn never ended");
        std::thread::yield_now();
    }
}

struct Listing {
    every: EverySession,
    now: std::cell::Cell<i64>,
}

impl Listing {
    fn rows(&self) -> Vec<Agent> {
        self.now.set(self.now.get() + 60_000);
        self.every.agents_now(CODEX, self.now.get())
    }

    fn row(&self, session: &str) -> Option<Agent> {
        let id = format!("codex:{session}");
        let mut rows = self.rows();
        rows.retain(|row| row.id == id);
        assert!(rows.len() < 2, "listed twice: {rows:?}");
        rows.pop()
    }
}

impl Rig {
    fn listing(&self, lanes: Arc<StoreLanes>, codex: Option<Arc<CodexOps>>) -> Listing {
        let every = EverySession::new(&Layout {
            claude_dir: self.home.join("claude"),
            data_dir: self.data_dir.clone(),
            socket: self.data_dir.join("none.sock"),
            socket_given: false,
            fixture: true,
        });
        every.attach_codex_lanes(lanes);
        every.attach_running(Box::new(move || {
            let working = codex.iter().flat_map(|codex| codex.working());
            working.collect()
        }));
        Listing {
            every,
            now: std::cell::Cell::new(wall_ms()),
        }
    }

    fn shared_sessions(&self) -> PathBuf {
        self.codex_home.join("sessions")
    }

    fn shared_file(&self, session: &str) -> Option<String> {
        let file = find_rollout(&self.shared_sessions(), session)?;
        Some(file.to_string_lossy().into_owned())
    }

    fn restarted(&self) -> (Arc<CodexOps>, Arc<StoreLanes>) {
        self.restarted_with(Arc::new(Acting::in_memory(true)))
    }

    fn restarted_with(&self, acting: Arc<Acting>) -> (Arc<CodexOps>, Arc<StoreLanes>) {
        let bin = self.home.join("bin").join("codex");
        let codex = CodexOps::new(
            acting,
            CodexSetup {
                codex_home: self.codex_home.clone(),
                home: self.home.clone(),
                data_dir: self.data_dir.clone(),
                fixture: false,
            },
            self.spawner.clone(),
            Arc::new(FakeLauncher::new()),
            self.room.clone(),
        )
        .with_resolver(Box::new(move || Some((bin.clone(), "usr-bin".into()))));
        let (codex, lanes) = (Arc::new(codex), Arc::new(self.fresh_lanes()));
        codex.attach_store_lanes(lanes.clone());
        (codex, lanes)
    }

    fn left_in_lane(&self, session: &str) -> PathBuf {
        set_session_account(&self.data_dir, session, SPARE_ID).unwrap();
        write_rollout_at(&self.spare_home(), &self.work, session, wall_ms())
    }

    fn start_of(&self, id: &str) -> StartAccount {
        StartAccount {
            pending_id: id.into(),
            account_id: SPARE_ID.into(),
            slug: self.slug(SPARE_ID),
            organization: Some(self.acme.clone()),
            folder: self.work.to_string_lossy().into_owned(),
        }
    }

    fn start_in_lane(&self, session: &str) -> Value {
        let (home, work) = (self.spare_home(), self.work.clone());
        let named = session.to_string();
        self.spawner.on_spawn(Box::new(move || {
            if home.is_dir() && find_rollout(&home.join("sessions"), &named).is_none() {
                write_rollout_at(&home, &work, &named, wall_ms());
            }
        }));
        self.send_in_lane(session)
    }

    fn send_in_lane(&self, session: &str) -> Value {
        self.spawner
            .push(FakeRun::held(&[&started_line(session), TURN_STARTED]));
        self.codex
            .call(
                ops::CODEX_SEND,
                &json!({
                    "draft_folder": self.work.to_string_lossy(),
                    "text": "first words",
                    "draft": "codex-new:lane",
                    "account": self.slug(SPARE_ID),
                }),
            )
            .unwrap()
    }
}

#[test]
fn a_leftover_start_blocks_only_sessions_made_in_its_window() {
    let r = Rig::new("leftover", true, true);
    let start = r.start_of("left-1");
    r.fresh_lanes()
        .begin_pending_start(&start, None, true)
        .unwrap();
    let hour = 3_600_000;
    let old = write_rollout_at(&r.codex_home, &r.work, SESSION_OLD, wall_ms() - hour);
    append(
        &old,
        &json!({"type": "event_msg", "payload": {"type": "agent_message"}}),
    );
    write_rollout_at(&r.codex_home, &r.work, SESSION_NEW, wall_ms() + hour);
    write_rollout_at(&r.codex_home, &r.work, SESSION_1, wall_ms() + 1_000);

    let restarted = r.fresh_lanes();
    assert!(matches!(
        restarted.acquire(SESSION_OLD),
        Ok(TurnAccount::Default)
    ));
    assert!(matches!(
        restarted.acquire(SESSION_NEW),
        Ok(TurnAccount::Default)
    ));
    assert!(matches!(
        restarted.acquire(SESSION_1),
        Err(LaneIssue::Unrecorded)
    ));

    let (codex, _) = r.restarted();
    r.spawner.push(FakeRun::ok(&[TURN_STARTED, DONE]));
    codex.start_turn(SESSION_OLD, "and then", None).unwrap();
    wait_done(&codex);
    let used = r.spawner.specs()[0].clone();
    assert_eq!(PathBuf::from(codex_home_of(&used).unwrap()), r.codex_home);
    assert!(codex.start_turn(SESSION_1, "and then", None).is_err());
    assert_eq!(r.spawner.specs().len(), 1);
}

#[test]
fn a_start_cut_off_by_a_crash_is_found_on_its_own_account() {
    let r = Rig::new("lane-crash", true, false);
    let start = r.start_of("left-3");
    r.fresh_lanes()
        .begin_pending_start(&start, Some(&r.spare_home()), false)
        .unwrap();
    write_rollout_at(&r.spare_home(), &r.work, SESSION_1, wall_ms() + 1_000);
    let (codex, lanes) = r.restarted();
    let listing = r.listing(lanes, Some(codex.clone()));
    assert!(
        listing.row(SESSION_1).is_none(),
        "whose it is isn't known yet"
    );
    assert!(!codex.bring_histories_home());
    assert!(listing.row(SESSION_1).is_some());
    let account = session_account(&r.data_dir, SESSION_1).unwrap();
    assert_eq!(account.as_deref(), Some(SPARE_ID));
    assert!(find_rollout(&r.shared_sessions(), SESSION_1).is_some());
}

#[test]
fn a_new_session_of_a_lane_has_its_row_from_the_first_event() {
    let r = Rig::new("lane-row", true, false);
    let reply = r.send_in_lane(SESSION_1);
    let id = format!("codex:{SESSION_1}");
    assert_eq!(reply["id"], id.as_str());
    for home in [&r.codex_home, &r.spare_home()] {
        assert!(find_rollout(&home.join("sessions"), SESSION_1).is_none());
    }

    let changed = r.room.inner.named(topics::SESSION_CHANGED);
    let row = &changed[0]["row"];
    assert_eq!(row["id"], id.as_str(), "{changed:?}");
    assert_eq!(row["account"]["id"], r.slug(SPARE_ID).as_str());

    write_rollout_at(&r.spare_home(), &r.work, SESSION_1, wall_ms());
    assert!(r.codex.mark(&id).is_some());

    let stopped = r.codex.call(ops::CODEX_STOP, &json!({"id": id})).unwrap();
    assert_eq!(stopped["stopped"], true, "{stopped}");
    r.wait_idle();
    assert!(find_rollout(&r.codex_home.join("sessions"), SESSION_1).is_some());
}

#[test]
fn a_new_session_of_a_lane_is_listed_until_it_is_home() {
    let r = Rig::new("lane-list", true, false);
    let lanes = r.codex.store_lanes().unwrap().clone();
    let listing = r.listing(lanes, Some(r.codex.clone()));
    assert!(listing.rows().is_empty());
    r.start_in_lane(SESSION_1);

    let row = listing.row(SESSION_1).expect("listed while its turn runs");
    assert_eq!(row.group, AgentGroup::Working);
    let shown = PathBuf::from(row.transcript_path.unwrap());
    assert!(shown.starts_with(r.spare_home()) && shown.is_file());
    let watched = r.codex.store_lanes().unwrap().away_folders();
    assert_eq!(watched, vec![r.spare_home().join("sessions")]);

    assert!(r.codex.runs().stop(SESSION_1));
    r.wait_idle();
    let row = listing.row(SESSION_1).expect("listed after its turn");
    let shown = PathBuf::from(row.transcript_path.unwrap());
    assert!(shown.starts_with(r.shared_sessions()));
    assert!(find_rollout(&r.spare_home().join("sessions"), SESSION_1).is_none());
}

#[test]
fn a_restarted_daemon_lists_the_session_and_brings_it_home_once() {
    let r = Rig::new("lane-restart", true, false);
    r.left_in_lane(SESSION_1);
    write_rollout_at(&r.spare_home(), &r.work, SESSION_2, wall_ms());
    let (codex, lanes) = r.restarted();
    let id = format!("codex:{SESSION_1}");
    let listing = r.listing(lanes, Some(codex.clone()));
    assert!(listing.row(SESSION_1).is_some());
    assert!(listing.row(SESSION_2).is_none(), "nobody recorded this one");
    assert!(codex.mark(&id).is_some());
    assert!(codex.check_known(SESSION_1).is_ok());
    assert!(codex.check_session(SESSION_1).is_ok());

    codex.keep_histories();
    let until = Instant::now() + Duration::from_secs(10);
    while find_rollout(&r.shared_sessions(), SESSION_1).is_none() {
        assert!(Instant::now() < until, "never brought home");
        assert!(listing.row(SESSION_1).is_some(), "gone while it moved");
    }
    let row = listing.row(SESSION_1).expect("still listed");
    let shown = PathBuf::from(row.transcript_path.unwrap());
    assert!(shown.starts_with(r.shared_sessions()));
    codex.close();
    assert!(!codex.bring_histories_home(), "nothing is left to bring");
    let homes = r.room.inner.named(topics::SESSION_CHANGED);
    assert_eq!(homes.len(), 1, "{homes:?}");
    assert_eq!(homes[0]["row"]["id"], id.as_str());
    assert!(find_rollout(&r.spare_home().join("sessions"), SESSION_2).is_some());
}

#[test]
fn a_history_somebody_still_writes_is_tried_again() {
    let r = Rig::new("lane-locked", true, false);
    r.left_in_lane(SESSION_1);
    let (codex, _) = r.restarted();
    fs::create_dir_all(r.codex_home.join("thread-writer-locks")).unwrap();
    let lock = notchling_engine::tools::codex::writer::lock(&r.codex_home, SESSION_1).unwrap();
    assert!(codex.bring_histories_home(), "put off");
    assert!(find_rollout(&r.shared_sessions(), SESSION_1).is_none());
    drop(lock);
    assert!(!codex.bring_histories_home());
    assert!(find_rollout(&r.shared_sessions(), SESSION_1).is_some());
}

#[test]
fn a_session_left_in_a_lane_takes_its_next_turn_there() {
    let r = Rig::new("lane-next", true, false);
    r.left_in_lane(SESSION_1);
    let (codex, _) = r.restarted();
    r.spawner.push(FakeRun::ok(&[TURN_STARTED, DONE]));
    codex.start_turn(SESSION_1, "and then", None).unwrap();
    wait_done(&codex);
    let used = r.spawner.specs()[0].clone();
    assert_eq!(PathBuf::from(codex_home_of(&used).unwrap()), r.spare_home());
    assert!(find_rollout(&r.shared_sessions(), SESSION_1).is_some());
}

#[test]
fn a_deleted_session_leaves_no_pending_start() {
    let r = Rig::new("lane-delete", true, false);
    r.left_in_lane(SESSION_1);
    let entry = PendingStart {
        id: "left-2".into(),
        account: SPARE_ID.into(),
        organization: None,
        folder: r.work.to_string_lossy().into_owned(),
        lane_home: None,
        started_secs: 1_000,
        started_nanos: 0,
        session: Some(SESSION_1.into()),
    };
    record_pending_start(&r.data_dir, entry).unwrap();
    let (codex, _) = r.restarted();
    let id = format!("codex:{SESSION_1}");
    let done = codex.call(ops::CODEX_DELETE, &json!({"id": id})).unwrap();
    assert_eq!(done["deleted"], true);
    assert_eq!(session_account(&r.data_dir, SESSION_1).unwrap(), None);
    let left = notchling_engine::store::doc(&r.data_dir, PENDING_DOC).unwrap();
    assert!(!left.unwrap_or_default().contains(SESSION_1));
}

#[test]
fn one_account_means_no_folder_to_watch_or_list() {
    let r = Rig::new("lane-none", true, true);
    write_rollout_at(&r.codex_home, &r.work, SESSION_1, wall_ms());
    set_session_account(&r.data_dir, SESSION_1, SPARE_ID).unwrap();
    fs::create_dir_all(r.spare_home()).unwrap();
    std::os::unix::fs::symlink(r.shared_sessions(), r.spare_home().join("sessions")).unwrap();
    let lanes = r.codex.store_lanes().unwrap();
    assert!(lanes.away_folders().is_empty());
    assert!(lanes.away().is_empty());
    assert_eq!(lanes.lanes_walked(), 0);
    assert!(!r.codex.bring_histories_home());
    let listing = r.listing(lanes.clone(), None);
    let row = listing.row(SESSION_1).expect("listed at home");
    assert_eq!(row.transcript_path, r.shared_file(SESSION_1));
}

#[test]
fn lanes_that_hold_nothing_are_walked_no_more() {
    let r = Rig::new("lane-walks", true, false);
    for (session, account) in [(SESSION_1, SPARE_ID), (SESSION_NEW, ACTIVE_ID)] {
        write_rollout_at(&r.codex_home, &r.work, session, wall_ms());
        set_session_account(&r.data_dir, session, account).unwrap();
    }
    let homes = [r.spare_home(), r.spare_home().with_file_name("acct-idle")];
    for home in &homes {
        fs::create_dir_all(home.join("sessions")).unwrap();
    }
    let lanes = r.codex.store_lanes().unwrap();
    assert_eq!(lanes.away_folders().len(), 2);
    let listing = r.listing(lanes.clone(), None);
    assert!(listing.row(SESSION_1).is_some());
    assert_eq!(lanes.lanes_walked(), 2);
    assert!(lanes.away_folders().is_empty());

    for _ in 0..5 {
        assert!(listing.row(SESSION_1).is_some());
    }
    assert_eq!(lanes.lanes_walked(), 2);

    r.start_in_lane(SESSION_NEXT);
    assert_eq!(lanes.away_folders(), vec![r.spare_home().join("sessions")]);
    assert!(listing.row(SESSION_NEXT).is_some());
    assert!(lanes.lanes_walked() > 2);
    assert!(r.codex.runs().stop(SESSION_NEXT));
    r.wait_idle();
    assert!(listing.row(SESSION_NEXT).is_some());
    assert!(lanes.away_folders().is_empty());
}

#[path = "second_turn_tests.rs"]
mod second_turn;

#[path = "first_moment_tests.rs"]
mod first_moment;
