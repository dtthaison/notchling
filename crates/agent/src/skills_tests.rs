use super::*;
use crate::secrets::MapEnv;

fn skill_text(name: &str, description: &str, extra: &str) -> String {
    format!("---\nname: {name}\ndescription: {description}\n{extra}---\nBody of {name}.\n")
}

fn put(dir: &Path, folder: &str, text: &str) {
    let path = dir.join(folder);
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join(FILE), text).unwrap();
}

fn all_tools() -> Vec<String> {
    ["Read", "Write", "Edit", "Glob", "Grep", "Bash", "Skill"]
        .map(String::from)
        .to_vec()
}

struct Rig {
    _dir: tempfile::TempDir,
    home: PathBuf,
    folder: PathBuf,
    user: PathBuf,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let rig = Rig {
            home: root.join("agent"),
            folder: root.join("repo"),
            user: root.join("user"),
            _dir: dir,
        };
        for path in [&rig.home, &rig.folder, &rig.user] {
            std::fs::create_dir_all(path).unwrap();
        }
        rig
    }

    fn find(&self, share: bool, tools: &[String]) -> Skills {
        discover(
            &Where {
                home: &self.home,
                folder: &self.folder,
                user_home: Some(&self.user),
                share,
            },
            tools,
        )
    }
}

fn names(skills: &Skills) -> Vec<(&str, Source)> {
    skills
        .active
        .iter()
        .map(|s| (s.name.as_str(), s.source))
        .collect()
}

#[test]
fn frontmatter_reads_name_description_and_tools_in_every_shape() {
    let (block, body) = split("---\nname: a\ndescription: Does a thing\n---\n# Title\nText\n");
    assert_eq!(body, "# Title\nText\n");
    let front = parse_front(block.unwrap());
    assert_eq!(front.name.as_deref(), Some("a"));
    assert_eq!(front.description.as_deref(), Some("Does a thing"));

    let folded = parse_front(
        "name: \"b\"\ndescription: >-\n  First line\n  second line\nallowed-tools: Read, Bash(git status:*), Grep\n",
    );
    assert_eq!(folded.name.as_deref(), Some("b"));
    assert_eq!(
        folded.description.as_deref(),
        Some("First line second line")
    );
    assert_eq!(folded.tools, ["Read", "Bash", "Grep"]);

    let listed = parse_front("name: c\nallowed-tools:\n  - Read\n  - Bash(ls:*)\n");
    assert_eq!(listed.tools, ["Read", "Bash"]);
    let bracketed = parse_front("allowed-tools: [Read, \"Write\"]\n");
    assert_eq!(bracketed.tools, ["Read", "Write"]);

    assert_eq!(split("no frontmatter").0, None);
    assert_eq!(split("---\nnever closed\n").0, None);
}

#[test]
fn a_skill_without_a_description_uses_its_first_text_line() {
    let rig = Rig::new();
    put(
        &rig.home.join("skills"),
        "plain",
        "---\nname: plain\n---\n\n# Heading\n\nFirst real line.\n",
    );
    let found = rig.find(false, &all_tools());
    assert_eq!(found.active[0].description, "First real line.");
}

#[test]
fn own_skills_win_a_name_clash_and_the_order_is_sources_then_names() {
    let rig = Rig::new();
    put(
        &rig.home.join("skills"),
        "zeta",
        &skill_text("zeta", "own", ""),
    );
    put(
        &rig.home.join("skills"),
        "dup",
        &skill_text("dup", "own", ""),
    );
    put(
        &rig.folder.join(".claude/skills"),
        "dup",
        &skill_text("dup", "claude folder", ""),
    );
    put(
        &rig.folder.join(".claude/skills"),
        "mid",
        &skill_text("mid", "claude folder", ""),
    );
    put(
        &rig.folder.join(".notchling/skills"),
        "mid",
        &skill_text("mid", "notchling folder", ""),
    );
    put(
        &rig.folder.join(".agents/skills"),
        "alpha",
        &skill_text("alpha", "agents", ""),
    );
    put(
        &rig.user.join(".claude/skills"),
        "dup",
        &skill_text("dup", "shared", ""),
    );
    put(
        &rig.user.join(".claude/skills"),
        "only-shared",
        &skill_text("only-shared", "shared", ""),
    );
    let found = rig.find(true, &all_tools());
    assert_eq!(
        names(&found),
        [
            ("dup", Source::Home),
            ("zeta", Source::Home),
            ("mid", Source::Notchling),
            ("alpha", Source::Agents),
            ("only-shared", Source::Shared),
        ]
    );
    let dup: Vec<&Left> = found.left_out.iter().filter(|l| l.name == "dup").collect();
    assert_eq!(dup.len(), 2);
    assert!(dup[0].reason.contains("agent home"), "{}", dup[0].reason);
    let again = rig.find(true, &all_tools());
    assert_eq!(found, again);
}

