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

#[test]
fn what_the_newest_map_learned_reaches_the_project_map() {
    let root = scratch("project-learned");
    let (data, folder) = (root.join("data"), root.join("work"));
    put(&folder, "README.md", "readme\n");
    put(
        &folder,
        "docs/local/delegate-map-100.md",
        "map\n\n## Learned\n- old note\n",
    );
    put(
        &folder,
        "docs/local/delegate-map-200.md",
        "map\nMap saved at x. Add what you learned under a `## Learned` heading.\n\n## Learned\n- first note\n- second note\n",
    );
    let text = refresh(&data, &folder);
    assert!(
        text.ends_with("\n\n## Learned\n- first note\n- second note\n"),
        "{text}"
    );
    assert!(!text.contains("old note") && !text.contains("Map saved at"));

    put(
        &folder,
        "docs/local/delegate-map-300.md",
        "map\n## Learned\n- second note\n- third note\n",
    );
    let text = refresh(&data, &folder);
    assert!(
        text.ends_with("\n\n## Learned\n- first note\n- second note\n- third note\n"),
        "{text}"
    );
    assert_eq!(refresh(&data, &folder), text);
    let _ = std::fs::remove_dir_all(&root);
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
