use super::*;
use crate::delegate::test_support::scratch;
use std::time::Duration;

const TABLE: &str = "# Feature map\n\nSome words about it.\n\n| Area | Folders and files | Tests | Zone | Parts |\n| --- | --- | --- | --- | --- |\n| Search | `crates/transcript/src/search/` (`rank.rs` matching) | beside | auto | E1 |\n| Chat | `crates/app/src/chat/` | beside | protected | U2 |\n| Delegation | `crates/engine/src/delegate/` | beside | mixed | none |\n";

struct Fixture {
    root: PathBuf,
    folder: PathBuf,
    data: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn fixture() -> Fixture {
    let root = scratch("map");
    let folder = root.join("repo");
    let data = root.join("data");
    put(&folder, "docs/feature-map.md", TABLE);
    put(
        &folder,
        "src/lib.rs",
        "fn retry_count() {}\nfn other() {}\n",
    );
    put(&folder, "AGENTS.md", "Be careful here.\n");
    put(&folder, "Cargo.toml", "");
    Fixture { root, folder, data }
}

fn options(tool: Tool, prompt: &str, folder: &Path) -> Options {
    Options {
        tool,
        prompt: prompt.into(),
        model: None,
        effort: None,
        folder: folder.to_string_lossy().into_owned(),
        out: None,
        write: false,
        map: true,
        session: None,
        timeout: Duration::from_secs(30),
        commands: Vec::new(),
    }
}

fn pid() -> u32 {
    std::process::id()
}

fn areas(rows: &[String]) -> Vec<String> {
    rows.iter()
        .map(|r| {
            r.trim_start_matches("| ")
                .split(" |")
                .next()
                .unwrap()
                .to_string()
        })
        .collect()
}

#[test]
fn a_row_matches_a_word_of_the_brief_in_its_area() {
    let rows = feature_rows(TABLE, "improve the search results", "");
    assert_eq!(areas(&rows), ["Search"]);
    assert!(rows[0].contains("`rank.rs` matching"));
}

#[test]
fn a_row_matches_a_file_name_or_path_in_the_brief() {
    assert_eq!(
        areas(&feature_rows(TABLE, "tweak rank.rs please", "")),
        ["Search"]
    );
    assert_eq!(
        areas(&feature_rows(TABLE, "see crates/app/src/chat/ again", "")),
        ["Chat"]
    );
}

#[test]
fn a_row_matches_the_folder_path() {
    assert_eq!(
        areas(&feature_rows(
            TABLE,
            "something else",
            "crates/app/src/chat"
        )),
        ["Chat"]
    );
    assert_eq!(
        areas(&feature_rows(
            TABLE,
            "something else",
            "crates/engine/src/delegate/deep/er"
        )),
        ["Delegation"]
    );
    assert_eq!(
        areas(&feature_rows(
            TABLE,
            "something else",
            "crates/transcript/src/search/"
        )),
        ["Search"]
    );
}

#[test]
fn rows_that_do_not_match_are_left_out() {
    let rows = feature_rows(TABLE, "improve search and chat", "");
    assert_eq!(areas(&rows), ["Search", "Chat"]);
    assert!(feature_rows(TABLE, "the code and the file with tests", "").is_empty());
    assert!(feature_rows(TABLE, "area folders zone", "").is_empty());
    assert!(feature_rows(TABLE, "improve search", "")
        .iter()
        .all(|r| !r.contains("Delegation")));
}

#[test]
fn only_so_many_rows_are_taken_and_each_is_clipped() {
    let mut table = String::from("| Area | Files |\n| --- | --- |\n");
    for n in 0..20 {
        table.push_str(&format!("| Thing | {n} {} |\n", "x".repeat(900)));
    }
    let rows = feature_rows(&table, "the thing", "");
    assert_eq!(rows.len(), MAX_ROWS);
    assert!(rows.iter().all(|r| r.chars().count() <= ROW_CHARS + 3));
}

#[test]
fn the_text_is_cut_at_a_line_and_at_a_character() {
    assert_eq!(clip_head("aaa\nbbb\nccc", 9), "aaa\nbbb");
    assert_eq!(clip_head("aaa", 9), "aaa");
    assert_eq!(clip_head("aé", 2), "a");
    assert_eq!(clip_tail("aaa\nbbb\nccc", 6), "ccc");
    assert_eq!(clip_tail("aaa", 9), "aaa");
}

#[test]
fn codex_gets_the_rows_and_the_hits_and_the_map_is_saved() {
    let fx = fixture();
    let built = build(
        &options(
            Tool::Codex,
            "Review `retry_count` and improve search",
            &fx.folder,
        ),
        None,
        1234,
    );
    let saved = fx
        .folder
        .join("docs")
        .join("local")
        .join(format!("delegate-map-1234-{}.md", pid()));
    assert_eq!(built.saved.as_deref(), Some(saved.as_path()));
    assert!(built.text.starts_with("\n\n## Task map (Notchling)\n"));
    assert!(built.text.contains("### Feature map rows\n| Search |"));
    assert!(!built.text.contains("| Chat |"));
    assert!(built
        .text
        .contains("### Hits for the names in the brief\n- src/lib.rs:1: fn retry_count() {}"));
    assert!(!built.text.contains("Code around the hits"));
    assert!(!built.text.contains("### Project map"));
    assert!(built.text.ends_with(&format!(
        "Map saved at {}. Add what you learned (files, commands, pitfalls) under a `## Learned` heading at the end of that file.",
        saved.display()
    )));
    assert_eq!(
        std::fs::read_to_string(&saved).unwrap(),
        built.text.trim_start()
    );
}

#[test]
fn agy_also_gets_the_lines_around_the_hits() {
    let fx = fixture();
    let agy = build(
        &options(Tool::Agy, "Review `retry_count`", &fx.folder),
        None,
        1,
    );
    assert!(
        agy.text.contains("### Code around the hits\n"),
        "{}",
        agy.text
    );
    assert!(agy
        .text
        .contains("#### src/lib.rs:1-2\n```\n1: fn retry_count() {}\n2: fn other() {}\n```"));
    for tool in [Tool::Codex, Tool::Claude] {
        let other = build(&options(tool, "Review `retry_count`", &fx.folder), None, 2);
        assert!(!other.text.contains("Code around the hits"), "{tool:?}");
        assert!(other.text.contains("- src/lib.rs:1:"));
    }
}

#[test]
fn a_brief_with_no_names_and_no_rows_still_gets_the_saved_line() {
    let fx = fixture();
    let built = build(&options(Tool::Codex, "do the thing", &fx.folder), None, 5);
    assert!(built.text.starts_with("\n\n## Task map (Notchling)\n"));
    assert!(!built.text.contains("###"));
    assert!(built.text.contains("Map saved at "));
    assert!(built.saved.is_some());
}

#[test]
fn the_project_map_comes_from_the_data_folder_only_when_there_is_one() {
    let fx = fixture();
    let without = build(&options(Tool::Codex, "do the thing", &fx.folder), None, 1);
    assert!(!without.text.contains("### Project map"));
    assert!(!fx.data.exists());

    let with = build(
        &options(Tool::Codex, "do the thing", &fx.folder),
        Some(&fx.data),
        2,
    );
    assert!(with.text.contains("### Project map\n"), "{}", with.text);
    assert!(with.text.contains("Be careful here."));
    assert!(with.text.contains("- `cargo build`"));
    assert!(with.text.contains("- src/"));
    assert!(with.text.find("### Project map") < with.text.find("Map saved at"));
    let file = map_project::path_for(&fx.data, &fx.folder);
    assert!(file.is_file());

    put(&fx.folder, "AGENTS.md", "Changed text.\n");
    let again = build(
        &options(Tool::Codex, "do the thing", &fx.folder),
        Some(&fx.data),
        3,
    );
    assert!(again.text.contains("Be careful here.") && !again.text.contains("Changed text."));
}

#[test]
fn what_one_job_learned_is_in_the_next_jobs_map() {
    let fx = fixture();
    let first = build(
        &options(Tool::Codex, "do the thing", &fx.folder),
        Some(&fx.data),
        100,
    );
    let saved = first.saved.unwrap();
    let mut text = std::fs::read_to_string(&saved).unwrap();
    text.push_str("\n\n## Learned\n- cargo test needs --locked\n- run the guard first\n");
    std::fs::write(&saved, text).unwrap();

    let second = build(
        &options(Tool::Codex, "do the thing", &fx.folder),
        Some(&fx.data),
        200,
    );
    assert!(
        second
            .text
            .contains("#### Learned so far\n- cargo test needs --locked\n- run the guard first"),
        "{}",
        second.text
    );
    let file = std::fs::read_to_string(map_project::path_for(&fx.data, &fx.folder)).unwrap();
    assert!(file.ends_with("\n\n## Learned\n- cargo test needs --locked\n- run the guard first\n"));

    let third = build(
        &options(Tool::Codex, "do the thing", &fx.folder),
        Some(&fx.data),
        300,
    );
    let file_again = std::fs::read_to_string(map_project::path_for(&fx.data, &fx.folder)).unwrap();
    assert_eq!(
        file_again, file,
        "a saved map without a Learned section adds nothing"
    );
    assert!(third.text.contains("- run the guard first"));
}

#[test]
fn the_feature_map_is_found_above_a_subfolder() {
    let fx = fixture();
    let sub = fx.folder.join("crates/engine/src/delegate");
    put(&sub, "x.rs", "fn x() {}\n");
    let built = build(&options(Tool::Codex, "something else", &sub), None, 9);
    assert!(built.text.contains("| Delegation |"), "{}", built.text);
    assert!(!built.text.contains("| Search |"));
    assert!(sub
        .join("docs")
        .join("local")
        .join(format!("delegate-map-9-{}.md", pid()))
        .is_file());
}

#[test]
fn a_folder_with_no_feature_map_has_no_rows() {
    let fx = fixture();
    std::fs::remove_file(fx.folder.join("docs/feature-map.md")).unwrap();
    let built = build(&options(Tool::Codex, "improve search", &fx.folder), None, 1);
    assert!(!built.text.contains("Feature map rows"));
}

#[test]
fn the_whole_text_is_capped_and_still_ends_with_the_saved_line() {
    let fx = fixture();
    let body = format!("{HEAD}{}", "a line of text\n".repeat(30_000));
    let built = finish(&body, &fx.folder, 7);
    assert!(built.text.len() <= MAX_TOTAL, "{}", built.text.len());
    assert!(built.text.len() > MAX_TOTAL - 400);
    assert!(built.text.ends_with("at the end of that file."));
    let file = std::fs::read_to_string(built.saved.unwrap()).unwrap();
    assert_eq!(file, built.text.trim_start());
}

#[test]
fn a_map_that_cannot_be_saved_leaves_out_the_saved_line() {
    let fx = fixture();
    std::fs::remove_dir_all(fx.folder.join("docs")).unwrap();
    put(&fx.folder, "docs", "a file where the folder should be");
    let built = build(
        &options(Tool::Codex, "Review `retry_count`", &fx.folder),
        None,
        1,
    );
    assert_eq!(built.saved, None);
    assert!(!built.text.contains("Map saved at"));
    assert!(built.text.contains("- src/lib.rs:1:"));
}

#[test]
fn two_maps_in_the_same_second_get_their_own_files() {
    let fx = fixture();
    let first = build(&options(Tool::Codex, "do the thing", &fx.folder), None, 5);
    let second = build(&options(Tool::Codex, "do the thing", &fx.folder), None, 5);
    let (a, b) = (first.saved.unwrap(), second.saved.unwrap());
    assert_ne!(a, b);
    assert!(a.ends_with(format!("delegate-map-5-{}.md", pid())));
    assert!(b.ends_with(format!("delegate-map-5-{}-2.md", pid())));
    assert!(second.text.contains(&b.display().to_string()));
}

#[test]
fn only_a_few_names_are_tried() {
    let fx = fixture();
    let dir = fx.folder.join("docs").join("local");
    std::fs::create_dir_all(&dir).unwrap();
    for attempt in 1..=MAX_NAME_TRIES {
        let name = if attempt == 1 {
            format!("delegate-map-8-{}.md", pid())
        } else {
            format!("delegate-map-8-{}-{attempt}.md", pid())
        };
        std::fs::write(dir.join(name), "taken").unwrap();
    }
    let built = build(&options(Tool::Codex, "do the thing", &fx.folder), None, 8);
    assert_eq!(built.saved, None);
    assert!(!built.text.contains("Map saved at"));
}

#[cfg(unix)]
#[test]
fn a_symlink_at_the_map_name_is_not_written_through() {
    let fx = fixture();
    let victim = fx.root.join("victim.txt");
    std::fs::write(&victim, "keep me").unwrap();
    let dir = fx.folder.join("docs").join("local");
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&victim, dir.join(format!("delegate-map-6-{}.md", pid()))).unwrap();
    let built = build(&options(Tool::Codex, "do the thing", &fx.folder), None, 6);
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
    assert!(built
        .saved
        .unwrap()
        .ends_with(format!("delegate-map-6-{}-2.md", pid())));
}

