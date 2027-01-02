use super::*;

fn approval(hash: &str) -> Approval {
    Approval {
        project: "/p".to_string(),
        set: "fast".to_string(),
        hash: hash.to_string(),
        by: "mac".to_string(),
        at: "2026-12-10T00:00:00Z".to_string(),
        from: None,
    }
}

fn of(project: &str, hash: &str, day: u32) -> Approval {
    Approval {
        project: project.to_string(),
        at: format!("2026-12-{day:02}T00:00:00Z"),
        ..approval(hash)
    }
}

fn store(tag: &str) -> Approvals {
    let name = format!("nl-approvals-{tag}-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    Approvals::new(&dir)
}

fn hashes(store: &Approvals, project: &str) -> Vec<String> {
    let rows = store.all().into_iter();
    rows.filter(|a| a.project == project)
        .map(|a| a.hash)
        .collect()
}

#[test]
fn a_set_never_approved_is_not_approved() {
    assert_eq!(SetState::of(None, "abc"), SetState::NotApproved);
}

#[test]
fn the_same_hash_is_approved_and_another_is_changed() {
    let a = approval("abc");
    assert_eq!(SetState::of(Some(&a), "abc"), SetState::Approved);
    assert_eq!(SetState::of(Some(&a), "abd"), SetState::Changed);
}

#[test]
fn states_round_trip_through_their_names() {
    for state in [SetState::Approved, SetState::Changed, SetState::NotApproved] {
        assert_eq!(SetState::parse(state.as_str()), Some(state));
    }
    assert_eq!(SetState::parse("invalid"), None);
}

#[test]
fn each_content_keeps_its_approval_and_the_newest_is_read_first() {
    let s = store("contents");
    s.put(of("q", "other", 1)).unwrap();
    for n in 0..MAX_CONTENTS + 2 {
        s.put(of("p", &format!("h{n}"), 2)).unwrap();
    }
    let held = hashes(&s, "p");
    assert_eq!(held.len(), MAX_CONTENTS);
    assert_eq!(held[0], format!("h{}", MAX_CONTENTS + 1));
    assert_eq!(s.get("p", "fast", "h2").unwrap().hash, "h2");
    for gone in ["h0", "h1", "never"] {
        let shown = s.get("p", "fast", gone).unwrap();
        assert_eq!(shown.hash, held[0]);
        assert_eq!(SetState::of(Some(&shown), gone), SetState::Changed);
    }
    s.put(of("p", "h5", 3)).unwrap();
    let again = hashes(&s, "p");
    assert_eq!((again.len(), again[0].as_str()), (MAX_CONTENTS, "h5"));
    assert_eq!(again.iter().filter(|h| *h == "h5").count(), 1);
    assert_eq!(hashes(&s, "q"), ["other"]);
}

#[test]
fn taking_an_approval_away_takes_every_content_of_that_set() {
    let s = store("remove");
    for hash in ["a", "b", "c"] {
        s.put(of("p", hash, 1)).unwrap();
    }
    let mut full = of("p", "a", 1);
    full.set = "full".to_string();
    s.put(full).unwrap();
    assert_eq!(s.remove("p", "fast"), Ok(true));
    assert_eq!(s.get("p", "fast", "a"), None);
    assert_eq!(s.get("p", "full", "a").unwrap().set, "full");
}

#[test]
fn a_fold_keeps_every_content_once_with_the_newest_first() {
    let s = store("fold");
    s.put(of("home", "a", 3)).unwrap();
    s.put(of("one", "b", 5)).unwrap();
    s.put(of("one", "a", 9)).unwrap();
    let mut copy = of("two", "c", 1);
    copy.from = Some("home".to_string());
    s.put(copy).unwrap();
    s.put(of("else", "b", 2)).unwrap();
    let home = |p: &str| ["one", "two"].contains(&p).then(|| "home".to_string());
    assert_eq!(s.fold(&home), Ok(3));
    assert_eq!(hashes(&s, "home"), ["b", "a", "c"]);
    assert_eq!(s.get("home", "fast", "a").unwrap().at, of("", "", 3).at);
    assert_eq!(s.get("home", "fast", "c").unwrap().from, None);
    assert_eq!(hashes(&s, "else"), ["b"]);
    assert_eq!(s.all().len(), 4);
    assert_eq!(s.fold(&home), Ok(0));
}

fn project_saying(tag: &str, word: &str) -> (PathBuf, String) {
    let name = format!("nl-approvals-project-{tag}-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let step = serde_json::json!({"id": "a", "run": ["/bin/echo", word]});
    let file = serde_json::json!({"version": 1, "sets": {"fast": {"steps": [step]}}});
    let path = dir.join(config::CONFIG_PATH);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, file.to_string()).unwrap();
    let hash = config::load(&dir).sets[0].as_ref().unwrap().1.clone();
    (dir, hash)
}

#[test]
fn an_approval_that_was_used_is_the_newest_again_and_written_only_then() {
    let s = store("used");
    for hash in ["a", "b", "c"] {
        s.put(of("p", hash, 1)).unwrap();
    }
    assert_eq!(s.used("p", "fast", "a"), Ok(true));
    assert_eq!(hashes(&s, "p"), ["a", "c", "b"]);
    for hash in ["a", "never"] {
        assert_eq!(s.used("p", "fast", hash), Ok(false), "{hash}");
    }
    assert_eq!(hashes(&s, "p"), ["a", "c", "b"]);
    s.put(of("lane", "new", 1)).unwrap();
    let home = |p: &str| (p == "lane").then(|| "p".to_string());
    assert_eq!(s.fold(&home), Ok(1));
    assert_eq!(hashes(&s, "p")[0], "a");
}

#[test]
fn what_the_main_folder_has_now_is_never_the_one_dropped() {
    let s = store("current");
    let (dir, now) = project_saying("current", "now");
    let project = dir.display().to_string();
    s.put(of(&project, &now, 1)).unwrap();
    for n in 0..MAX_CONTENTS + 2 {
        s.put(of(&project, &format!("h{n}"), 2)).unwrap();
    }
    let held = hashes(&s, &project);
    assert_eq!(held.len(), MAX_CONTENTS);
    assert!(held.contains(&now) && !held.contains(&"h2".to_string()));
    for n in 0..3 {
        s.put(of(&format!("lane{n}"), &format!("l{n}"), 3)).unwrap();
    }
    let home = |p: &str| p.starts_with("lane").then(|| project.clone());
    assert_eq!(s.fold(&home), Ok(3));
    let held = hashes(&s, &project);
    assert_eq!(held.len(), MAX_CONTENTS);
    assert!(held.contains(&now) && held.contains(&"l0".to_string()));
    let mut rows = s.all();
    rows.extend((rows.len()..MAX_APPROVALS).map(|n| of(&format!("p{n}"), "h", 3)));
    s.write(&rows).unwrap();
    for n in 0..MAX_CONTENTS - 1 {
        s.put(of(&format!("fresh{n}"), "h", 4)).unwrap();
    }
    assert_eq!(hashes(&s, &project), [now]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_full_store_loses_the_oldest_content_of_the_project_changed_longest_ago() {
    let s = store("full");
    let mut rows = vec![of("old", "new", 2), of("old", "first", 1)];
    rows.extend((2..MAX_APPROVALS).map(|n| of(&format!("p{n}"), "h", 3)));
    s.write(&rows).unwrap();
    s.put(of("fresh", "h", 4)).unwrap();
    assert_eq!(s.all().len(), MAX_APPROVALS);
    assert_eq!(hashes(&s, "old"), ["new"]);
    assert_eq!(hashes(&s, "fresh"), ["h"]);
}
