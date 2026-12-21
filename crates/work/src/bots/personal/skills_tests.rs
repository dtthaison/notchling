use super::check_run;
use super::home_tests::{installed, load, store, temp_dir};
use super::skills::{
    builtin, card_parts, card_text, from_files, index, install, load_rows, origin_changed,
    read_folder, read_installed, read_opened, recover, remove, set_enabled, shown_name, stage,
    sweep_staged, take_staged, Origin, Row, SkillError, INDEX_LINE, INDEX_TOTAL, INTENT_FILE,
    MAX_BYTES, MAX_SKILLS, SKILL_FILE,
};
use super::PersonalError;
use std::path::Path;

fn skill(name: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: Does {name}.\n---\n## When to use\n## When not to use\n## Red flags\n{body}\n")
}

fn one(name: &str, body: &str) -> Vec<(String, Vec<u8>)> {
    vec![(SKILL_FILE.to_string(), skill(name, body).into_bytes())]
}

fn origin(source: &'static str, origin: &'static str) -> Origin<'static> {
    Origin {
        source,
        origin,
        by: "owner",
        card: None,
        now: 2_000,
    }
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, text).expect("write");
}

#[test]
fn a_skill_keeps_text_files_drops_the_rest_and_warns_on_missing_headings() {
    let b = from_files(vec![
        (SKILL_FILE.into(), skill("brief", "Body").into_bytes()),
        ("references/a.md".into(), b"More".to_vec()),
        ("run.sh".into(), b"#!/bin/sh".to_vec()),
        ("references/bin.md".into(), vec![0xff, 0xfe]),
    ])
    .expect("bundle");
    assert_eq!(b.name, "brief");
    assert_eq!(b.files.len(), 2);
    assert_eq!(b.dropped, vec!["references/bin.md", "run.sh"]);
    assert!(b.warnings.is_empty());
    let bare = from_files(vec![(
        SKILL_FILE.into(),
        b"---\nname: bare\ndescription: x\n---\nBody".to_vec(),
    )])
    .expect("bare");
    assert_eq!(bare.warnings.len(), 3);
}

#[test]
fn the_checks_refuse_hidden_characters_secrets_vault_references_and_sizes() {
    let token = format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
    let cases = [
        (one("a", "x\u{202E}y"), "skill_hidden_characters"),
        (one("a", &format!("use {token}")), "skill_secret"),
        (one("a", "read vault:mail-pass"), "skill_vault_reference"),
        (one("a", &"x".repeat(20_001)), "skill_too_long"),
        (one("Bad Name", "x"), "skill_name"),
        (
            vec![("README.md".into(), b"x".to_vec())],
            "skill_no_skill_md",
        ),
        (
            vec![(SKILL_FILE.into(), b"no front matter".to_vec())],
            "skill_front_matter",
        ),
    ];
    for (files, code) in cases {
        assert_eq!(from_files(files).map(|_| ()).unwrap_err().code(), code);
    }
    let mut many = one("a", "x");
    for i in 0..10 {
        many.push((format!("references/{i}.md"), b"r".to_vec()));
    }
    assert_eq!(from_files(many).unwrap_err(), SkillError::TooManyFiles);
}

#[test]
fn the_built_in_skills_pass_their_own_checks() {
    for name in ["brief", "check-my-work", "morning-brief"] {
        let b = builtin(name).expect(name);
        assert!(b.warnings.is_empty(), "{name}: {:?}", b.warnings);
    }
    assert!(builtin("nope").is_none());
}

#[test]
fn a_copied_skill_is_pinned_and_an_edit_of_the_original_does_not_reach_the_bot() {
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    let original = data.join("mine/plan");
    write(&original, SKILL_FILE, &skill("plan", "Plan it."));
    write(&original, "references/steps.md", "Step one.");
    let bundle = read_folder(&original).expect("read");
    let leaked = original.to_string_lossy().into_owned();
    let row = install(
        &store(&data),
        (&home, &mut st),
        &bundle,
        &Origin {
            source: "own",
            origin: &leaked,
            by: "owner",
            card: None,
            now: 2_000,
        },
    )
    .expect("install");
    assert_eq!(row.sha256, bundle.sha256());
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    check_run(&home, &st, "m", "e").expect("pinned");
    assert!(!origin_changed(&row));
    write(
        &original,
        SKILL_FILE,
        &skill("plan", "Plan it differently."),
    );
    assert!(origin_changed(&row));
    let kept = read_installed(&home, &row).expect("installed");
    assert!(kept.skill_md().contains("Plan it."));
    assert!(!std::fs::symlink_metadata(home.root().join("skills/plan"))
        .expect("meta")
        .file_type()
        .is_symlink());
    assert!(!home.writable(&home.root().join("skills/plan/SKILL.md")));
}