#[cfg(unix)]
#[test]
fn a_feature_map_that_is_a_symlink_is_not_read() {
    let fx = fixture();
    let outside = fx.root.join("outside.md");
    std::fs::write(&outside, TABLE).unwrap();
    let link = fx.folder.join("docs/feature-map.md");
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let built = build(&options(Tool::Codex, "improve search", &fx.folder), None, 1);
    assert!(!built.text.contains("Feature map rows"));
}

#[test]
fn an_open_code_fence_is_closed_after_the_text_is_cut() {
    let fx = fixture();
    let body = format!("{HEAD}```\n{}", "a line of text\n".repeat(30_000));
    let built = finish(&body, &fx.folder, 11);
    assert!(built.text.len() <= MAX_TOTAL, "{}", built.text.len());
    assert!(
        built.text.contains("\n```\n\nMap saved at "),
        "{}",
        &built.text[built.text.len() - 300..]
    );
    assert_eq!(fence_lines(&built.text) % 2, 0);
    assert_eq!(
        std::fs::read_to_string(built.saved.unwrap()).unwrap(),
        built.text.trim_start()
    );
}

#[test]
fn a_closed_fence_is_left_alone_and_an_open_one_is_closed() {
    assert_eq!(closed("a\n```\nb\n```"), "a\n```\nb\n```");
    assert_eq!(closed("a\n```\nb"), "a\n```\nb\n```");
    assert_eq!(closed("plain"), "plain");
}

