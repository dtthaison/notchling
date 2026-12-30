use super::*;
use crate::tools::agy::app_store;
use rusqlite::Connection;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const TEST_NOW: f64 = 1_794_182_400.0;
const FRESH_AT: &str = "2026-11-07 10:00:00.000000+00:00";

fn test_dir(tag: &str) -> PathBuf {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-agy-wr-{tag}-{}-{made}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn file_uri(part: &str) -> String {
    format!(
        "[\"file://{}\"]",
        [String::new(), "work".into(), part.into()].join("/")
    )
}

fn open_writer(root: &Path) -> Connection {
    let db = Connection::open(root.join(DB_NAME)).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, \
         workspace_uris TEXT, status TEXT, last_modified_time TEXT, nesting_depth INTEGER, \
         parent_conversation_id TEXT, agent_name TEXT, killed INTEGER, step_count INTEGER);",
    )
    .unwrap();
    db
}

fn insert_row(db: &Connection, id: &str, title: &str, at: &str, steps: i64) {
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, ?2, '', ?3, 'IDLE', ?4, 0, '', '', 0, ?5)",
        rusqlite::params![id, title, file_uri("app"), at, steps],
    )
    .unwrap();
}

fn insert_child(db: &Connection, id: &str, parent: &str, name: &str, at: &str) {
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, '', '', '[]', 'IDLE', ?2, 1, ?3, ?4, 0, 1)",
        rusqlite::params![id, at, parent, name],
    )
    .unwrap();
}

fn put_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push((value & 0x7f) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn put_bytes(out: &mut Vec<u8>, field: u64, body: &[u8]) {
    put_varint(out, field << 3 | 2);
    put_varint(out, body.len() as u64);
    out.extend_from_slice(body);
}

fn raw_summary(title: &str, session: &str) -> Vec<u8> {
    let mut entry = Vec::new();
    put_bytes(&mut entry, 1, b"notchling/sidecar");
    let mut record = Vec::new();
    put_bytes(&mut record, 2, &entry);
    let mut meta = Vec::new();
    put_bytes(&mut meta, 6, session.as_bytes());
    put_bytes(&mut meta, 12, &record);
    let mut out = Vec::new();
    put_bytes(&mut out, 1, title.as_bytes());
    put_bytes(&mut out, 17, &meta);
    out
}

fn open_app_writer(root: &Path) -> Connection {
    std::fs::create_dir_all(root).unwrap();
    let db = Connection::open(root.join(DB_NAME)).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, \
         workspace_uris TEXT, status TEXT, last_modified_time TEXT, source TEXT, \
         nesting_depth INTEGER, raw_summary BLOB, step_count INTEGER);",
    )
    .unwrap();
    db
}

fn insert_app_row(db: &Connection, id: &str, title: &str, at: &str, steps: i64) {
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, ?2, '', ?3, 'IDLE', ?4, '', 0, ?5, ?6)",
        rusqlite::params![
            id,
            title,
            file_uri("app"),
            at,
            raw_summary(title, id),
            steps
        ],
    )
    .unwrap();
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FileSnap {
    len: u64,
    modified: Option<SystemTime>,
}

