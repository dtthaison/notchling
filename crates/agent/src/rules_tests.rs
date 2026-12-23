use super::*;
use crate::permission::{Mode, Permissions, Request, TerminalPrompter, Verdict};
use crate::sandbox_permissions::Access;
use crate::tools::{edit_grant, Class};
use serde_json::{json, Value};
use std::fs;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct Fixture {
    _root: TempDir,
    folder: PathBuf,
    home: PathBuf,
    user: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("repo");
        let home = root.path().join("agent");
        let user = root.path().join("user");
        for dir in [&folder, &home, &user] {
            fs::create_dir(dir).unwrap();
        }
        Self {
            _root: root,
            folder: folder.canonicalize().unwrap(),
            home: home.canonicalize().unwrap(),
            user: user.canonicalize().unwrap(),
        }
    }

    fn rules(&self, allow: &[&str], ask: &[&str], deny: &[&str]) -> Rules {
        let settings = json!({"permissions":{"allow":allow,"ask":ask,"deny":deny}});
        fs::write(self.home.join("settings.json"), settings.to_string()).unwrap();
        self.load()
    }

    fn load(&self) -> Rules {
        Rules::load(
            &self.home,
            &self.folder,
            Some(&self.user),
            &Lists::default(),
        )
        .unwrap()
    }

    fn file(&self) -> PathBuf {
        store::folder_file(&self.home, &self.folder).unwrap()
    }
}

fn short(path: &Path) -> String {
    let written = path.display().to_string();
    match written.strip_prefix(r"\\?\") {
        Some(rest) => rest.to_string(),
        None => written,
    }
}

#[cfg(unix)]
fn link_folder(real: &Path, link: &Path) {
    std::os::unix::fs::symlink(real, link).unwrap();
}

#[cfg(windows)]
fn link_folder(real: &Path, link: &Path) {
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J", &short(link), &short(real)])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&made.stderr).into_owned();
    assert!(made.status.success(), "{said}");
}

fn check<'a>(rules: &'a Rules, tool: &str, input: Value) -> Decision<'a> {
    rules.check(tool, &input, true, &Masker::none()).decision
}

#[test]
fn validates_supported_rule_syntax() {
    for rule in [
        "Bash(git status *)",
        "Bash(cargo test)",
        "Bash(echo (text))",
        "Edit(src/**)",
        "Write(src/*.rs)",
        "Read(~/.ssh/**)",
        "WebFetch(domain:docs.rs)",
        "mcp__github__*",
        "Glob",
    ] {
        assert_eq!(validate(rule), Ok(()), "{rule}");
    }
    for rule in [
        "",
        "Bash(",
        "Bash()",
        "Read(src/[)",
        "WebFetch(docs.rs)",
        "WebFetch(domain:docs.rs/)",
        "Glob*",
        "mcp__github__*(foo)",
    ] {
        assert!(validate(rule).is_err(), "{rule}");
    }
}

#[test]
fn matches_paths_domains_bare_tools_and_mcp_prefixes() {
    let f = Fixture::new();
    let rules = f.rules(
        &[
            "Edit(src/**)",
            "Write(out/*.rs)",
            "WebFetch(domain:docs.rs)",
            "mcp__github__*",
            "Glob",
        ],
        &[],
        &["Read(~/.ssh/**)"],
    );
    for (tool, input) in [
        ("Edit", json!({"file_path": "./src/deep/file"})),
        ("Write", json!({"file_path": "src/deep/file"})),
        ("Write", json!({"file_path": "out/lib.rs"})),
        ("WebFetch", json!({"url": "https://DOCS.RS:443?foo=1"})),
        ("mcp__github__search", json!({})),
        ("Glob", json!({})),
    ] {
        assert_eq!(check(&rules, tool, input), Decision::Allow, "{tool}");
    }
    for (tool, input) in [
        ("Edit", json!({"file_path": "out/lib.rs"})),
        ("Write", json!({"file_path": "out/nested/lib.rs"})),
        ("Write", json!({"file_path": "src/../src2/file"})),
        ("WebFetch", json!({"url": "https://docs.rs.example.org/"})),
        ("WebFetch", json!({"url": "https://docs.rs@example.org/"})),
        ("mcp__githubish__search", json!({})),
    ] {
        assert_eq!(check(&rules, tool, input), Decision::Default, "{tool}");
    }
    let private = f.user.join(".ssh/key");
    assert_eq!(
        check(&rules, "Read", json!({"file_path": private})),
        Decision::Deny("Read(~/.ssh/**)")
    );
}