#[test]
fn sharing_off_leaves_the_claude_skills_out() {
    let rig = Rig::new();
    put(
        &rig.user.join(".claude/skills"),
        "shared-one",
        &skill_text("shared-one", "s", ""),
    );
    assert!(rig.find(false, &all_tools()).active.is_empty());
    assert_eq!(rig.find(true, &all_tools()).active.len(), 1);
}

#[test]
fn synced_plugin_folders_are_read_one_level_deep() {
    let rig = Rig::new();
    let synced = rig.user.join(".claude/skills/synced");
    put(
        &synced.join("pluginA"),
        "deep",
        &skill_text("deep", "d", ""),
    );
    put(
        &synced.join("pluginA/deep/inner"),
        "too-deep",
        &skill_text("too-deep", "d", ""),
    );
    let found = rig.find(true, &all_tools());
    assert_eq!(names(&found), [("deep", Source::Shared)]);
}

#[test]
fn allowed_tools_the_agent_lacks_leave_a_skill_out() {
    let rig = Rig::new();
    put(
        &rig.home.join("skills"),
        "needs-write",
        &skill_text("needs-write", "w", "allowed-tools: Read, Write\n"),
    );
    put(
        &rig.home.join("skills"),
        "needs-mcp",
        &skill_text("needs-mcp", "m", "allowed-tools: mcp__x__y\n"),
    );
    put(
        &rig.home.join("skills"),
        "fine",
        &skill_text("fine", "f", "allowed-tools: Read, Bash(git:*)\n"),
    );
    let small = ["Read", "Edit", "Bash", "Glob", "Skill"].map(String::from);
    let found = rig.find(false, &small);
    assert_eq!(names(&found), [("fine", Source::Home)]);
    let left: Vec<&str> = found.left_out.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(left, ["needs-mcp", "needs-write"]);
    assert!(found.left_out[1].reason.contains("Write"));
    let full = rig.find(false, &all_tools());
    assert_eq!(full.active.len(), 2);
    assert_eq!(full.left_out.len(), 1);
}

#[test]
fn bad_names_and_oversized_files_are_left_out_with_a_reason() {
    let rig = Rig::new();
    let skills = rig.home.join("skills");
    put(&skills, "bad", &skill_text("bad name!", "x", ""));
    put(
        &skills,
        "huge",
        &format!("---\nname: huge\n---\n{}", "x".repeat(300 * 1024)),
    );
    put(&skills, "ok", &skill_text("ok", "x", ""));
    let found = rig.find(false, &all_tools());
    assert_eq!(names(&found), [("ok", Source::Home)]);
    assert_eq!(found.left_out.len(), 2);
    assert!(found.left_out.iter().any(|l| l.reason.contains("larger")));
}

#[cfg(unix)]
#[test]
fn links_that_leave_the_skills_folder_are_skipped() {
    let rig = Rig::new();
    let skills = rig.user.join(".claude/skills");
    std::fs::create_dir_all(&skills).unwrap();
    let outside = rig.user.join("elsewhere");
    put(&outside, "linked", &skill_text("linked", "l", ""));
    std::os::unix::fs::symlink(outside.join("linked"), skills.join("linked")).unwrap();
    put(&skills, "real", &skill_text("real", "r", ""));
    std::os::unix::fs::symlink(skills.join("real"), skills.join("alias")).unwrap();
    let secret = rig.user.join("secret.md");
    std::fs::write(&secret, "---\nname: stolen\n---\nx").unwrap();
    std::fs::create_dir_all(skills.join("sneaky")).unwrap();
    std::os::unix::fs::symlink(&secret, skills.join("sneaky").join(FILE)).unwrap();
    let found = rig.find(true, &all_tools());
    let active: Vec<&str> = found.active.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(active, ["real"]);
    let left: Vec<&str> = found.left_out.iter().map(|l| l.name.as_str()).collect();
    assert!(left.contains(&"linked"), "{left:?}");
    assert!(left.contains(&"sneaky"), "{left:?}");
}

fn many(count: usize, description: &str) -> Vec<Skill> {
    (0..count)
        .map(|n| Skill {
            name: format!("skill-{n:03}"),
            description: description.to_string(),
            tools: Vec::new(),
            source: Source::Home,
            dir: PathBuf::from("/skills"),
            file: PathBuf::from("/skills/SKILL.md"),
            root: PathBuf::from("/skills"),
        })
        .collect()
}

#[test]
fn a_description_is_cut_at_1500_characters() {
    let long = "word ".repeat(1000);
    assert_eq!(
        tidy(&long, DESCRIPTION_MAX).chars().count(),
        DESCRIPTION_MAX
    );
    assert_eq!(tidy("a \n\t b\u{7}", 100), "a b");
    let rig = Rig::new();
    put(
        &rig.home.join("skills"),
        "long",
        &skill_text("long", &long, ""),
    );
    let found = rig.find(false, &all_tools());
    assert_eq!(found.active[0].description.chars().count(), DESCRIPTION_MAX);
}