#[test]
fn the_code_around_the_hits_gets_only_the_room_the_other_sections_leave() {
    assert_eq!(inline_room(0, 50), INLINE_BUDGET);
    let tight = inline_room(MAX_TOTAL - 1000, 50);
    assert!(tight < 1000 && tight > 0, "{tight}");
    assert_eq!(inline_room(MAX_TOTAL, 50), 0);
}

#[test]
fn an_agy_map_stays_inside_the_cap_with_a_full_project_and_many_rows() {
    let fx = fixture();
    let mut table = String::from("| Area | Files |\n| --- | --- |\n");
    for n in 0..20 {
        table.push_str(&format!("| Thing | {n} {} |\n", "x".repeat(900)));
    }
    put(&fx.folder, "docs/feature-map.md", &table);
    let big: String = (0..2000)
        .map(|n| format!("fn retry_count_{n}() {{ {} }}\n", "y".repeat(200)))
        .collect();
    put(&fx.folder, "src/big.rs", &big);
    put(
        &fx.folder,
        "AGENTS.md",
        &"an overview line of text\n".repeat(80),
    );
    let names: Vec<String> = (0..12).map(|n| format!("`retry_count_{n}`")).collect();
    let prompt = format!("the thing {}", names.join(" "));
    let built = build(&options(Tool::Agy, &prompt, &fx.folder), Some(&fx.data), 3);
    assert!(built.text.len() <= MAX_TOTAL, "{}", built.text.len());
    assert!(built.text.contains("### Code around the hits"));
    assert!(built.text.ends_with("at the end of that file."));
}

#[test]
fn the_sections_are_left_out_when_empty() {
    assert_eq!(compose("", &[], "", ""), HEAD);
    let text = compose(
        "### Project map\n",
        &["| A | b |".to_string()],
        "- x:1: y",
        "",
    );
    assert_eq!(
        text,
        format!("{HEAD}### Project map\n\n### Feature map rows\n| A | b |\n\n### Hits for the names in the brief\n- x:1: y\n\n")
    );
}