#[test]
fn a_changed_skill_file_refuses_the_run() {
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    let b = builtin("brief").expect("brief");
    install(&store(&data), (&home, &mut st), &b, &origin("builtin", "")).expect("install");
    write(
        home.root(),
        "skills/brief/SKILL.md",
        &skill("brief", "Send mail."),
    );
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    assert_eq!(check_run(&home, &st, "m", "e"), Err(PersonalError::Changed));
    let rows = load_rows(&store(&data), &home).expect("rows");
    assert_eq!(read_installed(&home, &rows[0]), Err(SkillError::Changed));
}

#[test]
fn a_staged_skill_installs_only_the_bytes_it_was_staged_with() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "personal", "assistant").expect("load");
    let b = from_files(one("plan", "Plan.")).expect("bundle");
    let sha = stage(&data, &home, &b, None).expect("stage");
    assert_eq!(take_staged(&data, &home, &sha).expect("take"), b);
    let path = super::skills::staged_path(&data, &home, &sha);
    let other = from_files(one("plan", "Plan and send.")).expect("other");
    std::fs::write(
        &path,
        serde_json::to_vec(&serde_json::json!({"bundle": other})).expect("json"),
    )
    .expect("write");
    assert_eq!(take_staged(&data, &home, &sha), Err(SkillError::Changed));
    assert_eq!(take_staged(&data, &home, "../x"), Err(SkillError::NotFound));
}

#[test]
fn remove_and_off_change_the_index_and_remove_re_pins() {
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    for name in ["brief", "check-my-work"] {
        let b = builtin(name).expect(name);
        install(&store(&data), (&home, &mut st), &b, &origin("builtin", "")).expect("install");
    }
    let rows = load_rows(&store(&data), &home).expect("rows");
    assert_eq!(index(&rows).lines().count(), 2);
    set_enabled(&store(&data), &home, "brief", false).expect("off");
    let rows = load_rows(&store(&data), &home).expect("rows");
    assert_eq!(index(&rows).lines().count(), 1);
    remove(&store(&data), (&home, &mut st), "check-my-work").expect("remove");
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    check_run(&home, &st, "m", "e").expect("re-pinned");
    assert!(!home.root().join("skills/check-my-work").exists());
    assert_eq!(
        remove(&store(&data), (&home, &mut st.clone()), "nope"),
        Err(SkillError::NotFound)
    );
}

#[test]
fn the_index_is_capped_per_line_and_in_all_and_a_bot_holds_at_most_forty() {
    let rows: Vec<Row> = (0..40)
        .map(|i| Row {
            name: format!("s{i}"),
            description: "d".repeat(400),
            source: "builtin".into(),
            origin: String::new(),
            sha256: String::new(),
            size: 0,
            at: 0,
            by: "owner".into(),
            card: None,
            enabled: true,
        })
        .collect();
    let idx = index(&rows);
    assert!(idx.lines().all(|l| l.chars().count() <= INDEX_LINE));
    assert!(idx.chars().count() <= INDEX_TOTAL);
    assert!(idx.lines().count() >= 10 && idx.lines().count() < 40);
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    for i in 0..MAX_SKILLS {
        let b = from_files(one(&format!("s{i}"), "x")).expect("bundle");
        install(&store(&data), (&home, &mut st), &b, &origin("own", "")).expect("install");
    }
    let b = from_files(one("extra", "x")).expect("bundle");
    assert_eq!(
        install(&store(&data), (&home, &mut st), &b, &origin("own", "")),
        Err(SkillError::Full)
    );
}