#[cfg(unix)]
#[test]
fn resolves_existing_links_before_allowing_paths() {
    let f = Fixture::new();
    fs::create_dir(f.folder.join("protected")).unwrap();
    fs::create_dir(f.folder.join("src")).unwrap();
    std::os::unix::fs::symlink(f.folder.join("protected"), f.folder.join("src/link")).unwrap();
    let rules = f.rules(&["Edit(src/**)"], &[], &["Read(protected/**)"]);
    let input = json!({"file_path": "src/link/file"});
    assert_eq!(check(&rules, "Write", input.clone()), Decision::Default);
    assert_eq!(
        check(&rules, "Read", input),
        Decision::Deny("Read(protected/**)")
    );
}

#[test]
fn checks_every_shell_part_and_gives_denies_and_asks_precedence() {
    let rules = Fixture::new().rules(
        &["Bash(git status *)", "Bash(cargo test)", "Glob"],
        &[
            "Bash(cargo test --release)",
            "Bash(git status --short)",
            "Glob",
        ],
        &["Bash(cargo clean)", "Bash(eval *)"],
    );
    for (command, decision) in [
        ("git status && cargo test", Decision::Allow),
        ("git status --branch", Decision::Allow),
        ("git status || cargo fmt", Decision::Default),
        ("git statuses", Decision::Default),
        ("git status --short && cargo test", Decision::Ask),
        (
            "git status --short || cargo clean",
            Decision::Deny("Bash(cargo clean)"),
        ),
        (
            "git status; 'cargo' clean",
            Decision::Deny("Bash(cargo clean)"),
        ),
        ("sh -c 'cargo clean'", Decision::Deny("Bash(cargo clean)")),
        ("git status; eval 'echo hi'", Decision::Deny("Bash(eval *)")),
    ] {
        assert_eq!(
            check(&rules, "Bash", json!({"command": command})),
            decision,
            "{command}"
        );
    }
    assert_eq!(check(&rules, "Glob", json!({})), Decision::Ask);
    let rules = Fixture::new().rules(&["Bash"], &[], &[]);
    for (command, sandboxed) in [("printf hi", false), ("echo $(printf hi)", true)] {
        let check = rules.check(
            "Bash",
            &json!({"command": command}),
            sandboxed,
            &Masker::none(),
        );
        assert_eq!(check.decision, Decision::Ask);
        assert_eq!(check.always, None);
    }
    let check = rules.check(
        "Bash",
        &json!({"command":"printf hi", "unsandboxed":true}),
        true,
        &Masker::none(),
    );
    assert_eq!(check.decision, Decision::Ask);
    assert_eq!(check.always, None);
}

