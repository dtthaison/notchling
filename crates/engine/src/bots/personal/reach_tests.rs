use std::path::PathBuf;

use super::reach::*;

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
    let home = take_home(&kept, |from| outbox.chunk("run-1", &kept.sha256, from)).unwrap();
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
    };
    assert_eq!(
        take_home(&kept, |_| Ok(b"abc".to_vec())),
        Err("hash_mismatch")
    );
    assert_eq!(take_home(&kept, |_| Ok(Vec::new())), Err("bad_files"));
    assert_eq!(take_home(&kept, |_| Ok(b"abcd".to_vec())), Err("bad_files"));
    let big = Kept {
        size: MAX_RETURN + 1,
        ..kept
    };
    assert_eq!(take_home(&big, |_| Ok(Vec::new())), Err("too_big"));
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
    let names: Vec<String> = made_files(&d.0).into_iter().map(|(n, _)| n).collect();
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
    ] {
        assert_eq!(event_of(&event_json(&event)), Some(event));
    }
    assert_eq!(event_of(&serde_json::json!({"kind": "other"})), None);
    assert!(ends(&E::Done) && !ends(&E::Activity));
}

#[test]
fn staged_files_stay_inside_the_staged_home() {
    let root = std::path::Path::new("/r");
    assert_eq!(staged_path(root, "SOUL.md"), Some(root.join("SOUL.md")));
    assert_eq!(
        staged_path(root, "skills/a/SKILL.md"),
        Some(root.join("skills/a/SKILL.md"))
    );
    assert_eq!(staged_path(root, "../x"), None);
    assert_eq!(staged_path(root, "/etc/x"), None);
    assert_eq!(staged_path(root, ""), None);
}