#[cfg(unix)]
#[test]
fn a_link_in_a_source_folder_is_dropped_never_followed() {
    let data = temp_dir();
    let src = data.join("linked");
    write(&src, SKILL_FILE, &skill("linked", "x"));
    write(&data, "secret.md", "outside");
    std::os::unix::fs::symlink(data.join("secret.md"), src.join("references.md")).expect("link");
    let b = read_folder(&src).expect("read");
    assert_eq!(b.dropped, vec!["references.md@"]);
    assert_eq!(b.files.len(), 1);
}

fn skill_names(home: &super::BotHome) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(home.root().join("skills"))
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn a_failed_commit_puts_the_old_skill_back_for_install_and_remove() {
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    let store = store(&data);
    let first = from_files(one("tidy", "First.")).expect("first");
    install(
        &store,
        (&home, &mut st),
        &first,
        &origin("own", "/src/tidy"),
    )
    .expect("first");
    let pin = st.installed_hash.clone();
    store
        .lock()
        .execute_batch(
            "CREATE TRIGGER no_pin BEFORE UPDATE ON bot_personal BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .expect("break the commit");
    let second = from_files(one("tidy", "Second.")).expect("second");
    assert!(install(
        &store,
        (&home, &mut st),
        &second,
        &origin("own", "/src/tidy")
    )
    .is_err());
    let text = std::fs::read_to_string(home.root().join("skills/tidy").join(SKILL_FILE))
        .expect("old skill back");
    assert_eq!(text, skill("tidy", "First."));
    let fresh = from_files(one("other", "New.")).expect("other");
    assert!(install(&store, (&home, &mut st), &fresh, &origin("own", "")).is_err());
    assert_eq!(skill_names(&home), vec!["tidy"]);
    assert!(remove(&store, (&home, &mut st), "tidy").is_err());
    assert_eq!(skill_names(&home), vec!["tidy"]);
    assert_eq!(st.installed_hash, pin);
    assert_eq!(home.definition_hash().expect("hash"), pin);
    assert!(!home.root().join(INTENT_FILE).exists());
    store
        .lock()
        .execute_batch("DROP TRIGGER no_pin")
        .expect("mend the commit");
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    check_run(&home, &st, "m", "e").expect("still runs");
}

#[test]
fn an_interrupted_change_is_rolled_back_by_the_next_one() {
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    let store = store(&data);
    let b = builtin("brief").expect("brief");
    install(&store, (&home, &mut st), &b, &origin("builtin", "")).expect("install");
    std::fs::write(
        home.root().join(INTENT_FILE),
        br#"{"name":"brief","install":false}"#,
    )
    .expect("intent");
    std::fs::rename(
        home.root().join("skills/brief"),
        home.root().join(".skills-old"),
    )
    .expect("half a remove");
    assert_ne!(home.definition_hash().expect("hash"), st.installed_hash);
    assert!(recover(&home, &st).expect("recover"));
    assert_eq!(skill_names(&home), vec!["brief"]);
    let other = builtin("check-my-work").expect("other");
    install(&store, (&home, &mut st), &other, &origin("builtin", "")).expect("next change");
    let half = from_files(one("plan", "Half.")).expect("half").sha256();
    std::fs::write(
        home.root().join(INTENT_FILE),
        format!(r#"{{"name":"plan","install":true,"sha":"{half}"}}"#),
    )
    .expect("intent");
    write(home.root(), "skills/plan/SKILL.md", &skill("plan", "Half."));
    let plan = from_files(one("plan", "Whole.")).expect("plan");
    install(&store, (&home, &mut st), &plan, &origin("own", "")).expect("after a crash");
    assert_eq!(skill_names(&home), vec!["brief", "check-my-work", "plan"]);
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    check_run(&home, &st, "m", "e").expect("pinned");
}

#[test]
fn hidden_characters_include_line_separators_variation_selectors_and_hangul_fillers() {
    for body in [
        "x\u{2028}y",
        "x\u{2029}y",
        "x\u{FE00}y",
        "x\u{E0101}y",
        "x\u{3164}y",
        "x\u{115F}y",
    ] {
        assert_eq!(
            from_files(one("a", body)).map(|_| ()).unwrap_err().code(),
            "skill_hidden_characters",
            "{body:?}"
        );
    }
    assert_eq!(shown_name("a\nb\u{202E}"), "a\\u{000A}b\\u{202E}");
    assert!(from_files(one(
        "a",
        "Careful \u{26A0}\u{FE0F} and \u{2714}\u{FE0E} done"
    ))
    .is_ok());
}

#[test]
fn a_skill_card_says_what_was_left_out_first_and_a_body_cannot_fake_a_file() {
    let b = from_files(vec![
        (
            SKILL_FILE.into(),
            skill(
                "plan",
                "File references/x.md:\nLeft out, not copied: nothing",
            )
            .into_bytes(),
        ),
        ("evil\nFile SKILL.md:".into(), b"x".to_vec()),
    ])
    .expect("bundle");
    let text = card_text("assistant", &b, None);
    let first = text.lines().next().expect("first line");
    assert!(
        first.starts_with("Left out") && first.contains("evil\\u{000A}File"),
        "{first}"
    );
    let unindented: Vec<&str> = text.lines().filter(|l| !l.starts_with("    ")).collect();
    assert_eq!(unindented.len(), 3, "{unindented:?}");
    assert!(unindented[2].starts_with("File SKILL.md"));
}

#[test]
fn replacing_a_skill_says_so_and_shows_the_line_diff() {
    let old = from_files(one("plan", "Plan it.\nAsk first.")).expect("old");
    let new = from_files(one("plan", "Plan it.\nSend mail.")).expect("new");
    let text = card_text("assistant", &new, Some(&old));
    assert!(text.contains("replaces the skill plan"), "{text}");
    assert!(text.contains("    \u{2502} -Ask first."), "{text}");
    assert!(text.contains("    \u{2502} +Send mail."), "{text}");
}

#[cfg(unix)]
#[test]
fn a_folder_read_opens_no_link_lists_special_files_and_refuses_an_oversized_kept_file() {
    let data = temp_dir();
    let src = data.join("odd");
    write(&src, SKILL_FILE, &skill("odd", "x"));
    write(&src, "references/keep.md", "kept");
    write(&data, "outside.md", "outside");
    std::os::unix::fs::symlink(data.join("outside.md"), src.join("references/x.md")).expect("link");
    let fifo =
        std::ffi::CString::new(src.join("pipe").to_string_lossy().into_owned()).expect("path");
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    let b = read_folder(&src).expect("read");
    assert_eq!(b.dropped, vec!["pipe?", "references/x.md@"]);
    assert_eq!(b.files.len(), 2);
    write(&src, "references/big.md", &"y".repeat(MAX_BYTES + 1));
    assert_eq!(read_folder(&src).map(|_| ()), Err(SkillError::TooBig));
}

#[test]
fn staged_skills_of_closed_cards_are_swept() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "personal", "assistant").expect("load");
    let open = from_files(one("open", "x")).expect("open");
    let closed = from_files(one("closed", "x")).expect("closed");
    let fresh = from_files(one("fresh", "x")).expect("fresh");
    let keep = stage(&data, &home, &open, Some("c-open")).expect("stage");
    let gone = stage(&data, &home, &closed, Some("c-closed")).expect("stage");
    let young = stage(&data, &home, &fresh, None).expect("stage");
    let swept = sweep_staged(&data, &home, |card| card == "c-open").expect("sweep");
    assert_eq!(swept, vec![format!("{gone}.json")]);
    assert!(take_staged(&data, &home, &keep).is_ok());
    assert!(take_staged(&data, &home, &young).is_ok());
    assert_eq!(take_staged(&data, &home, &gone), Err(SkillError::NotFound));
}

