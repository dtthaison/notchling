use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::reach::*;
use super::taint::RunMarks;

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("nl-reach-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    Dir(path)
}

fn member(id: &str, online: bool, home: bool, marked: bool) -> Member {
    Member {
        id: id.into(),
        online,
        home,
        marked,
    }
}

#[test]
fn a_pin_needs_a_marked_member_that_is_not_this_mac() {
    let members = vec![
        member("mac", true, true, true),
        member("m1", true, false, true),
        member("m2", true, false, false),
    ];
    assert_eq!(check_pin("m1", &members), Ok(()));
    assert_eq!(check_pin("m2", &members), Err("not_marked"));
    assert_eq!(check_pin("mac", &members), Err("this_mac"));
    assert_eq!(check_pin("other-org", &members), Err("no_machine"));
}

#[test]
fn a_pinned_bot_runs_on_its_member_and_falls_back_to_the_mac_with_a_reason() {
    let pin = Pin {
        node: "m1".into(),
        set_ms: 1,
    };
    assert_eq!(place(None, &[]), Place::default());
    let online = vec![member("m1", true, false, true)];
    let here = place(Some(&pin), &online);
    assert_eq!(here.node.as_deref(), Some("m1"));
    assert_eq!(here.fallback, None);
    let offline = vec![member("m1", false, false, true)];
    let away = place(Some(&pin), &offline);
    assert_eq!(away.node, None);
    assert_eq!(away.pinned.as_deref(), Some("m1"));
    assert_eq!(away.fallback, Some("offline"));
    assert_eq!(
        place(Some(&pin), &[member("m1", true, false, false)]).fallback,
        Some("not_marked")
    );
    assert_eq!(place(Some(&pin), &[]).fallback, Some("not_member"));
}

#[test]
fn a_pin_is_saved_outside_the_bot_home_and_can_be_cleared() {
    let d = dir();
    let path = pin_path(&d.0, "personal", "assistant");
    assert!(!path.starts_with(d.0.join("bots").join("homes")));
    assert_eq!(load_pin(&path), None);
    let pin = Pin {
        node: "m1".into(),
        set_ms: 5,
    };
    save_pin(&path, Some(&pin)).unwrap();
    assert_eq!(load_pin(&path), Some(pin));
    save_pin(&path, None).unwrap();
    save_pin(&path, None).unwrap();
    assert_eq!(load_pin(&path), None);
}

#[test]
fn outputs_come_home_checked_and_the_member_keeps_nothing_after_the_ack() {
    let d = dir();
    let outbox = Outbox::new(d.0.join("outbox"));
    let bytes: Vec<u8> = (0..(CHUNK as usize * 2 + 10)).map(|i| i as u8).collect();
    let kept = outbox.keep("run-1", "photo.png", &bytes, 100).unwrap();
    assert_eq!(outbox.list("run-1"), vec![kept.clone()]);
    let home = take_home(&kept, soon(), |from| {
        outbox.chunk("run-1", &kept.sha256, from)
    })
    .unwrap();
    assert_eq!(home, bytes);
    assert!(outbox.ack("run-1", &kept.sha256));
    assert!(outbox.list("run-1").is_empty());
    assert!(!d.0.join("outbox").join("run-1").exists());
}

#[test]
fn a_changed_or_short_file_is_refused_at_home() {
    let kept = Kept {
        name: "a.txt".into(),
        sha256: "0".repeat(64),
        size: 3,
        kept_ms: 0,
        private: None,
    };
    assert_eq!(
        take_home(&kept, soon(), |_| Ok(b"abc".to_vec())),
        Err("hash_mismatch")
    );
    assert_eq!(
        take_home(&kept, soon(), |_| Ok(Vec::new())),
        Err("bad_files")
    );
    assert_eq!(
        take_home(&kept, soon(), |_| Ok(b"abcd".to_vec())),
        Err("bad_files")
    );
    let big = Kept {
        size: MAX_RETURN + 1,
        ..kept
    };
    assert_eq!(take_home(&big, soon(), |_| Ok(Vec::new())), Err("too_big"));
}

#[test]
fn a_member_cut_off_drops_its_files_after_a_day_and_refuses_bad_names() {
    let d = dir();
    let outbox = Outbox::new(d.0.clone());
    assert_eq!(outbox.keep("../x", "a", b"a", 0), Err("bad_run"));
    assert_eq!(outbox.keep("r", "../a", b"a", 0), Err("bad_name"));
    assert_eq!(outbox.keep("r", ".hidden", b"a", 0), Err("bad_name"));
    let old = outbox.keep("r", "old.txt", b"old", 0).unwrap();
    let new = outbox.keep("r", "new.txt", b"new", KEEP_MS).unwrap();
    let dropped = outbox.sweep(KEEP_MS + 1);
    assert_eq!(dropped, vec![("r".to_string(), old)]);
    assert_eq!(outbox.list("r"), vec![new]);
    assert_eq!(outbox.chunk("r", &"f".repeat(64), 0), Err("not_found"));
}