impl FileSnap {
    fn of(path: &Path) -> Option<FileSnap> {
        let meta = std::fs::metadata(path).ok()?;
        Some(FileSnap {
            len: meta.len(),
            modified: meta.modified().ok(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CopySnap {
    db: Option<FileSnap>,
    wal: Option<FileSnap>,
    shm: Option<FileSnap>,
}

impl CopySnap {
    fn of(copy_dir: &Path) -> CopySnap {
        let copy = copy_file(copy_dir);
        CopySnap {
            db: FileSnap::of(&copy),
            wal: FileSnap::of(&with_suffix(&copy, "-wal")),
            shm: FileSnap::of(&with_suffix(&copy, "-shm")),
        }
    }

    fn written_since(&self, prev: &CopySnap) -> u64 {
        let mut total = 0;
        for (now, before) in [
            (&self.db, &prev.db),
            (&self.wal, &prev.wal),
            (&self.shm, &prev.shm),
        ] {
            if now != before {
                if let Some(snap) = now {
                    total += snap.len;
                }
            }
        }
        total
    }
}

fn disk_bytes_written() -> Option<u64> {
    #[cfg(target_os = "macos")]
    unsafe {
        let mut info: libc::rusage_info_v2 = std::mem::zeroed();
        let ptr = (&mut info as *mut libc::rusage_info_v2).cast::<libc::c_void>();
        let rc = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V2, ptr as *mut _);
        if rc == 0 {
            return Some(info.ri_diskio_byteswritten);
        }
        None
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

fn plain_rows(source_root: &Path, now_secs: f64) -> Vec<Row> {
    let tmp = test_dir("plain-ref");
    let dst = tmp.join(COPY_NAME);
    for suffix in ["", "-wal"] {
        let from = with_suffix(&source_root.join(DB_NAME), suffix);
        if from.is_file() {
            std::fs::copy(&from, with_suffix(&dst, suffix)).unwrap();
        }
    }
    let db = Connection::open_with_flags(&dst, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    let mut statement = db
        .prepare(
            "SELECT conversation_id, title, preview, workspace_uris, status, last_modified_time, \
             step_count FROM conversation_summaries WHERE nesting_depth = 0 \
             ORDER BY last_modified_time DESC",
        )
        .unwrap();
    let text = |row: &rusqlite::Row<'_>, i: usize| -> String {
        row.get::<_, Option<String>>(i)
            .ok()
            .flatten()
            .unwrap_or_default()
    };
    let mapped = statement
        .query_map([], |row| {
            Ok((
                text(row, 0),
                text(row, 1),
                text(row, 2),
                text(row, 3),
                text(row, 4),
                text(row, 5),
                counted(row, 6, STORE),
            ))
        })
        .unwrap();
    let mut out = Vec::new();
    for entry in mapped.flatten() {
        let (id, title, preview, uris, status, modified, steps) = entry;
        let Some(modified) = date(&modified) else {
            continue;
        };
        if out.len() >= LIMIT {
            break;
        }
        let folder = folder(&uris);
        if id.is_empty() || now_secs - modified >= RECENT_SECS || is_own_run(&folder) {
            continue;
        }
        let title = [title, preview]
            .into_iter()
            .find(|t| !t.is_empty())
            .unwrap_or_else(|| "Antigravity Session".to_string());
        out.push(Row {
            id,
            title: title.chars().take(80).collect(),
            folder,
            modified,
            running: status.contains("RUNNING"),
            steps,
        });
    }
    drop(statement);
    drop(db);
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

#[test]
fn unchanged_source_writes_nothing_over_200_reads() {
    let root = test_dir("unchanged-src");
    let copies = test_dir("unchanged-dst");
    let writer = open_writer(&root);
    insert_row(&writer, "base", "Base", FRESH_AT, 1);
    writer
        .pragma_update(None, "wal_checkpoint", "FULL")
        .unwrap();
    insert_row(&writer, "wal-only", "WalOnly", FRESH_AT, 9);
    insert_child(&writer, "kid-1", "base", "research", FRESH_AT);

    let expected = plain_rows(&root, TEST_NOW);
    assert_eq!(expected.len(), 2);

    let first_rows = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
    assert_eq!(first_rows, expected);
    assert_eq!(
        children_cached(&root, &copies, Duration::ZERO, "base").len(),
        1
    );
    assert_eq!(steps(&root, &copies, Duration::ZERO, "wal-only"), Some(9));
    let _ = take_counts();

    let baseline = CopySnap::of(&copies);
    assert!(baseline.wal.is_some(), "wal must remain in copy dir");
    assert!(baseline.shm.is_none(), "shm must never be created");
    let source_wal_len = FileSnap::of(&with_suffix(&root.join(DB_NAME), "-wal"))
        .unwrap()
        .len;
    assert_eq!(baseline.wal.as_ref().unwrap().len, source_wal_len);

    let mut written = 0u64;
    let mut prev = baseline.clone();
    for _ in 0..200 {
        let got = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
        assert_eq!(got, expected);
        assert_eq!(
            rows_checked(&root, &copies, TEST_NOW, Duration::ZERO),
            Some(expected.clone())
        );
        assert_eq!(
            children_cached(&root, &copies, Duration::ZERO, "base").len(),
            1
        );
        assert_eq!(steps(&root, &copies, Duration::ZERO, "wal-only"), Some(9));
        let snap = CopySnap::of(&copies);
        assert!(snap.shm.is_none(), "shm must never appear");
        assert!(snap.wal.is_some(), "wal must remain present");
        written += snap.written_since(&prev);
        prev = snap;
    }
    let (makes, opens) = take_counts();
    assert_eq!(makes, 0, "copy remade over 200 unchanged reads");
    assert_eq!(opens, 0, "copy reopened over 200 unchanged reads");
    assert_eq!(written, 0, "copy folder changed over 200 unchanged reads");
    assert_eq!(prev, baseline);

    drop(writer);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

#[test]
fn growing_wal_source_writes_no_shm_or_checkpoint_over_200_reads() {
    let root = test_dir("grow-src");
    let copies = test_dir("grow-dst");
    let writer = open_writer(&root);
    let filler = "x".repeat(4096);
    for i in 0..16 {
        insert_row(&writer, &format!("init-{i}"), &filler, FRESH_AT, i);
    }
    writer
        .pragma_update(None, "wal_checkpoint", "FULL")
        .unwrap();
    let base_db_len = FileSnap::of(&root.join(DB_NAME)).unwrap().len;

    insert_row(&writer, "seed", "Seed", FRESH_AT, 1);
    let initial = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
    assert!(initial.iter().any(|r| r.id == "seed"));
    let first_snap = CopySnap::of(&copies);
    assert!(first_snap.shm.is_none(), "no shm on first copy read");
    assert!(first_snap.wal.is_some(), "wal must remain after read");
    assert_eq!(
        first_snap.db.as_ref().unwrap().len,
        base_db_len,
        "copy db must not be checkpointed"
    );

    let mut last_wal_len = first_snap.wal.as_ref().unwrap().len;
    for i in 0..200 {
        let id = format!("live-{i}");
        let mins = i / 60;
        let secs = i % 60;
        let at = format!("2026-11-07 11:{mins:02}:{secs:02}.000000+00:00");
        insert_row(&writer, &id, &format!("Row {i}"), &at, i + 2);
        let got = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
        let expected = plain_rows(&root, TEST_NOW);
        assert_eq!(got, expected, "mismatch at read {i}");
        assert!(got.iter().any(|r| r.id == id), "missing WAL row {id}");
        let snap = CopySnap::of(&copies);
        assert!(snap.shm.is_none(), "shm appeared at read {i}");
        let wal_len = snap.wal.as_ref().expect("wal vanished").len;
        let src_wal_len = FileSnap::of(&with_suffix(&root.join(DB_NAME), "-wal"))
            .unwrap()
            .len;
        assert_eq!(wal_len, src_wal_len, "wal rewritten at read {i}");
        assert!(wal_len >= last_wal_len, "wal shrank at read {i}");
        last_wal_len = wal_len;
        assert_eq!(
            snap.db.as_ref().unwrap().len,
            base_db_len,
            "checkpoint happened at read {i}"
        );
    }

    drop(writer);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

#[test]
fn rows_time_limit_expires_rows_while_source_is_unchanged() {
    let root = test_dir("time-src");
    let copies = test_dir("time-dst");
    let writer = open_writer(&root);
    insert_row(&writer, "old-edge", "Edge", "2026-11-07 10:00:00+00:00", 1);
    insert_row(&writer, "newer", "Newer", "2026-11-07 12:00:00+00:00", 2);
    let edge = date("2026-11-07 10:00:00+00:00").unwrap();
    let before_expiry = edge + RECENT_SECS - 1.0;
    let after_expiry = edge + RECENT_SECS + 1.0;

    let first = rows_cached(&root, &copies, before_expiry, Duration::ZERO);
    let ids: Vec<_> = first.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["newer", "old-edge"]);
    let snap_before = CopySnap::of(&copies);
    let _ = take_counts();

    let second = rows_cached(&root, &copies, after_expiry, Duration::ZERO);
    let ids: Vec<_> = second.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["newer"]);
    assert_eq!(take_counts(), (0, 0), "time limit filter must use cache");
    assert_eq!(CopySnap::of(&copies), snap_before);

    drop(writer);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

#[test]
fn source_replaced_removed_and_brought_back() {
    let root = test_dir("swap-src");
    let copies = test_dir("swap-dst");
    let replacement = test_dir("swap-new");
    let returned = test_dir("swap-back");

    let db1 = open_writer(&root);
    insert_row(&db1, "first", "First", FRESH_AT, 1);
    drop(db1);
    let got = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
    assert_eq!(
        got.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["first"]
    );

    let db2 = open_writer(&replacement);
    insert_row(&db2, "second", "Second-longer-title", FRESH_AT, 5);
    insert_row(&db2, "third", "Third", FRESH_AT, 6);
    drop(db2);
    for suffix in ["", "-wal", "-shm"] {
        let from = with_suffix(&replacement.join(DB_NAME), suffix);
        let to = with_suffix(&root.join(DB_NAME), suffix);
        let _ = std::fs::remove_file(&to);
        if from.is_file() {
            std::fs::rename(&from, &to).unwrap();
        }
    }
    let got = rows_checked(&root, &copies, TEST_NOW, Duration::ZERO).unwrap();
    assert_eq!(
        got.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["second", "third"]
    );
    assert!(CopySnap::of(&copies).shm.is_none());

    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(with_suffix(&root.join(DB_NAME), suffix));
    }
    assert!(rows_cached(&root, &copies, TEST_NOW, Duration::ZERO).is_empty());
    assert_eq!(
        rows_checked(&root, &copies, TEST_NOW, Duration::ZERO),
        Some(Vec::new())
    );

    let db3 = open_writer(&returned);
    insert_row(&db3, "back", "Back", FRESH_AT, 11);
    drop(db3);
    for suffix in ["", "-wal", "-shm"] {
        let from = with_suffix(&returned.join(DB_NAME), suffix);
        if from.is_file() {
            std::fs::rename(&from, with_suffix(&root.join(DB_NAME), suffix)).unwrap();
        }
    }
    let got = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
    assert_eq!(
        got.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["back"]
    );
    assert_eq!(got[0].steps.map(|c| c.steps), Some(11));
    assert!(CopySnap::of(&copies).shm.is_none());

    for d in [&root, &copies, &replacement, &returned] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn two_threads_reading_at_once_leave_no_shm_and_consistent_rows() {
    let root = test_dir("two-src");
    let copies = test_dir("two-dst");
    let writer = open_writer(&root);
    for i in 0..10 {
        insert_row(&writer, &format!("s-{i}"), "Title", FRESH_AT, i);
        insert_child(&writer, &format!("c-{i}"), "s-0", "self", FRESH_AT);
    }
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let t_root = root.clone();
    let t_copy = copies.clone();
    let t1 = std::thread::spawn(move || {
        for _ in 0..100 {
            let got = rows_cached(&t_root, &t_copy, TEST_NOW, Duration::ZERO);
            assert!(
                got.len() >= 10,
                "expected at least 10 rows, got {}",
                got.len()
            );
            assert!(CopySnap::of(&t_copy).shm.is_none());
        }
    });
    let t_root2 = root.clone();
    let t_copy2 = copies.clone();
    let t2 = std::thread::spawn(move || {
        for _ in 0..100 {
            let kids = children_cached(&t_root2, &t_copy2, Duration::ZERO, "s-0");
            assert_eq!(kids.len(), 10);
            assert!(CopySnap::of(&t_copy2).shm.is_none());
        }
    });
    for i in 10..30 {
        insert_row(&writer, &format!("s-{i}"), "Added", FRESH_AT, i);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    t1.join().unwrap();
    t2.join().unwrap();
    assert!(CopySnap::of(&copies).shm.is_none());

    drop(writer);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

#[test]
fn app_store_writes_nothing_on_unchanged_and_growing_wal() {
    let base = test_dir("app-wr");
    let cli = base.join("antigravity-cli");
    let app = app_store::root_beside(&cli);
    let copies = base.join("copy");
    let app_copy = app_store::copy_dir_in(&copies);
    std::fs::create_dir_all(&cli).unwrap();
    let writer = open_app_writer(&app);
    let id1 = "79ba6320-1b32-46fe-838d-9bb614eb992d";
    let id2 = "457369a9-35a1-40f8-92b9-26b6398b78a1";
    insert_app_row(&writer, id1, "One", FRESH_AT, 3);
    writer
        .pragma_update(None, "wal_checkpoint", "FULL")
        .unwrap();
    let base_len = FileSnap::of(&app.join(DB_NAME)).unwrap().len;
    insert_app_row(&writer, id2, "Two", FRESH_AT, 7);

    let first = app_store::rows_cached(&cli, &copies, TEST_NOW, Duration::ZERO);
    assert_eq!(first.len(), 2);
    let _ = take_counts();
    let baseline = CopySnap::of(&app_copy);
    assert!(baseline.shm.is_none());
    assert!(baseline.wal.is_some());
    assert_eq!(baseline.db.as_ref().unwrap().len, base_len);

    let mut written = 0u64;
    let mut prev = baseline.clone();
    for _ in 0..200 {
        let got = app_store::rows_cached(&cli, &copies, TEST_NOW, Duration::ZERO);
        assert_eq!(got, first);
        let snap = CopySnap::of(&app_copy);
        assert!(snap.shm.is_none());
        written += snap.written_since(&prev);
        prev = snap;
    }
    assert_eq!(take_counts(), (0, 0));
    assert_eq!(written, 0);
    assert_eq!(prev, baseline);

    drop(writer);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn parsed_caches_are_bounded_and_dropped_on_source_change() {
    let mut parsed = Parsed::new([None, None]);
    for i in 0..(MAX_CHILDREN_CACHED + 20) {
        parsed.children.insert(format!("p-{i}"), Vec::new());
    }
    assert_eq!(parsed.children.len(), MAX_CHILDREN_CACHED);
    for i in 0..(MAX_STEPS_CACHED + 20) {
        parsed.steps.insert(format!("s-{i}"), Some(i as u64));
    }
    assert_eq!(parsed.steps.len(), MAX_STEPS_CACHED);

    let root = test_dir("drop-src");
    let copies = test_dir("drop-dst");
    let writer = open_writer(&root);
    insert_row(&writer, "a", "A", FRESH_AT, 1);
    assert_eq!(steps(&root, &copies, Duration::ZERO, "a"), Some(1));
    let _ = take_counts();
    assert_eq!(steps(&root, &copies, Duration::ZERO, "a"), Some(1));
    assert_eq!(take_counts(), (0, 0));
    writer
        .execute(
            "UPDATE conversation_summaries SET step_count = 42 WHERE conversation_id = 'a'",
            [],
        )
        .unwrap();
    assert_eq!(steps(&root, &copies, Duration::ZERO, "a"), Some(42));
    assert_eq!(take_counts(), (1, 1));
    drop(writer);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

#[test]
fn live_reuse_throttles_rapid_source_changes() {
    let root = test_dir("rate-src");
    let copies = test_dir("rate-dst");
    let writer = open_writer(&root);
    let live = Duration::from_secs(1);
    let _ = take_counts();
    let start = Instant::now();
    for i in 0..20 {
        insert_row(&writer, &format!("r-{i}"), "Rapid", FRESH_AT, i);
        let _ = rows_cached(&root, &copies, TEST_NOW, live);
    }
    let elapsed = start.elapsed();
    let (makes, _) = take_counts();
    if elapsed < live {
        assert_eq!(makes, 1, "live view must copy at most once per second");
    }
    let latest = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
    assert_eq!(latest.len(), 20, "Duration::ZERO reads newest state");
    drop(writer);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

#[test]
#[ignore]
fn measure_50mb_200_reads() {
    let root = test_dir("bench50-src");
    let copies = test_dir("bench50-dst");
    let writer = open_writer(&root);
    let blob = "a".repeat(32_000);
    writer.execute_batch("BEGIN;").unwrap();
    for i in 0..1_600 {
        insert_row(&writer, &format!("fill-{i}"), &blob, FRESH_AT, i);
    }
    writer.execute_batch("COMMIT;").unwrap();
    writer
        .pragma_update(None, "wal_checkpoint", "FULL")
        .unwrap();
    let src_len = FileSnap::of(&root.join(DB_NAME)).unwrap().len;

    let clone_dst = copies.join("clone-test.db");
    let c0 = disk_bytes_written();
    let ct0 = Instant::now();
    std::fs::copy(root.join(DB_NAME), &clone_dst).unwrap();
    let c1 = disk_bytes_written();
    println!(
        "50MB source_len={src_len} raw_fs_copy_os_bytes={:?} elapsed_ms={}",
        c0.zip(c1).map(|(a, b)| b - a),
        ct0.elapsed().as_millis()
    );
    let _ = std::fs::remove_file(&clone_dst);

    insert_row(&writer, "wal-seed", "Seed", FRESH_AT, 1);
    let _ = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
    let mut prev = CopySnap::of(&copies);
    let mut written_unchanged = 0u64;
    let mut shm_unchanged = 0usize;
    let mut ckpt_unchanged = 0usize;
    let _ = take_counts();
    let u0 = disk_bytes_written();
    let ut0 = Instant::now();
    for _ in 0..200 {
        let got = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
        assert!(!got.is_empty());
        let snap = CopySnap::of(&copies);
        if snap.shm.is_some() {
            shm_unchanged += 1;
        }
        if snap.db.as_ref().map(|d| d.len) != Some(src_len) {
            ckpt_unchanged += 1;
        }
        written_unchanged += snap.written_since(&prev);
        prev = snap;
    }
    let u1 = disk_bytes_written();
    let (u_makes, u_opens) = take_counts();
    println!(
        "unchanged_200 copy_dir_bytes={written_unchanged} makes={u_makes} opens={u_opens} \
         shm_seen={shm_unchanged} ckpt_seen={ckpt_unchanged} os_bytes={:?} elapsed_ms={}",
        u0.zip(u1).map(|(a, b)| b - a),
        ut0.elapsed().as_millis()
    );

    let mut written_growing = 0u64;
    let mut shm_growing = 0usize;
    let mut ckpt_growing = 0usize;
    let g0 = disk_bytes_written();
    let gt0 = Instant::now();
    for i in 0..200 {
        insert_row(&writer, &format!("g-{i}"), &format!("G {i}"), FRESH_AT, i);
        let got = rows_cached(&root, &copies, TEST_NOW, Duration::ZERO);
        assert!(!got.is_empty());
        let snap = CopySnap::of(&copies);
        if snap.shm.is_some() {
            shm_growing += 1;
        }
        if snap.db.as_ref().map(|d| d.len) != Some(src_len) {
            ckpt_growing += 1;
        }
        written_growing += snap.written_since(&prev);
        prev = snap;
    }
    let g1 = disk_bytes_written();
    let (g_makes, g_opens) = take_counts();
    println!(
        "growing_200_zero_reuse copy_dir_bytes={written_growing} makes={g_makes} opens={g_opens} \
         shm_seen={shm_growing} ckpt_seen={ckpt_growing} os_bytes={:?} elapsed_ms={}",
        g0.zip(g1).map(|(a, b)| b - a),
        gt0.elapsed().as_millis()
    );

    let mut written_live = 0u64;
    let mut shm_live = 0usize;
    let mut ckpt_live = 0usize;
    let l0 = disk_bytes_written();
    let lt0 = Instant::now();
    for i in 0..200 {
        insert_row(&writer, &format!("l-{i}"), &format!("L {i}"), FRESH_AT, i);
        let got = rows_cached(&root, &copies, TEST_NOW, Duration::from_secs(1));
        assert!(!got.is_empty());
        let snap = CopySnap::of(&copies);
        if snap.shm.is_some() {
            shm_live += 1;
        }
        if snap.db.as_ref().map(|d| d.len) != Some(src_len) {
            ckpt_live += 1;
        }
        written_live += snap.written_since(&prev);
        prev = snap;
    }
    let l1 = disk_bytes_written();
    let (l_makes, l_opens) = take_counts();
    println!(
        "growing_200_live_1s copy_dir_bytes={written_live} makes={l_makes} opens={l_opens} \
         shm_seen={shm_live} ckpt_seen={ckpt_live} os_bytes={:?} elapsed_ms={}",
        l0.zip(l1).map(|(a, b)| b - a),
        lt0.elapsed().as_millis()
    );

    drop(writer);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

#[test]
fn a_failed_read_is_tried_again_while_the_source_stays_the_same() {
    let root = test_dir("retry-src");
    let copies = test_dir("retry-dst");
    let writer = open_writer(&root);
    insert_row(&writer, "base", "Base", FRESH_AT, 4);
    insert_child(&writer, "kid", "base", "helper", FRESH_AT);
    writer
        .pragma_update(None, "wal_checkpoint", "TRUNCATE")
        .unwrap();
    let copy = copy_file(&copies);

    assert_eq!(
        children_cached(&root, &copies, Duration::ZERO, "nobody"),
        []
    );
    let good = std::fs::read(&copy).unwrap();
    std::fs::write(&copy, vec![7u8; good.len()]).unwrap();
    take_counts();
    assert_eq!(rows_checked(&root, &copies, TEST_NOW, Duration::ZERO), None);
    assert_eq!(children_cached(&root, &copies, Duration::ZERO, "base"), []);
    assert_eq!(steps(&root, &copies, Duration::ZERO, "base"), None);

    let broken_at = std::fs::metadata(&copy).unwrap().modified().unwrap();
    std::fs::write(&copy, good).unwrap();
    let file = std::fs::File::options().write(true).open(&copy).unwrap();
    file.set_modified(broken_at).unwrap();
    drop(file);
    let rows = rows_checked(&root, &copies, TEST_NOW, Duration::ZERO).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        children_cached(&root, &copies, Duration::ZERO, "base").len(),
        1
    );
    assert_eq!(steps(&root, &copies, Duration::ZERO, "base"), Some(4));
    assert_eq!(take_counts().0, 0, "the copy itself was never made again");

    drop(writer);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}
