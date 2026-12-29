use super::*;
use rusqlite::Connection;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-agy-sum-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const NOW: f64 = 1_794_182_400.0;

fn antigravity_db(root: &Path) -> Connection {
    let db = Connection::open(root.join(DB_NAME)).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    db.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, \
         workspace_uris TEXT, status TEXT, last_modified_time TEXT, nesting_depth INTEGER);",
    )
    .unwrap();
    db
}

#[allow(clippy::too_many_arguments)]
fn insert(
    db: &Connection,
    id: &str,
    title: &str,
    preview: &str,
    uris: &str,
    status: &str,
    at: &str,
    depth: i64,
) {
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![id, title, preview, uris, status, at, depth],
    )
    .unwrap();
}

#[test]
fn it_reads_recent_top_level_rows_from_a_copy_with_its_wal() {
    let root = scratch("root");
    let copies = scratch("copy");
    let db = antigravity_db(&root);
    insert(
        &db,
        "new",
        "Fix the build",
        "",
        "[\"file:///Users/me/My%20App\"]",
        "IDLE",
        "2026-11-07 10:00:00.123456+00:00",
        0,
    );
    insert(
        &db,
        "old",
        "Ancient",
        "",
        "[]",
        "IDLE",
        "2026-10-01 10:00:00.000000+00:00",
        0,
    );
    insert(
        &db,
        "sub",
        "A subagent",
        "",
        "[]",
        "IDLE",
        "2026-11-07 11:00:00.000000+00:00",
        1,
    );
    insert(
        &db,
        "prev",
        "",
        "first words",
        "[]",
        "RUNNING",
        "2026-11-07 12:00:00.000000+00:00",
        0,
    );
    insert(
        &db,
        "none",
        "",
        "",
        "not json",
        "IDLE",
        "2026-11-06 12:00:00.000000+00:00",
        0,
    );
    insert(&db, "bad-date", "x", "", "[]", "IDLE", "yesterday", 0);
    assert!(
        root.join("conversation_summaries.db-wal").is_file(),
        "the rows are in the WAL"
    );

    let found = rows(&root, &copies.join("agy"), NOW);
    let ids: Vec<&str> = found.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        ["prev", "new", "none"],
        "newest first; old, nested and undated rows left out"
    );
    assert_eq!(found[0].title, "first words");
    assert!(found[0].running);
    assert_eq!(found[0].folder, "");
    assert_eq!(found[1].folder, "/Users/me/My App");
    assert_eq!(found[1].row_id(), "agy:new");
    assert_eq!(found[2].title, "Antigravity Session");
    let foreign = found[1].to_foreign(true);
    assert_eq!(foreign.project, "My App");
    assert!(foreign.working);
    assert_eq!(foreign.since_ms, found[1].modified * 1000.0);

    drop(db);
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