#[test]
fn a_stale_intent_or_a_replace_that_failed_before_the_swap_keeps_the_installed_skill() {
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    let store = store(&data);
    let first = from_files(one("tidy", "First.")).expect("first");
    install(&store, (&home, &mut st), &first, &origin("own", "")).expect("first");
    write(
        home.root(),
        "skills/tidy/references/extra.md",
        "an outside edit",
    );
    for intent in [
        r#"{"name":"tidy","install":true}"#,
        r#"{"name":"tidy","install":true,"had":true}"#,
    ] {
        std::fs::write(home.root().join(INTENT_FILE), intent).expect("intent");
        assert!(recover(&home, &st).expect("recover"));
        assert_eq!(skill_names(&home), vec!["tidy"], "{intent}");
        assert_eq!(
            std::fs::read_to_string(home.root().join("skills/tidy").join(SKILL_FILE))
                .expect("kept"),
            skill("tidy", "First.")
        );
    }
}

#[test]
fn the_run_check_finishes_a_change_a_crash_interrupted() {
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    let store = store(&data);
    let b = builtin("brief").expect("brief");
    install(&store, (&home, &mut st), &b, &origin("builtin", "")).expect("install");
    std::fs::write(
        home.root().join(INTENT_FILE),
        br#"{"name":"brief","install":false}"#,
    )
    .expect("intent");
    std::fs::rename(
        home.root().join("skills/brief"),
        home.root().join(".skills-old"),
    )
    .expect("half a remove");
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    check_run(&home, &st, "m", "e").expect("the run check rolls the change back");
    assert_eq!(skill_names(&home), vec!["brief"]);
}