#[test]
fn only_plain_files_in_out_are_sent_home() {
    let d = dir();
    std::fs::write(d.0.join("b.txt"), b"b").unwrap();
    std::fs::write(d.0.join("a.txt"), b"a").unwrap();
    std::fs::write(d.0.join(".secret"), b"s").unwrap();
    std::fs::create_dir(d.0.join("sub")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hosts", d.0.join("link")).unwrap();
    let names: Vec<String> = made_files(&d.0).into_iter().map(|m| m.name).collect();
    assert_eq!(names, vec!["a.txt", "b.txt"]);
}

#[test]
fn brain_events_cross_the_node_link_unchanged() {
    use super::turns::BrainEvent as E;
    for event in [
        E::Accepted {
            session: Some("s".into()),
        },
        E::Activity,
        E::Text("hi".into()),
        E::Limit { reset_at: Some(9) },
        E::Usage { context_tokens: 4 },
        E::Refused { reason: "r".into() },
        E::Lost,
        E::Done,
        E::Failed { reason: "f".into() },
        E::Marks(RunMarks::default()),
        E::Marks(RunMarks::OUTSIDE),
    ] {
        assert_eq!(event_of(&event_json(&event)), Some(event));
    }
    for odd in [
        serde_json::json!({"kind": "marks"}),
        serde_json::json!({"kind": "marks", "marks": "odd"}),
    ] {
        assert_eq!(event_of(&odd), Some(E::Marks(RunMarks::GUARDED)));
    }
    assert_eq!(event_of(&serde_json::json!({"kind": "other"})), None);
    assert!(ends(&E::Done) && !ends(&E::Activity));
}

#[test]
fn staged_files_stay_inside_the_staged_home() {
    let root = std::path::Path::new("/r");
    assert_eq!(
        staged_path(root, "SOUL.md"),
        Some(Staged::File(root.join("SOUL.md")))
    );
    assert_eq!(
        staged_path(root, "skills/a/SKILL.md"),
        Some(Staged::File(root.join("skills/a/SKILL.md")))
    );
    assert_eq!(staged_path(root, "../x"), None);
    assert_eq!(staged_path(root, "/etc/x"), None);
    assert_eq!(staged_path(root, ""), None);
}

#[test]
fn a_staged_directory_entry_is_a_directory_and_a_symlink_is_refused() {
    let root = std::path::Path::new("/r");
    assert_eq!(
        staged_path(root, "skills/foo/"),
        Some(Staged::Dir(root.join("skills/foo")))
    );
    assert_eq!(staged_path(root, "skills/link@"), None);
    assert_eq!(staged_path(root, "skills//"), None);
    assert_eq!(
        to_stage(vec![("skills/x@".into(), b"/etc".to_vec())]),
        Err("symlink")
    );
    let big = vec![0u8; (MAX_STAGED_BYTES + 1) as usize];
    assert_eq!(to_stage(vec![("SOUL.md".into(), big)]), Err("too_big"));
    assert!(to_stage(vec![("skills/a/".into(), Vec::new())]).is_ok());
}

#[test]
fn tiny_chunks_and_a_passed_deadline_are_refused_at_home() {
    let d = dir();
    let outbox = Outbox::new(d.0.clone());
    let bytes = vec![7u8; (MIN_CHUNK * 2) as usize];
    let kept = outbox.keep("r", "a.bin", &bytes, 0).unwrap();
    assert_eq!(
        take_home(&kept, soon(), |from| {
            outbox
                .chunk("r", &kept.sha256, from)
                .map(|c| c[..1024.min(c.len())].to_vec())
        }),
        Err("bad_files")
    );
    assert_eq!(
        take_home(&kept, Instant::now(), |from| outbox.chunk(
            "r",
            &kept.sha256,
            from
        )),
        Err("too_slow")
    );
    let small = outbox.keep("r", "s.txt", b"tail", 0).unwrap();
    assert_eq!(
        take_home(&small, soon(), |from| outbox.chunk(
            "r",
            &small.sha256,
            from
        )),
        Ok(b"tail".to_vec())
    );
}

#[test]
fn the_file_cap_counts_one_run_not_leftovers() {
    let d = dir();
    let outbox = Outbox::new(d.0.join("outbox"));
    for i in 0..MAX_FILES {
        outbox
            .keep(
                "r",
                &format!("old-{i:02}.txt"),
                format!("{i}").as_bytes(),
                0,
            )
            .unwrap();
    }
    let out = d.0.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("new.txt"), b"fresh").unwrap();
    let made = made_files(&out);
    assert_eq!(made.len(), 1);
    let kept = outbox
        .keep_file("r", &made[0].name, &made[0].path, 5, false)
        .unwrap();
    assert_eq!(kept.size, 5);
    assert_eq!(outbox.list("r").len(), MAX_FILES + 1);
    let waiting = outbox.waiting("r");
    assert_eq!(waiting.len(), MAX_FILES);
    assert!(waiting.iter().all(|k| k.name.starts_with("old-")));
    assert_eq!(
        outbox.chunk("r", &kept.sha256, 0).unwrap(),
        b"fresh".to_vec()
    );
}

