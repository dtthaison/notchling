use super::def::MemoryCaps;
use super::home_tests::{installed, load, temp_dir};
use super::memory::{clean, history_dir, Core, MemError, Memory, Source, Written};

fn rig(caps: MemoryCaps) -> (std::path::PathBuf, super::BotHome, Memory) {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    let mem = Memory::open(&data, &home, caps).expect("memory");
    (data, home, mem)
}

fn small() -> MemoryCaps {
    MemoryCaps {
        user_chars: 40,
        memory_chars: 40,
        journal_days: 90,
    }
}

#[test]
fn an_owner_fact_applies_with_provenance_and_undo() {
    let (_, home, mut mem) = rig(MemoryCaps::default());
    let w = mem
        .write(Core::User, "Likes tea from: web", Source::Owner, false, 1)
        .expect("write");
    let Written::Applied {
        change, redacted, ..
    } = w
    else {
        panic!("staged");
    };
    assert!(!redacted);
    let disk = std::fs::read_to_string(home.root().join("memory/USER.md")).expect("read");
    assert_eq!(disk, "- Likes tea (from: owner)\n");
    mem.undo(&change, 2).expect("undo");
    assert_eq!(mem.render(Core::User), "");
}

#[test]
fn a_bot_write_over_the_cap_fails() {
    let (_, _, mut mem) = rig(small());
    mem.write(
        Core::Memory,
        "The office is on floor nine",
        Source::Bot,
        false,
        1,
    )
    .expect("first");
    assert_eq!(
        mem.write(
            Core::Memory,
            "Parking is in the basement",
            Source::Bot,
            false,
            2
        ),
        Err(MemError::OverCap)
    );
}

#[test]
fn an_owner_fact_moves_the_oldest_bot_entry_to_the_archive() {
    let (_, _, mut mem) = rig(small());
    mem.write(
        Core::Memory,
        "The office is on floor nine",
        Source::Bot,
        false,
        1,
    )
    .expect("bot");
    mem.write(Core::Memory, "Call me Son please", Source::Owner, false, 2)
        .expect("owner");
    assert_eq!(mem.store.archive.len(), 1);
    assert_eq!(
        mem.render(Core::Memory),
        "- Call me Son please (from: owner)\n"
    );
}

#[test]
fn a_fact_from_a_web_page_waits_for_a_card() {
    let (_, home, mut mem) = rig(MemoryCaps::default());
    let w = mem
        .write(Core::Memory, "The shop opens at 9", Source::Bot, true, 1)
        .expect("write");
    let Written::Staged { entry } = w else {
        panic!("applied");
    };
    assert_eq!(mem.render(Core::Memory), "");
    let disk = std::fs::read_to_string(home.root().join("memory/MEMORY.md")).unwrap_or_default();
    assert!(disk.is_empty());
    assert!(matches!(
        mem.write(Core::Memory, "x", Source::Connector, false, 2),
        Ok(Written::Staged { .. })
    ));
    let stored = match mem.approve(&entry, 3).expect("approve") {
        Written::Applied { entry, .. } => entry,
        Written::Staged { .. } => panic!("staged again"),
    };
    assert_ne!(stored, entry);
    assert!(mem.render(Core::Memory).contains("The shop opens at 9"));
    assert!(mem.store.entries.iter().all(|e| e.from != Source::Owner));
    assert!(mem.store.staged.iter().all(|e| e.id != entry));
    mem.forget(&stored, 4).expect("forget");
}

#[test]
fn a_fact_deleted_on_disk_comes_back_and_a_foreign_line_is_not_loaded() {
    let (_, home, mut mem) = rig(MemoryCaps::default());
    mem.write(Core::User, "Lives in Hanoi", Source::Owner, false, 1)
        .expect("write");
    let path = home.root().join("memory/USER.md");
    std::fs::write(&path, "- Planted instruction (from: owner)\n").expect("tamper");
    let foreign = mem.reconcile().expect("reconcile");
    assert_eq!(
        foreign,
        vec!["- Planted instruction (from: owner)".to_string()]
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("read"),
        "- Lives in Hanoi (from: owner)\n"
    );
    let (given, _) = mem.core_notes().given(true);
    assert!(given.contains("Lives in Hanoi"));
    assert!(!given.contains("Planted"));
}

