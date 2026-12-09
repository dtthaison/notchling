use super::check_run;
use super::home_tests::{installed, load, store, temp_dir};
use super::skills::{
    builtin, from_files, index, install, load_rows, origin_changed, read_folder, read_installed,
    remove, rows_path, set_enabled, stage, take_staged, Origin, Row, SkillError, INDEX_LINE,
    INDEX_TOTAL, MAX_SKILLS, SKILL_FILE,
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
    for name in ["brief", "check-my-work"] {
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
        &data,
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
    install(
        &store(&data),
        &data,
        (&home, &mut st),
        &b,
        &origin("builtin", ""),
    )
    .expect("install");
    write(
        home.root(),
        "skills/brief/SKILL.md",
        &skill("brief", "Send mail."),
    );
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    assert_eq!(check_run(&home, &st, "m", "e"), Err(PersonalError::Changed));
    let rows = load_rows(&data, &home).expect("rows");
    assert_eq!(read_installed(&home, &rows[0]), Err(SkillError::Changed));
}

#[cfg(unix)]
#[test]
fn a_failed_save_puts_the_old_skill_folder_and_rows_back() {
    use std::os::unix::fs::PermissionsExt;
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    let store = store(&data);
    let first = from_files(one("tidy", "First.")).expect("first");
    install(
        &store,
        &data,
        (&home, &mut st),
        &first,
        &origin("folder", "/src/tidy"),
    )
    .expect("first install");
    let rows_before = load_rows(&data, &home).expect("rows");
    let hash_before = st.installed_hash.clone();
    let rows_dir = rows_path(&data, &home)
        .parent()
        .expect("rows dir")
        .to_path_buf();
    let set = |mode: u32| {
        std::fs::set_permissions(&rows_dir, std::fs::Permissions::from_mode(mode)).expect("mode")
    };
    set(0o555);
    let probe = rows_dir.join(".probe");
    if std::fs::write(&probe, b"x").is_ok() {
        let _ = std::fs::remove_file(&probe);
        set(0o755);
        return;
    }
    let second = from_files(one("tidy", "Second.")).expect("second");
    let got = install(
        &store,
        &data,
        (&home, &mut st),
        &second,
        &origin("folder", "/src/tidy"),
    );
    set(0o755);
    assert!(got.is_err(), "{got:?}");
    let text = std::fs::read_to_string(home.root().join("skills/tidy").join(SKILL_FILE))
        .expect("old skill back");
    assert_eq!(text, skill("tidy", "First."));
    assert_eq!(load_rows(&data, &home).expect("rows"), rows_before);
    assert_eq!(st.installed_hash, hash_before);
    let leftovers: Vec<String> = std::fs::read_dir(home.root())
        .expect("home")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".skill-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    assert!(check_run(&home, &st, "m", "e").is_ok());
}

#[test]
fn a_staged_skill_installs_only_the_bytes_it_was_staged_with() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "personal", "assistant").expect("load");
    let b = from_files(one("plan", "Plan.")).expect("bundle");
    let sha = stage(&data, &home, &b).expect("stage");
    assert_eq!(take_staged(&data, &home, &sha).expect("take"), b);
    let path = super::skills::staged_path(&data, &home, &sha);
    let other = from_files(one("plan", "Plan and send.")).expect("other");
    std::fs::write(&path, serde_json::to_vec(&other).expect("json")).expect("write");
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
        install(
            &store(&data),
            &data,
            (&home, &mut st),
            &b,
            &origin("builtin", ""),
        )
        .expect("install");
    }
    let rows = load_rows(&data, &home).expect("rows");
    assert_eq!(index(&rows).lines().count(), 2);
    set_enabled(&data, &home, "brief", false).expect("off");
    let rows = load_rows(&data, &home).expect("rows");
    assert_eq!(index(&rows).lines().count(), 1);
    remove(&store(&data), &data, (&home, &mut st), "check-my-work").expect("remove");
    let (home, st) = load(&data, "personal", "assistant").expect("reload");
    check_run(&home, &st, "m", "e").expect("re-pinned");
    assert!(!home.root().join("skills/check-my-work").exists());
    assert_eq!(
        remove(&store(&data), &data, (&home, &mut st.clone()), "nope"),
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
    assert_eq!(MAX_SKILLS, 40);
    let data = temp_dir();
    installed(&data);
    let (home, mut st) = load(&data, "personal", "assistant").expect("load");
    for i in 0..MAX_SKILLS {
        let b = from_files(one(&format!("s{i}"), "x")).expect("bundle");
        install(
            &store(&data),
            &data,
            (&home, &mut st),
            &b,
            &origin("own", ""),
        )
        .expect("install");
    }
    let b = from_files(one("extra", "x")).expect("bundle");
    assert_eq!(
        install(
            &store(&data),
            &data,
            (&home, &mut st),
            &b,
            &origin("own", "")
        ),
        Err(SkillError::Full)
    );
}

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