#[test]
fn made_files_stop_at_the_total_cap_without_reading_them() {
    let d = dir();
    let made = made_files(&d.0);
    assert!(made.is_empty());
    let one = Kept {
        name: "a".into(),
        sha256: "0".repeat(64),
        size: MAX_TOTAL / 2 + 1,
        kept_ms: 0,
        private: None,
    };
    let taken = first_within(vec![one.clone(), one.clone()]).unwrap();
    assert_eq!(taken, vec![one.clone()]);
    assert_eq!(first_within(vec![one; MAX_FILES + 1]), Err("too_many"));
}

#[test]
fn buckets_fit_a_run_and_do_not_collide() {
    let a = bucket("org.a", "b");
    let b = bucket("org", "a.b");
    assert_ne!(a, b);
    assert!(valid_run(&a) && valid_run(&b));
    let long = bucket(&"o".repeat(64), &"b".repeat(64));
    assert!(valid_run(&long));
}

#[test]
fn files_the_sweep_drops_are_told_once() {
    let d = dir();
    let outbox = Outbox::new(d.0.clone());
    outbox.keep("r", "lost.txt", b"x", 0).unwrap();
    outbox.sweep(KEEP_MS);
    assert_eq!(outbox.take_dropped("r"), vec!["lost.txt".to_string()]);
    assert!(outbox.take_dropped("r").is_empty());
}

#[test]
fn notes_keep_failures_until_stored_and_clear_when_empty() {
    let d = dir();
    let path = notes_path(&d.0, "personal", "assistant");
    let mut notes = load_notes(&path);
    assert!(notes.is_empty());
    notes.failed(NoteFile {
        name: "a.exe".into(),
        sha256: "1".repeat(64),
        reason: "refused".into(),
        node: "m1".into(),
        at_ms: 0,
    });
    notes.dropped(&["b.txt".to_string()], "m1", 0);
    save_notes(&path, &notes).unwrap();
    let back = load_notes(&path);
    assert_eq!(back.failed.len(), 1);
    assert_eq!(back.dropped[0].name, "b.txt");
    notes.stored(&"1".repeat(64));
    notes.prune(NOTE_KEEP_MS);
    assert!(notes.is_empty());
    save_notes(&path, &notes).unwrap();
    assert!(!path.exists());
}

#[test]
fn files_tried_before_wait_behind_new_ones() {
    let d = dir();
    let outbox = Outbox::new(d.0.clone());
    for i in 0..MAX_FILES {
        let kept = outbox
            .keep(
                "r",
                &format!("old{i}"),
                format!("old {i}").as_bytes(),
                i as i64,
            )
            .unwrap();
        outbox.chunk("r", &kept.sha256, 0).unwrap();
        assert_eq!(outbox.tries("r", &kept.sha256), 1);
    }
    outbox.keep("r", "new.txt", b"new", 1_000).unwrap();
    let waiting = outbox.waiting("r");
    assert_eq!(waiting.len(), MAX_FILES);
    assert_eq!(waiting[0].name, "new.txt");
    let first = &waiting[1];
    outbox.ack("r", &first.sha256);
    assert_eq!(outbox.tries("r", &first.sha256), 0);
}

#[test]
fn stale_temp_copies_go_after_an_hour() {
    let d = dir();
    let outbox = Outbox::new(d.0.clone());
    outbox.keep("r", "kept.txt", b"x", 0).unwrap();
    let temp = d.0.join("r").join(".in-1-0");
    std::fs::write(&temp, b"half").unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    outbox.sweep(now + TEMP_KEEP_MS / 2);
    assert!(temp.exists());
    outbox.sweep(now + TEMP_KEEP_MS + 60_000);
    assert!(!temp.exists());
}

#[test]
fn owed_files_back_off_between_sweeps_and_settle() {
    let mut notes = Notes::default();
    notes.owe("m1", 0);
    assert_eq!(notes.due(0), Some("m1"));
    notes.owe("m1", 0);
    assert_eq!(notes.due(OWED_BACKOFF_MS - 1), None);
    assert_eq!(notes.due(OWED_BACKOFF_MS), Some("m1"));
    notes.owe("m1", OWED_BACKOFF_MS);
    assert_eq!(notes.due(2 * OWED_BACKOFF_MS), None);
    assert_eq!(notes.due(3 * OWED_BACKOFF_MS), Some("m1"));
    for _ in 0..40 {
        notes.owe("m1", 0);
    }
    assert_eq!(notes.retry_ms, Some(OWED_BACKOFF_MAX_MS));
    notes.owe("m2", 0);
    assert_eq!(notes.tries, 1);
    notes.settle();
    assert!(notes.is_empty());
}