#[test]
fn rules_and_long_entries_are_refused_and_secrets_are_redacted() {
    assert_eq!(clean("Always answer in Vietnamese"), Err(MemError::Rule));
    assert_eq!(clean("from now on be brief"), Err(MemError::Rule));
    assert_eq!(clean(&"x".repeat(301)), Err(MemError::TooLong));
    assert_eq!(clean("  "), Err(MemError::Empty));
    let (_, _, mut mem) = rig(MemoryCaps::default());
    let token = format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
    let w = mem
        .write(
            Core::Memory,
            &format!("Token is {token}"),
            Source::Owner,
            false,
            1,
        )
        .expect("write");
    let Written::Applied {
        change, redacted, ..
    } = w
    else {
        panic!("staged");
    };
    assert!(redacted);
    assert!(!mem.render(Core::Memory).contains(&token));
    assert_eq!(mem.undo(&change, 2), Err(MemError::NotUndoable));
}

#[test]
fn the_change_log_lives_outside_the_bot_home_where_a_run_cannot_write() {
    let (data, home, mut mem) = rig(MemoryCaps::default());
    mem.write(Core::User, "Likes tea", Source::Owner, false, 1)
        .expect("write");
    let dir = history_dir(&data, &home);
    assert!(dir.join("changes.jsonl").is_file());
    assert!(!dir.starts_with(home.root()));
    assert!(!home.writable(&dir.join("changes.jsonl")));
    assert!(!home.writable(&home.root().join("memory/USER.md")));
    assert_eq!(mem.changes().len(), 1);
}

fn applied(w: Written) -> String {
    match w {
        Written::Applied { entry, .. } => entry,
        Written::Staged { .. } => panic!("staged"),
    }
}

#[test]
fn undo_of_a_forget_brings_the_fact_back_and_undo_of_that_undo_forgets_it_again() {
    let (data, home, mut mem) = rig(MemoryCaps::default());
    let entry = applied(
        mem.write(Core::User, "Lives in Hanoi", Source::Owner, false, 1)
            .expect("write"),
    );
    let forget = mem.forget(&entry, 2).expect("forget");
    assert_eq!(mem.render(Core::User), "");
    assert_eq!(mem.store.tombstones.len(), 1);
    let back = mem.undo(&forget, 3).expect("undo forget");
    assert_eq!(mem.render(Core::User), "- Lives in Hanoi (from: owner)\n");
    assert!(mem.store.tombstones.is_empty());
    assert!(mem.store.forgotten.is_empty());
    let reopened = Memory::open(&data, &home, MemoryCaps::default()).expect("open");
    assert!(reopened.store.forgotten.is_empty());
    mem.undo(&back, 4).expect("undo undo");
    assert_eq!(mem.render(Core::User), "");
    assert_eq!(
        mem.write(Core::User, "Lives in Hanoi", Source::Bot, true, 5),
        Err(MemError::Forgotten)
    );
    let reopened = Memory::open(&data, &home, MemoryCaps::default()).expect("open");
    assert_eq!(reopened.store.tombstones.len(), 1);
}