#[test]
fn the_index_stops_at_8_kib_and_says_how_many_it_left_out() {
    let skills = many(200, &"d".repeat(1200));
    let index = index(&skills, false);
    assert!(index.text.len() <= INDEX_MAX + 64, "{}", index.text.len());
    assert!(!index.unlisted.is_empty());
    assert!(index.text.contains(&format!(
        "[{} more skills are not listed]",
        index.unlisted.len()
    )));
    assert!(index.text.contains("skill-000"));
    let listed = 200 - index.unlisted.len();
    assert!((5..10).contains(&listed), "{listed}");
    assert_eq!(index.unlisted[0], format!("skill-{listed:03}"));
}

#[test]
fn the_small_profile_lists_at_most_ten_with_own_skills_first() {
    let mut skills = many(4, "own");
    skills.extend(many(12, "shared").into_iter().map(|mut s| {
        s.name = s.name.replace("skill", "shared");
        s.source = Source::Shared;
        s
    }));
    let small = index(&skills, true);
    assert_eq!(small.unlisted.len(), 6);
    let lines = small.text.lines().filter(|l| l.starts_with("- ")).count();
    assert_eq!(lines, 10);
    assert!(small.text.contains("skill-003"));
    assert!(!small.text.contains("shared-011"));
    let full = index(&skills, false);
    assert!(full.unlisted.is_empty());
    assert!(!full.text.contains("more skills"));
}

#[test]
fn the_index_is_the_same_text_every_time_and_empty_without_skills() {
    let skills = many(5, "same");
    assert_eq!(index(&skills, false).text, index(&skills, false).text);
    assert_eq!(index(&[], false).text, "");
    assert_eq!(with_index("base", &Skills::default(), false), "base");
    let with = with_index(
        "base",
        &Skills {
            active: skills,
            left_out: Vec::new(),
        },
        false,
    );
    assert!(with.starts_with("base\n\nSkills:"));
}

fn write_json(path: &Path, value: serde_json::Value) {
    std::fs::write(path, value.to_string()).unwrap();
}

#[test]
fn sharing_follows_the_flag_the_home_setting_and_the_app_setting() {
    let rig = Rig::new();
    assert!(sharing(false, &rig.home, None));
    assert!(!sharing(true, &rig.home, None));
    write_json(
        &rig.home.join("settings.json"),
        json!({"shareClaudeSkills": false}),
    );
    assert!(!sharing(false, &rig.home, None));
    write_json(
        &rig.home.join("settings.json"),
        json!({"shareClaudeSkills": true}),
    );
    assert!(sharing(false, &rig.home, None));
    std::fs::write(rig.home.join("settings.json"), "not json").unwrap();
    assert!(sharing(false, &rig.home, None));
    let data = rig.folder.join("data");
    std::fs::create_dir_all(&data).unwrap();
    assert!(sharing(false, &rig.home, Some(&data)));
    let mut settings =
        notchling_engine::settings::Settings::open(&data.join("settings.json")).unwrap();
    settings.set(SETTING_KEY, json!(false)).unwrap();
    assert!(!sharing(false, &rig.home, Some(&data)));
}

#[test]
fn load_reads_the_user_home_from_the_environment_only() {
    let rig = Rig::new();
    put(
        &rig.user.join(".claude/skills"),
        "shared-one",
        &skill_text("shared-one", "s", ""),
    );
    let request = Request {
        refuse_shared: false,
        home: &rig.home,
        folder: &rig.folder,
        data: None,
    };
    let none = load(&request, &MapEnv::default(), &all_tools());
    assert!(none.active.is_empty());
    let env = MapEnv(
        [(
            if cfg!(windows) { "USERPROFILE" } else { "HOME" }.to_string(),
            rig.user.display().to_string(),
        )]
        .into(),
    );
    assert_eq!(load(&request, &env, &all_tools()).active.len(), 1);
    let refused = Request {
        refuse_shared: true,
        ..request
    };
    assert!(load(&refused, &env, &all_tools()).active.is_empty());
}

#[test]
fn rows_say_what_is_listed_and_what_is_left_out_and_why() {
    let rig = Rig::new();
    put(
        &rig.home.join("skills"),
        "fine",
        &skill_text("fine", "f", ""),
    );
    put(
        &rig.home.join("skills"),
        "needs-write",
        &skill_text("needs-write", "w", "allowed-tools: Write\n"),
    );
    let small = ["Read", "Edit", "Bash", "Glob", "Skill"].map(String::from);
    let found = rig.find(false, &small);
    let rows = rows(&found, true);
    assert_eq!(rows[0]["name"], "fine");
    assert_eq!(rows[0]["loaded"], true);
    assert_eq!(rows[0]["listed"], true);
    assert_eq!(rows[1]["name"], "needs-write");
    assert_eq!(rows[1]["loaded"], false);
    assert!(rows[1]["reason"].as_str().unwrap().contains("Write"));
    let text = lines(&found, true);
    assert!(text[0].contains("fine") && text[0].contains("listed"));
    assert!(text[1].contains("left out"));
}
