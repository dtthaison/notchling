use super::*;
use crate::delegate::test_support::scratch;

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn lines(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_project_file_is_named_by_the_folder() {
    let data = Path::new("/data");
    let a = path_for(data, Path::new("/work/one"));
    let b = path_for(data, Path::new("/work/two"));
    assert_eq!(a, path_for(data, Path::new("/work/one")));
    assert_ne!(a, b);
    assert_eq!(a.parent().unwrap(), Path::new("/data/delegate/maps"));
    let stem = a.file_stem().unwrap().to_str().unwrap();
    assert_eq!(stem.len(), 16);
    assert!(stem.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(a.extension().unwrap(), "md");
}

#[test]
fn build_commands_come_from_the_build_files() {
    let root = scratch("project-commands");
    for file in [
        "Cargo.toml",
        "go.mod",
        "pyproject.toml",
        "Makefile",
        "pubspec.yaml",
    ] {
        put(&root, file, "");
    }
    put(
        &root,
        "package.json",
        r#"{"scripts":{"build":"x","lint":"y","test":"z"}}"#,
    );
    assert_eq!(
        commands(&root),
        lines(&[
            "cargo build",
            "cargo test",
            "npm run build",
            "npm run test",
            "go build ./...",
            "go test ./...",
            "python -m pytest",
            "make",
            "flutter test",
        ])
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_package_without_build_or_test_scripts_gives_none_and_setup_py_means_pytest() {
    let root = scratch("project-npm");
    put(&root, "package.json", r#"{"scripts":{"lint":"y"}}"#);
    assert!(commands(&root).is_empty());
    put(&root, "setup.py", "");
    assert_eq!(commands(&root), lines(&["python -m pytest"]));
    put(&root, "package.json", "not json");
    assert_eq!(commands(&root), lines(&["python -m pytest"]));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_layout_lists_the_top_level_sorted_and_capped() {
    let root = scratch("project-layout");
    put(&root, "src/a.rs", "");
    put(&root, "docs/a.md", "");
    put(&root, "target/x", "");
    put(&root, ".git/config", "");
    put(&root, "README.md", "");
    assert_eq!(layout(&root), lines(&["README.md", "docs/", "src/"]));
    for n in 0..80 {
        put(&root, &format!("f{n:02}.txt"), "");
    }
    assert_eq!(layout(&root).len(), LAYOUT_ENTRIES);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_first_map_has_the_overview_the_commands_and_the_layout() {
    let root = scratch("project-initial");
    let agents: String = (1..=80).map(|n| format!("agents line {n}\n")).collect();
    put(&root, "AGENTS.md", &agents);
    put(&root, "README.md", "readme text\n");
    put(&root, "Cargo.toml", "");
    put(&root, "crates/a.rs", "");
    let text = initial(&root);
    assert!(text.contains("#### Overview (AGENTS.md)"), "{text}");
    assert!(text.contains("agents line 60\n") && !text.contains("agents line 61"));
    assert!(!text.contains("readme text"));
    assert!(text.contains("- `cargo build`\n- `cargo test`\n"));
    assert!(text.contains("- crates/\n"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_readme_stands_in_when_there_is_no_agents_file() {
    let root = scratch("project-readme");
    put(&root, "README.md", "readme text\n");
    assert!(initial(&root).contains("#### Overview (README.md)\n\nreadme text\n"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_map_is_built_once_and_reused() {
    let root = scratch("project-once");
    let (data, folder) = (root.join("data"), root.join("work"));
    put(&folder, "AGENTS.md", "first text\n");
    let first = refresh(&data, &folder);
    assert!(first.contains("first text"));
    assert!(path_for(&data, &folder).is_file());
    put(&folder, "AGENTS.md", "second text\n");
    let again = refresh(&data, &folder);
    assert_eq!(again, first);
    assert!(!again.contains("second text"));
    let _ = std::fs::remove_dir_all(&root);
}

fn stamp(path: &Path, secs_from_now: i64) {
    let now = SystemTime::now();
    let at = if secs_from_now >= 0 {
        now + std::time::Duration::from_secs(secs_from_now as u64)
    } else {
        now - std::time::Duration::from_secs(secs_from_now.unsigned_abs())
    };
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

fn put_map(folder: &Path, name: &str, text: &str, secs_from_now: i64) -> PathBuf {
    put(folder, &format!("docs/local/{name}"), text);
    let path = folder.join("docs").join("local").join(name);
    stamp(&path, secs_from_now);
    path
}

#[test]
fn what_every_recent_map_learned_reaches_the_project_map() {
    let root = scratch("project-learned");
    let (data, folder) = (root.join("data"), root.join("work"));
    put(&folder, "README.md", "readme\n");
    put_map(
        &folder,
        "delegate-map-100-1.md",
        "map\n\n## Learned\n- old note\n",
        -20,
    );
    put_map(
        &folder,
        "delegate-map-200-1.md",
        "map\nMap saved at x. Add what you learned under a `## Learned` heading.\n\n## Learned\n- first note\n- second note\n",
        -10,
    );
    let text = refresh(&data, &folder);
    assert!(
        text.ends_with("\n\n## Learned\n- old note\n- first note\n- second note\n"),
        "{text}"
    );
    assert!(!text.contains("Map saved at"));

    put_map(
        &folder,
        "delegate-map-300-1.md",
        "map\n## Learned\n- second note\n- third note\n",
        60,
    );
    let text = refresh(&data, &folder);
    assert!(
        text.ends_with("\n\n## Learned\n- old note\n- first note\n- second note\n- third note\n"),
        "{text}"
    );
    assert_eq!(refresh(&data, &folder), text);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn only_the_newest_eight_maps_are_read() {
    let root = scratch("project-eight");
    let (data, folder) = (root.join("data"), root.join("work"));
    put(&folder, "README.md", "readme\n");
    for n in 0..10i64 {
        put_map(
            &folder,
            &format!("delegate-map-{n}-1.md"),
            &format!("map\n## Learned\n- note {n}\n"),
            n - 100,
        );
    }
    let found = learned_maps(&folder, None);
    assert_eq!(found.len(), MAX_LEARNED_MAPS);
    assert!(found[0].ends_with("delegate-map-2-1.md"));
    assert!(found[7].ends_with("delegate-map-9-1.md"));
    let text = refresh(&data, &folder);
    assert!(text.contains("- note 2\n") && text.contains("- note 9\n"));
    assert!(!text.contains("- note 1\n") && !text.contains("- note 0\n"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_map_older_than_the_project_file_is_not_read_again() {
    let root = scratch("project-since");
    let (data, folder) = (root.join("data"), root.join("work"));
    put(&folder, "README.md", "readme\n");
    refresh(&data, &folder);
    let project = path_for(&data, &folder);
    stamp(&project, -50);
    put_map(
        &folder,
        "delegate-map-1-1.md",
        "map\n## Learned\n- stale note\n",
        -500,
    );
    put_map(
        &folder,
        "delegate-map-2-1.md",
        "map\n## Learned\n- fresh note\n",
        100,
    );
    let text = refresh(&data, &folder);
    assert!(text.contains("- fresh note\n"), "{text}");
    assert!(!text.contains("stale note"), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn only_regular_map_files_are_read() {
    let root = scratch("project-regular");
    let (data, folder) = (root.join("data"), root.join("work"));
    put(&folder, "README.md", "readme\n");
    put(
        &folder,
        "docs/local/delegate-map-7-1.md/inner.md",
        "## Learned\n- from a folder\n",
    );
    put(&root, "outside.md", "map\n## Learned\n- from a link\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        root.join("outside.md"),
        folder
            .join("docs")
            .join("local")
            .join("delegate-map-8-1.md"),
    )
    .unwrap();
    put_map(
        &folder,
        "delegate-map-9-1.md",
        "map\n## Learned\n- real note\n",
        -5,
    );
    let found = learned_maps(&folder, None);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with("delegate-map-9-1.md"));
    let text = refresh(&data, &folder);
    assert!(text.contains("- real note\n"));
    assert!(!text.contains("from a folder") && !text.contains("from a link"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn map_names_give_their_seconds() {
    assert_eq!(map_secs("delegate-map-1234.md"), Some(1234));
    assert_eq!(map_secs("delegate-map-1234-77.md"), Some(1234));
    assert_eq!(map_secs("delegate-map-1234-77-2.md"), Some(1234));
    assert_eq!(map_secs("delegate-map-bad.md"), None);
    assert_eq!(map_secs("notes.md"), None);
}

#[test]
fn a_learned_heading_inside_a_code_fence_is_not_the_section() {
    let text = "base\n```\n## Learned\n- inside\n## Other\n```\nafter\n\n## Learned\n- real\n";
    let (base, learned) = split_learned(text);
    assert_eq!(
        base,
        "base\n```\n## Learned\n- inside\n## Other\n```\nafter\n"
    );
    assert_eq!(learned, lines(&["- real"]));
}

#[test]
fn an_open_fence_in_the_base_is_closed_before_the_learned_section() {
    let out = render("base\n```\ncode", &lines(&["- a"]));
    assert_eq!(out, "base\n```\ncode\n```\n\n## Learned\n- a\n");
    let (base, learned) = split_learned(&out);
    assert_eq!(learned, lines(&["- a"]));
    assert_eq!(base, "base\n```\ncode\n```\n");
}

#[test]
fn a_map_file_without_learned_adds_nothing() {
    let root = scratch("project-nolearned");
    let (data, folder) = (root.join("data"), root.join("work"));
    put(&folder, "README.md", "readme\n");
    put(&folder, "docs/local/delegate-map-5.md", "just a map\n");
    put(
        &folder,
        "docs/local/delegate-map-bad.md",
        "## Learned\n- x\n",
    );
    assert!(!refresh(&data, &folder).contains("## Learned"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn only_the_last_sixty_learned_lines_are_kept() {
    let old: Vec<String> = (0..50).map(|n| format!("old {n}")).collect();
    let fresh: Vec<String> = (0..30).map(|n| format!("new {n}")).collect();
    let merged = merge(old, fresh);
    assert_eq!(merged.len(), KEEP_LEARNED);
    assert_eq!(merged[0], "old 20");
    assert_eq!(merged[59], "new 29");
    assert_eq!(
        merge(lines(&["a", "b"]), lines(&["b", "c", "a"])),
        lines(&["a", "b", "c"])
    );
}

#[test]
fn learned_splits_off_and_renders_back_the_same() {
    let text = "base\n\n## Learned\n- a\n\n- b\n## Other\nmore\n";
    let (base, learned) = split_learned(text);
    assert_eq!(base, "base\n\n## Other\nmore");
    assert_eq!(learned, lines(&["- a", "- b"]));
    let out = render(&base, &learned);
    assert_eq!(out, "base\n\n## Other\nmore\n\n## Learned\n- a\n- b\n");
    let (again, same) = split_learned(&out);
    assert_eq!(render(&again, &same), out);
    assert_eq!(render("base", &[]), "base\n");
}

#[test]
fn the_learned_heading_is_demoted_in_the_text_a_job_receives() {
    let out = demote("### Project map\n\n## Learned\n- a\n");
    assert_eq!(out, "### Project map\n\n#### Learned so far\n- a");
    assert!(split_learned(&out).1.is_empty());
}

#[test]
fn a_long_map_is_cut_to_fit_and_keeps_the_end_of_what_was_learned() {
    let base: String = (0..400).map(|n| format!("base line {n}\n")).collect();
    let learned: String = (0..400).map(|n| format!("- learned {n}\n")).collect();
    let text = format!("{base}\n## Learned\n{learned}");
    let fitted = fit(&text, 6 * 1024);
    assert!(fitted.len() <= 6 * 1024, "{}", fitted.len());
    assert!(fitted.contains("base line 0\n"));
    assert!(fitted.contains("\n## Learned\n"));
    assert!(fitted.ends_with("- learned 399"));
    assert_eq!(fit("short\n", 100), "short");
}

#[test]
fn an_inline_triple_backtick_span_is_not_a_fence() {
    assert!(crate::delegate::map::is_fence("```sh"));
    assert!(crate::delegate::map::is_fence("  ```"));
    assert!(!crate::delegate::map::is_fence(
        "```cargo test``` runs the suite"
    ));
    let (base, learned) = split_learned("```cargo test``` runs\n\n## Learned\n- real note\n");
    assert!(base.contains("runs"));
    assert_eq!(learned, lines(&["- real note"]));
}

#[test]
fn fence_lines_in_the_learned_notes_are_dropped() {
    let (_, learned) = split_learned("base\n\n## Learned\n- a\n```sh\nbar\n```\n");
    assert_eq!(learned, lines(&["- a", "bar"]));
}

#[test]
fn a_fit_text_closes_the_base_fence_before_the_learned_section() {
    let mut text = String::from("```\n");
    text.push_str(&"code line\n".repeat(1_000));
    text.push_str("```\n\n## Learned\n- keep\n");
    let out = fit(&text, 600);
    assert!(out.len() <= 700, "{}", out.len());
    let (base, learned) = split_learned(&out);
    assert_eq!(learned, lines(&["- keep"]));
    assert_eq!(
        base.lines()
            .filter(|l| crate::delegate::map::is_fence(l))
            .count()
            % 2,
        0
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_at_the_project_file_is_not_written_through() {
    let data = scratch("project-symlink-data");
    let folder = scratch("project-symlink-folder");
    let target = data.join("victim.txt");
    std::fs::write(&target, "keep").unwrap();
    let path = path_for(&data, &folder);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    refresh(&data, &folder);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
}