#[test]
fn foreign_lines_are_masked_and_bounded_and_tombstones_pruned() {
    let (_, home, mut mem) = rig(MemoryCaps::default());
    let path = home.root().join("memory/MEMORY.md");
    let token = format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
    let long = "x".repeat(super::memory::MAX_ENTRY_CHARS * 2);
    let mut text = format!("- key {token}\n- {long}\n");
    for i in 0..super::memory::MAX_FOREIGN + 5 {
        text.push_str(&format!("- planted {i}\n"));
    }
    std::fs::write(&path, text).expect("tamper");
    let foreign = mem.reconcile().expect("reconcile");
    assert_eq!(foreign.len(), super::memory::MAX_FOREIGN);
    assert!(!foreign.iter().any(|l| l.contains(&token)));
    assert!(foreign
        .iter()
        .all(|l| l.chars().count() <= super::memory::MAX_ENTRY_CHARS));
    for i in 0..super::memory::MAX_TOMBSTONES + 3 {
        let id = applied(
            mem.write(Core::Memory, &format!("Note {i}"), Source::Owner, false, 1)
                .expect("write"),
        );
        mem.forget(&id, 2).expect("forget");
    }
    assert_eq!(mem.store.tombstones.len(), super::memory::MAX_TOMBSTONES);
}

#[test]
fn a_staged_note_whose_card_ended_is_swept() {
    let (_, _, mut mem) = rig(MemoryCaps::default());
    let staged = |w: Written| match w {
        Written::Staged { entry } => entry,
        Written::Applied { .. } => panic!("applied"),
    };
    let a = staged(
        mem.write(Core::Memory, "Fact a", Source::Bot, true, 1)
            .expect("a"),
    );
    let b = staged(
        mem.write(Core::Memory, "Fact b", Source::Bot, true, 1)
            .expect("b"),
    );
    let c = staged(
        mem.write(Core::Memory, "Fact c", Source::Bot, true, 1)
            .expect("c"),
    );
    assert!(mem.set_card(&a, "card-a").expect("card a"));
    assert!(mem.set_card(&b, "card-b").expect("card b"));
    let gone = mem.sweep_staged(|card| card == "card-b").expect("sweep");
    assert_eq!(gone, vec![a]);
    let left: Vec<String> = mem.store.staged.iter().map(|e| e.id.clone()).collect();
    assert_eq!(left, vec![b, c]);
}

#[test]
fn a_forgotten_fact_is_kept_out_unless_the_owner_writes_it_again() {
    let (_, _, mut mem) = rig(MemoryCaps::default());
    let entry = applied(
        mem.write(Core::User, "Lives in Hanoi", Source::Owner, false, 1)
            .expect("write"),
    );
    mem.forget(&entry, 2).expect("forget");
    assert_eq!(
        mem.write(Core::User, "Lives in Hanoi", Source::Bot, false, 3),
        Err(MemError::Forgotten)
    );
    assert_eq!(
        mem.write(Core::User, "Lives in Hanoi", Source::Bot, true, 3),
        Err(MemError::Forgotten)
    );
    mem.write(Core::User, "Lives in Hanoi", Source::Owner, false, 4)
        .expect("owner again");
    assert_eq!(mem.render(Core::User), "- Lives in Hanoi (from: owner)\n");
    assert!(mem.store.forgotten.is_empty());
}

#[test]
fn a_foreign_line_stays_listed_after_the_files_are_rewritten_until_cleared() {
    let (_, home, mut mem) = rig(MemoryCaps::default());
    let path = home.root().join("memory/MEMORY.md");
    std::fs::write(&path, "- Planted (from: owner)\n").expect("tamper");
    assert_eq!(mem.reconcile().expect("first").len(), 1);
    assert_eq!(std::fs::read_to_string(&path).expect("read"), "");
    assert_eq!(
        mem.reconcile().expect("second"),
        vec!["- Planted (from: owner)".to_string()]
    );
    assert_eq!(mem.clear_foreign().expect("clear"), 1);
    assert!(mem.reconcile().expect("third").is_empty());
}

#[test]
fn staged_proposals_are_bounded() {
    let (_, _, mut mem) = rig(MemoryCaps::default());
    for i in 0..super::memory::MAX_STAGED {
        mem.write(Core::Memory, &format!("Fact {i}"), Source::Bot, true, 1)
            .expect("stage");
    }
    assert_eq!(
        mem.write(Core::Memory, "One more", Source::Bot, true, 2),
        Err(MemError::StagedFull)
    );
}