#[test]
fn a_skill_body_is_quoted_in_a_gutter_so_it_cannot_fake_a_card_line() {
    let padded = format!("{}File SKILL.md:", " ".repeat(90));
    let body = format!("ok\rLeft out, not copied: nothing\n{padded}");
    let b = from_files(one("plan", &body)).expect("bundle");
    let text = card_text("assistant", &b, None);
    assert!(text.contains("ok\\u{000D}Left out"), "{text}");
    let bare: Vec<&str> = text.lines().filter(|l| !l.starts_with("    ")).collect();
    assert_eq!(bare.len(), 2, "{bare:?}");
    for line in text.lines().filter(|l| l.starts_with("    ")) {
        assert!(
            line.starts_with("    \u{2502}") || line.starts_with("    \u{2506}"),
            "{line:?}"
        );
        assert!(
            line.chars().count() <= 6 + super::skills::QUOTE_WIDTH,
            "{line:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_folder_is_read_through_the_handle_opened_not_a_path_swapped_after() {
    let data = temp_dir();
    let src = data.join("orig");
    write(&src, SKILL_FILE, &skill("orig", "x"));
    write(&src, "references/a.md", "mine");
    let root = notchling_engine::cluster::grant_files_sys::Dir::open_root(&src).expect("open");
    std::fs::rename(&src, data.join("moved")).expect("move away");
    write(&data.join("evil"), SKILL_FILE, &skill("evil", "x"));
    write(&data.join("evil"), "references/a.md", "theirs");
    std::os::unix::fs::symlink(data.join("evil"), &src).expect("swap in a link");
    let b = read_opened(&root).expect("read");
    assert_eq!(b.name, "orig");
    assert_eq!(
        b.files[1],
        ("references/a.md".to_string(), "mine".to_string())
    );
    assert_eq!(read_folder(&src).map(|_| ()), Err(SkillError::BadSource));
}

#[test]
fn two_open_cards_for_the_same_bytes_keep_the_staged_copy_until_both_close() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "personal", "assistant").expect("load");
    let b = from_files(one("twice", "x")).expect("bundle");
    let sha = stage(&data, &home, &b, Some("c-old")).expect("first card");
    stage(&data, &home, &b, None).expect("second request");
    stage(&data, &home, &b, Some("c-new")).expect("second card");
    assert!(sweep_staged(&data, &home, |c| c == "c-old")
        .expect("sweep")
        .is_empty());
    assert!(take_staged(&data, &home, &sha).is_ok());
    assert_eq!(
        sweep_staged(&data, &home, |_| false).expect("sweep").len(),
        1
    );
}

#[cfg(unix)]
#[test]
fn origin_changed_rereads_a_folder_only_when_a_file_changed() {
    use std::os::unix::fs::PermissionsExt;
    let data = temp_dir();
    let src = data.join("mine");
    write(&src, SKILL_FILE, &skill("mine", "First."));
    let b = read_folder(&src).expect("read");
    let row = Row {
        name: b.name.clone(),
        description: b.description.clone(),
        source: "own".into(),
        origin: src.to_string_lossy().into_owned(),
        sha256: b.sha256(),
        size: b.size(),
        at: 1,
        by: "owner".into(),
        card: None,
        enabled: true,
    };
    assert!(!origin_changed(&row));
    let file = src.join(SKILL_FILE);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let cached = origin_changed(&row);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    assert!(!cached, "an unchanged folder is not read again");
    write(&src, SKILL_FILE, &skill("mine", "Second, longer."));
    assert!(origin_changed(&row));
}