#[test]
fn the_copy_is_made_fresh_each_time_and_a_missing_database_is_empty() {
    let root = scratch("fresh-root");
    let copies = scratch("fresh-copy");
    assert!(rows(&root, &copies, NOW).is_empty(), "no database");
    let db = antigravity_db(&root);
    insert(
        &db,
        "a",
        "One",
        "",
        "[]",
        "IDLE",
        "2026-11-07 10:00:00.000000+00:00",
        0,
    );
    assert_eq!(rows(&root, &copies, NOW).len(), 1);
    insert(
        &db,
        "b",
        "Two",
        "",
        "[]",
        "IDLE",
        "2026-11-07 11:00:00.000000+00:00",
        0,
    );
    assert_eq!(
        rows(&root, &copies, NOW).len(),
        2,
        "the second read copies again"
    );
    let junk = scratch("junk-root");
    std::fs::write(junk.join(DB_NAME), b"not a database at all").unwrap();
    assert!(rows(&junk, &copies, NOW).is_empty());
    for d in [&root, &copies, &junk] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_young_copy_is_read_again_not_made_again_and_an_old_one_is_remade() {
    let root = scratch("reuse-root");
    let copies = scratch("reuse-copy");
    let db = antigravity_db(&root);
    let add = |id: &str| {
        insert(
            &db,
            id,
            id,
            "",
            "[]",
            "IDLE",
            "2026-11-07 10:00:00.000000+00:00",
            0,
        )
    };
    add("a");
    let minute = Duration::from_secs(60);
    assert_eq!(rows_cached(&root, &copies, NOW, minute).len(), 1);
    add("b");
    assert_eq!(
        rows_cached(&root, &copies, NOW, minute).len(),
        1,
        "within the reuse time the copy is not made again"
    );
    assert_eq!(rows_cached(&root, &copies, NOW, Duration::ZERO).len(), 2);
    assert_eq!(rows(&root, &copies, NOW).len(), 2);
    let other = scratch("reuse-other");
    assert_eq!(rows_cached(&root, &other, NOW, minute).len(), 2);
    for d in [&root, &copies, &other] {
        let _ = std::fs::remove_dir_all(d);
    }
}

fn add(db: &Connection, id: &str) {
    let at = "2026-11-07 10:00:00.000000+00:00";
    insert(db, id, id, "", "[]", "IDLE", at, 0);
}

fn listed(root: &Path, copies: &Path) -> Vec<String> {
    let mut ids: Vec<_> = rows(root, copies, NOW).into_iter().map(|r| r.id).collect();
    ids.sort();
    ids
}

#[test]
fn a_database_that_did_not_change_is_not_copied_again() {
    let root = scratch("same-root");
    let copies = scratch("same-copy");
    let db = antigravity_db(&root);
    add(&db, "a");
    assert_eq!(listed(&root, &copies), ["a"]);
    add(
        &Connection::open(copy_file(&copies)).unwrap(),
        "in the copy",
    );
    assert_eq!(listed(&root, &copies), ["a", "in the copy"], "read again");
    add(&db, "b");
    assert_eq!(listed(&root, &copies), ["a", "b"], "copied again");
    for d in [&root, &copies] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_copy_that_was_not_whole_is_made_again() {
    let root = scratch("half-root");
    let copies = scratch("half-copy");
    let db = antigravity_db(&root);
    add(&db, "a");
    let in_the_way = with_suffix(&copy_file(&copies), "-wal");
    std::fs::create_dir(&in_the_way).unwrap();
    assert_eq!(listed(&root, &copies), [""; 0]);
    std::fs::remove_dir(&in_the_way).unwrap();
    assert_eq!(listed(&root, &copies), ["a"]);
    for d in [&root, &copies] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn an_unchanged_copy_is_kept_for_five_minutes_at_most() {
    let stamp = |len| [Some((SystemTime::UNIX_EPOCH, len)), None];
    let made = |from| Made {
        at: Instant::now(),
        from,
        parsed: None,
    };
    let (second, five) = (Duration::from_secs(1), Duration::from_secs(300));
    let kept = made(Some(stamp(1)));
    assert!(kept.serves(second, Duration::ZERO, stamp(1)));
    assert!(!kept.serves(second, Duration::ZERO, stamp(2)), "changed");
    assert!(kept.serves(second, 2 * second, stamp(2)), "young enough");
    assert!(!kept.serves(five, Duration::ZERO, stamp(1)), "too old");
    let unsure = made(None);
    assert!(!unsure.serves(second, Duration::ZERO, stamp(1)));
}

#[test]
fn calls_at_the_same_time_do_not_break_each_other() {
    let root = scratch("race-root");
    let copies = scratch("race-copy");
    let db = antigravity_db(&root);
    for n in 0..20 {
        insert(
            &db,
            &format!("s{n}"),
            "Title",
            "",
            "[]",
            "IDLE",
            "2026-11-07 10:00:00.000000+00:00",
            0,
        );
    }
    let threads: Vec<_> = (0..8)
        .map(|n| {
            let (root, copies) = (root.clone(), copies.clone());
            std::thread::spawn(move || {
                let reuse = if n % 2 == 0 {
                    Duration::ZERO
                } else {
                    Duration::from_secs(60)
                };
                (0..10)
                    .map(|_| rows_cached(&root, &copies, NOW, reuse).len())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for t in threads {
        assert!(
            t.join().unwrap().iter().all(|n| *n == 20),
            "a read never saw a half-made copy"
        );
    }
    for d in [&root, &copies] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn dates_folders_and_titles() {
    assert_eq!(
        date("2026-11-05 16:57:03.335872+00:00"),
        Some(1_793_897_823.0)
    );
    assert_eq!(date("2026-11-05 16:57:03"), Some(1_793_897_823.0));
    assert_eq!(date("nope"), None);
    assert_eq!(folder("[\"file:///a/b\",\"file:///c\"]"), "/a/b");
    assert_eq!(folder("[\"https://x\"]"), "");
    assert_eq!(folder("[]"), "");
    assert_eq!(folder("[\"file:///a%2"), "");
    assert_eq!(folder("[\"file:///a%41%\"]"), "/aA%");
    assert_eq!(folder("[\"file:///C:/work/app\"]"), "C:/work/app");
    assert_eq!(folder("[\"file:///c%3A/work/app\"]"), "c:/work/app");
    assert_eq!(folder("[\"file:///ab:/work\"]"), "/ab:/work");
    assert_eq!(folder("[\"file:///a:b/work\"]"), "/a:b/work");
    assert_eq!(title("one\ntwo"), "one");
    assert_eq!(title(&"x".repeat(80)).chars().count(), 58);
    assert!(title(&"x".repeat(80)).ends_with('…'));
}

#[test]
fn the_steps_of_a_session_are_read_when_the_table_counts_them() {
    let root = scratch("steps");
    let copies = scratch("steps-copy");
    let db = antigravity_db(&root);
    insert(&db, "one", "", "", "[]", "IDLE", "", 0);
    let read = |id: &str| steps(&root, &copies, Duration::ZERO, id);
    assert_eq!(read("one"), None, "a table without the column");
    db.execute_batch(
        "ALTER TABLE conversation_summaries ADD COLUMN step_count INTEGER; \
         UPDATE conversation_summaries SET step_count = 7;",
    )
    .unwrap();
    assert_eq!((read("one"), read("two")), (Some(7), None));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}

const OWN_RUN: &str =
    "[\"file:///w/notchling-bots-verify/0123456789abcdef0123456789abcdef/empty\"]";

#[test]
fn a_bots_own_runs_are_no_rows_and_leave_the_room_to_the_users() {
    let root = scratch("own-root");
    let copies = scratch("own-copy");
    let db = antigravity_db(&root);
    let at = "2026-11-07 10:00:00.000000+00:00";
    let older = "2026-11-07 09:00:00.000000+00:00";
    for i in 0..LIMIT {
        let id = format!("own-{i}");
        insert(&db, &id, "Classify", "", OWN_RUN, "RUNNING", at, 0);
    }
    let mine = "[\"file:///work/app\"]";
    insert(&db, "mine", "Fix it", "", mine, "IDLE", older, 0);
    let ids: Vec<String> = rows(&root, &copies, NOW)
        .into_iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, ["mine"]);
}

#[cfg(unix)]
#[test]
fn a_copy_without_its_wal_gives_no_step_count() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("torn-root");
    let copies = scratch("torn-copy");
    let db = antigravity_db(&root);
    insert(
        &db,
        "one",
        "Torn",
        "",
        "[]",
        "IDLE",
        "2026-11-07 10:00:00.000000+00:00",
        0,
    );
    db.execute_batch(
        "ALTER TABLE conversation_summaries ADD COLUMN step_count INTEGER; \
         UPDATE conversation_summaries SET step_count = 34; \
         PRAGMA wal_checkpoint(FULL); \
         UPDATE conversation_summaries SET step_count = 40;",
    )
    .unwrap();
    let wal = root.join(format!("{DB_NAME}-wal"));
    let mode = |mode| std::fs::set_permissions(&wal, std::fs::Permissions::from_mode(mode));
    mode(0o000).unwrap();
    let rows = rows_checked(&root, &copies, NOW, Duration::ZERO).unwrap();
    mode(0o600).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].steps, None);
    let whole = rows_checked(&root, &copies, NOW, Duration::ZERO).unwrap();
    assert!(whole[0].steps.is_some());
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&copies);
}