#[derive(Default, Clone)]
struct Output(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn always_saves_terminal_consent_in_the_agent_home() {
    let f = Fixture::new();
    let output = Output::default();
    let terminal = TerminalPrompter::new(Box::new(Cursor::new(b"a\n")), Box::new(output.clone()));
    let mut p = Permissions::new(Mode::Ask, Some(Arc::new(terminal))).with_rules(f.load());
    let mut notes = Vec::new();
    let mut note = |state: &str, by: &str, _reason: Option<&str>| {
        notes.push((state.to_string(), by.to_string()));
    };
    let req = Request {
        class: Class::Edit,
        tool: "Write",
        detail: "src/file.rs",
        grant: edit_grant("Write", "src/file.rs"),
    };
    let input = json!({"file_path":"src/file.rs"});
    for _ in 0..2 {
        assert_eq!(
            p.decide_access(&req, &Access::Standard, &input, &Masker::none(), &mut note),
            Verdict::Run
        );
    }
    assert_eq!(
        notes,
        [
            ("waiting".into(), "terminal".into()),
            ("allow".into(), "terminal".into()),
            ("allow".into(), "rule".into())
        ]
    );
    let shown = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
    assert!(shown.contains("[y]es [s]ession [a]lways [n]o"));
    assert!(shown.contains("a saves Edit(src/**) for this folder"));
    assert_eq!(fs::read_dir(&f.folder).unwrap().count(), 0);
    assert_eq!(
        Settings::read(&f.file()).unwrap().permissions.allow,
        ["Edit(src/**)"]
    );
    let loaded = f.load();
    assert_eq!(
        check(&loaded, "Edit", json!({"file_path":"src/deep/other.rs"})),
        Decision::Allow
    );
    for path in [
        "other/file.rs",
        "src/.env",
        "src/.git/config",
        "src/.hidden/file.rs",
    ] {
        assert_eq!(
            check(&loaded, "Edit", json!({"file_path":path})),
            Decision::Default,
            "{path}"
        );
        let candidate = loaded
            .check("Edit", &json!({"file_path":path}), true, &Masker::none())
            .always;
        assert_eq!(candidate.is_some(), path == "other/file.rs", "{path}");
    }
}

#[test]
fn exact_shell_consent_is_literal_and_specific_to_the_whole_command() {
    let f = Fixture::new();
    let mut rules = f.load();
    let command = r#"printf '%s' '*' && echo a\;b"#;
    let candidate = rules.check("Bash", &json!({"command": command}), true, &Masker::none());
    let rule = candidate.always.unwrap();
    rules.remember(&rule).unwrap();
    rules.remember(&rule).unwrap();
    let loaded = f.load();
    assert_eq!(Settings::read(&f.file()).unwrap().permissions.allow, [rule]);
    assert_eq!(
        check(&loaded, "Bash", json!({"command": command})),
        Decision::Allow
    );
    for other in [
        "printf '%s' 'other' && echo a\\;b",
        "printf '%s' '*'",
        "echo a\\;b",
    ] {
        assert_eq!(
            check(&loaded, "Bash", json!({"command": other})),
            Decision::Default
        );
    }
    assert!(loaded
        .check(
            "Bash",
            &json!({"command": "echo test-secret-placeholder"}),
            true,
            &Masker::of(&["test-secret-placeholder"])
        )
        .always
        .is_none());
}

#[test]
fn folder_rules_follow_the_canonical_folder_and_stay_out_of_repositories() {
    let f = Fixture::new();
    let inner = f.folder.join("src");
    fs::create_dir(&inner).unwrap();
    fs::write(f.folder.join(".git"), "").unwrap();
    let alias = Rules::load(
        &f.home,
        &f.folder.join("src/.."),
        Some(&f.user),
        &Lists::default(),
    )
    .unwrap();
    assert_eq!(alias.sources[1].file, Some(f.file()));
    assert_ne!(store::folder_file(&f.home, &inner), Some(f.file()));
    let in_repo = f.folder.join("agent");
    let mut rules = Rules::load(&in_repo, &inner, Some(&f.user), &Lists::default()).unwrap();
    assert!(rules
        .check("Write", &json!({"file_path":"file"}), true, &Masker::none())
        .always
        .is_none());
    assert!(rules.remember("Edit(**)").is_err());
    assert!(!in_repo.exists());
}

#[cfg(unix)]
#[test]
fn folder_rule_storage_refuses_links_into_the_repository() {
    let f = Fixture::new();
    let file = f.file();
    let dir = file.parent().unwrap();
    std::os::unix::fs::symlink(&f.folder, dir).unwrap();
    assert!(f.load().remember("Edit(src/**)").is_err());
    fs::remove_file(dir).unwrap();
    fs::create_dir(dir).unwrap();
    let mut rules = f.load();
    std::os::unix::fs::symlink(f.folder.join("settings.json"), &file).unwrap();
    assert!(rules.remember("Edit(src/**)").is_err());
    assert_eq!(fs::read_dir(&f.folder).unwrap().count(), 0);
}

#[test]
fn loads_all_sources_and_keeps_unrelated_settings_on_save() {
    let f = Fixture::new();
    let _rules = f.rules(&["Bash"], &[], &["Glob"]);
    fs::create_dir_all(f.file().parent().unwrap()).unwrap();
    fs::write(
        f.file(),
        r#"{"permissions":{"ask":["Bash(cargo test)"],"extra":[1]},"other":true}"#,
    )
    .unwrap();
    let mut flags = Lists::default();
    flags.allow.push("Glob".into());
    flags.deny.push("Bash(cargo clean)".into());
    let mut rules = Rules::load(&f.home, &f.folder, Some(&f.user), &flags).unwrap();
    assert_eq!(
        check(&rules, "Bash", json!({"command":"cargo test"})),
        Decision::Ask
    );
    assert_eq!(
        check(&rules, "Bash", json!({"command":"cargo clean"})),
        Decision::Deny("Bash(cargo clean)")
    );
    assert_eq!(check(&rules, "Glob", json!({})), Decision::Deny("Glob"));
    let mut listed = Vec::new();
    rules.list(true, &mut listed).unwrap();
    let listed: Value = serde_json::from_slice(&listed).unwrap();
    assert!(listed[1].get("extra").is_none());
    rules.remember("Edit(src/**)").unwrap();
    let saved: Value = serde_json::from_slice(&fs::read(f.file()).unwrap()).unwrap();
    assert_eq!(saved["other"], json!(true));
    assert_eq!(saved["permissions"]["extra"], json!([1]));
    assert_eq!(saved["permissions"]["allow"], json!(["Edit(src/**)"]));
}

fn read_denied(f: &Fixture, rule: &str, path: &Path) -> bool {
    f.rules(&[], &[], &[rule])
        .denies_read(path, &Masker::none())
}

#[test]
fn a_deny_rule_written_through_a_link_covers_the_real_file() {
    let f = Fixture::new();
    fs::write(f.folder.join("secret.txt"), "x").unwrap();
    let link = f.user.join("work");
    link_folder(&f.folder, &link);
    let secret = f.folder.join("secret.txt");
    let mut rules = vec![
        format!("Read(/{}/secret.txt)", short(&link)),
        format!("Read(/{}/*.txt)", short(&link)),
        "Read(~/work/secret.txt)".to_string(),
        "Read(~/work)".to_string(),
    ];
    if cfg!(windows) {
        rules.extend([
            format!(r"Read({}\secret.txt)", short(&link)),
            format!(r"Read({}\*.txt)", link.display()),
            r"Read(~\work\secret.txt:key)".to_string(),
            r"Read(~\work\*.txt)".to_string(),
        ]);
    }
    for rule in rules {
        assert!(read_denied(&f, &rule, &secret), "{rule}");
        assert!(!read_denied(&f, &rule, &f.home.join("settings.json")));
    }
}

#[test]
fn a_deny_rule_on_a_folder_covers_what_is_in_it_and_nothing_beside_it() {
    let f = Fixture::new();
    fs::create_dir_all(f.folder.join("secrets/deep")).unwrap();
    for rule in ["Read(secrets)", "Read(secrets/)", "Read(secrets/**)"] {
        assert!(
            read_denied(&f, rule, &f.folder.join("secrets/a.txt")),
            "{rule}"
        );
        assert!(
            read_denied(&f, rule, &f.folder.join("secrets/deep/b.txt")),
            "{rule}"
        );
        assert!(
            !read_denied(&f, rule, &f.folder.join("secrets.txt")),
            "{rule}"
        );
    }
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_deny_rule_covers_every_letter_case_where_the_disk_ignores_it() {
    let f = Fixture::new();
    fs::write(f.folder.join("Secret.txt"), "x").unwrap();
    assert!(read_denied(
        &f,
        "Read(secret.txt)",
        &f.folder.join("Secret.txt")
    ));
}

#[test]
fn an_allow_rule_stays_exact() {
    let f = Fixture::new();
    fs::create_dir_all(f.folder.join("docs")).unwrap();
    fs::write(f.folder.join("docs/a.txt"), "x").unwrap();
    let input = json!({"file_path": f.folder.join("docs/a.txt").display().to_string()});
    let rules = f.rules(&["Read(docs)"], &[], &[]);
    assert!(!matches!(check(&rules, "Read", input), Decision::Allow));
}

#[test]
fn an_import_in_an_instruction_file_follows_read_deny_rules() {
    let f = Fixture::new();
    fs::write(
        f.folder.join("AGENTS.md"),
        "RULES\n@secret.txt\n@open.txt\n",
    )
    .unwrap();
    fs::write(f.folder.join("secret.txt"), "HIDDEN").unwrap();
    fs::write(f.folder.join("open.txt"), "OPEN").unwrap();
    let rules = f.rules(&[], &[], &["Read(secret.txt)"]);
    let found = crate::instructions::load_for(&f.folder, &f.home, true, &|path| {
        rules.denies_read(path, &Masker::none())
    });
    assert!(found.text.contains("RULES") && found.text.contains("OPEN"));
    assert!(!found.text.contains("HIDDEN"), "{}", found.text);
}

#[test]
fn a_deny_rule_on_a_star_covers_one_level_only() {
    let f = Fixture::new();
    for rule in ["Read(*)", "Read(~/*)"] {
        let base = if rule.contains('~') {
            &f.user
        } else {
            &f.folder
        };
        assert!(read_denied(&f, rule, &base.join("a.txt")), "{rule}");
        assert!(!read_denied(&f, rule, &base.join("src/a.txt")), "{rule}");
    }
}

#[test]
fn a_negated_class_still_denies_a_capital_letter() {
    let f = Fixture::new();
    assert!(read_denied(
        &f,
        "Read(logs/[!a-z]*)",
        &f.folder.join("logs/Secret")
    ));
}

#[test]
fn a_rule_beside_the_folder_takes_the_parents_name_as_written() {
    let mut f = Fixture::new();
    let parent = f.user.join("app[1]");
    fs::create_dir_all(parent.join("proj")).unwrap();
    fs::create_dir_all(f.user.join("real")).unwrap();
    link_folder(&f.user.join("real"), &parent.join("shared"));
    f.folder = parent.join("proj");
    let rule = "Read(../shared/secret)";
    assert!(read_denied(&f, rule, &parent.join("shared/secret")));
    assert!(read_denied(&f, rule, &f.user.join("real/secret")));
    assert!(!read_denied(&f, rule, &f.user.join("app1/shared/secret")));
}

#[test]
fn a_rule_meets_an_absolute_path_and_offers_its_folder_only() {
    let f = Fixture::new();
    fs::create_dir_all(f.folder.join("src/deep")).unwrap();
    fs::create_dir_all(f.folder.join("secrets")).unwrap();
    let rules = f.rules(&["Edit(src/**)"], &[], &["Read(secrets/**)"]);
    for folder in [f.folder.display().to_string(), short(&f.folder)] {
        let at = |rest: &str| json!({"file_path": Path::new(&folder).join(rest)});
        assert_eq!(check(&rules, "Edit", at("src/deep/a.rs")), Decision::Allow);
        assert_eq!(check(&rules, "Edit", at("src2/a.rs")), Decision::Default);
        assert_eq!(
            check(&rules, "Read", at("secrets/a.txt")),
            Decision::Deny("Read(secrets/**)")
        );
        let offered = |rest: &str| {
            let input = at(rest);
            f.load().check("Edit", &input, true, &Masker::none()).always
        };
        assert_eq!(offered("lib/a/b.rs").as_deref(), Some("Edit(lib/a/**)"));
        assert_eq!(offered("lib/.git/config"), None);
    }
}