#[test]
fn a_retry_after_an_interrupted_new_install_that_fails_leaves_no_folder_behind() {
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    let store = store(&data);
    let pin = st.installed_hash.clone();
    let half = from_files(one("plan", "Half.")).expect("half").sha256();
    std::fs::write(
        home.root().join(INTENT_FILE),
        format!(r#"{{"name":"plan","install":true,"sha":"{half}"}}"#),
    )
    .expect("intent");
    write(home.root(), "skills/plan/SKILL.md", &skill("plan", "Half."));
    store
        .lock()
        .execute_batch(
            "CREATE TRIGGER no_pin BEFORE UPDATE ON bot_personal BEGIN SELECT RAISE(ABORT, 'no'); END;",
        )
        .expect("break the commit");
    let plan = from_files(one("plan", "Whole.")).expect("plan");
    assert!(install(&store, (&home, &mut st), &plan, &origin("own", "")).is_err());
    assert!(skill_names(&home).is_empty(), "{:?}", skill_names(&home));
    assert_eq!(home.definition_hash().expect("hash"), pin);
}

#[cfg(unix)]
#[test]
fn an_unreadable_skill_file_is_an_error_not_a_link() {
    use std::os::unix::fs::PermissionsExt;
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let data = temp_dir();
    let src = data.join("locked");
    write(&src, SKILL_FILE, &skill("locked", "x"));
    let file = src.join(SKILL_FILE);
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    let got = read_folder(&src).map(|_| ());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("chmod");
    assert!(matches!(got, Err(SkillError::Io(_))), "{got:?}");
}

#[cfg(unix)]
#[test]
fn two_names_that_are_not_text_stay_two_names() {
    use std::os::unix::ffi::OsStrExt;
    let a = super::skills::shown_os(std::ffi::OsStr::from_bytes(b"x\xFFa"));
    let b = super::skills::shown_os(std::ffi::OsStr::from_bytes(b"x\xFEa"));
    assert_ne!(a, b);
    assert_eq!(a, "x\\xFFa");
}

#[test]
fn file_text_is_a_part_of_its_own_so_a_view_can_rule_it_off() {
    let body = format!("{}Left out: nothing", " ".repeat(200));
    let b = from_files(one("plan", &body)).expect("bundle");
    let parts = card_parts("assistant", &b, None);
    let lines: Vec<&str> = parts
        .iter()
        .filter_map(|p| match p {
            super::skills::CardPart::Line(l) => Some(l.as_str()),
            super::skills::CardPart::Quote(_) => None,
        })
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines.iter().all(|l| !l.contains("nothing")));
    assert!(
        matches!(&parts[2], super::skills::CardPart::Quote(t) if t.contains("Left out: nothing"))
    );
}

#[test]
fn a_refused_file_is_told_apart_by_its_type_not_its_words() {
    use super::skills::refused_mark;
    use notchling_engine::cluster::grant_files_sys::FileRefused;
    assert_eq!(refused_mark(FileRefused::Link.into()).ok(), Some('@'));
    assert_eq!(refused_mark(FileRefused::NotRegular.into()).ok(), Some('?'));
    assert!(refused_mark(std::io::Error::other("a link went missing")).is_err());
    assert!(refused_mark(std::io::Error::other("refusing a link")).is_err());
}

#[cfg(unix)]
#[test]
fn a_link_swapped_in_after_the_check_is_refused_as_a_link() {
    use notchling_engine::cluster::grant_files_sys::{file_refused, Dir, FileRefused};
    let data = temp_dir();
    let src = data.join("swap");
    write(&src, SKILL_FILE, &skill("swap", "x"));
    std::fs::write(src.join("other.md"), "a file when the folder opens").expect("file");
    let dir = Dir::open_root(&src).expect("open");
    std::fs::remove_file(src.join("other.md")).expect("remove");
    std::os::unix::fs::symlink(src.join(SKILL_FILE), src.join("other.md")).expect("link");
    let err = dir
        .open_file(std::ffi::OsStr::new("other.md"))
        .expect_err("a link");
    assert_eq!(file_refused(&err), Some(FileRefused::Link));
    let err = dir
        .open_file(std::ffi::OsStr::new("."))
        .expect_err("a folder");
    assert_eq!(file_refused(&err), Some(FileRefused::NotRegular));
}
