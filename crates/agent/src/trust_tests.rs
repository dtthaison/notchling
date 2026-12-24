use crate::instructions;
use crate::mcp::setup::{self, Setup};
use crate::rules::{Lists, Rules};
use crate::secrets::{MapEnv, Masker};
use crate::skills::{discover, Where};
use crate::transcript::{Meta, Writer};
use crate::trust::*;
use notchling_engine::providers::http_stream::ScriptedStream;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct Rig {
    _root: tempfile::TempDir,
    home: PathBuf,
    folder: PathBuf,
    other: PathBuf,
}

impl Rig {
    fn new() -> Rig {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let rig = Rig {
            home: base.join("agent"),
            folder: base.join("repo"),
            other: base.join("other"),
            _root: root,
        };
        for dir in [&rig.home, &rig.folder, &rig.other] {
            fs::create_dir_all(dir).unwrap();
        }
        rig
    }

    fn session(&self, id: &str, cwd: &Path) {
        let meta = Meta {
            id: id.into(),
            cwd: cwd.display().to_string(),
            endpoint: "local".into(),
            host: String::new(),
            api: "openai".into(),
            model: "m".into(),
            mode: "ask".into(),
            network: false,
            sandbox: "none".into(),
            tool_calls: "auto".into(),
            profile: "full".into(),
            parent: None,
            agent: "1".into(),
            instructions: Vec::new(),
        };
        Writer::create(&self.home, meta, 1_000, Masker::none()).unwrap();
    }

    fn project(&self) {
        fs::write(self.folder.join("AGENTS.md"), "PROJECT RULES").unwrap();
        fs::write(
            self.folder.join(".mcp.json"),
            r#"{"mcpServers":{"proj":{"command":"/bin/echo"}}}"#,
        )
        .unwrap();
        for base in [".notchling/skills", ".agents/skills", ".claude/skills"] {
            let dir = self.folder.join(base).join("one");
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("SKILL.md"),
                "---\nname: one\ndescription: d\n---\nSteps.\n",
            )
            .unwrap();
        }
    }
}

#[test]
fn folders_with_sessions_count_as_trusted_until_the_list_is_settled() {
    let rig = Rig::new();
    rig.session("11111111-0000-4000-8000-000000000001", &rig.folder);
    assert!(!file(&rig.home).exists());
    assert!(is_trusted(&rig.home, &rig.folder));
    assert!(!is_trusted(&rig.home, &rig.other));
    settle(&rig.home).unwrap();
    assert!(file(&rig.home).exists());
    assert_eq!(list(&rig.home).unwrap(), [canonical(&rig.folder)]);
    rig.session("11111111-0000-4000-8000-000000000002", &rig.other);
    assert!(!is_trusted(&rig.home, &rig.other));
    assert!(is_trusted(&rig.home, &rig.folder));
}

#[test]
fn a_session_in_the_root_folder_never_makes_it_trusted() {
    let rig = Rig::new();
    rig.session("11111111-0000-4000-8000-000000000004", Path::new("/"));
    rig.session("11111111-0000-4000-8000-000000000005", &rig.folder);
    settle(&rig.home).unwrap();
    assert_eq!(list(&rig.home).unwrap(), [canonical(&rig.folder)]);
}

#[test]
fn an_empty_home_settles_with_no_trusted_folders_so_new_sessions_never_trust() {
    let rig = Rig::new();
    settle(&rig.home).unwrap();
    assert_eq!(list(&rig.home).unwrap(), Vec::<String>::new());
    rig.session("11111111-0000-4000-8000-000000000003", &rig.folder);
    assert!(!is_trusted(&rig.home, &rig.folder));
}

#[test]
fn trusting_a_folder_saves_it_once_in_a_private_file() {
    let rig = Rig::new();
    let first = trust(&rig.home, &rig.folder).unwrap();
    assert_eq!(first.folder, canonical(&rig.folder));
    assert!(!first.already);
    assert!(trust(&rig.home, &rig.folder).unwrap().already);
    assert_eq!(list(&rig.home).unwrap().len(), 1);
    assert!(is_trusted(&rig.home, &rig.folder));
    assert!(!is_trusted(&rig.home, &rig.other));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(file(&rig.home)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn trusting_refuses_a_missing_folder_the_root_and_a_broken_file() {
    let rig = Rig::new();
    assert!(trust(&rig.home, &rig.home.join("nope")).is_err());
    assert!(trust(&rig.home, Path::new("/")).is_err());
    fs::write(file(&rig.home), "not json").unwrap();
    assert!(trust(&rig.home, &rig.folder).is_err());
    assert!(!is_trusted(&rig.home, &rig.folder));
}

#[cfg(unix)]
#[test]
fn a_trust_file_that_is_a_link_is_refused() {
    let rig = Rig::new();
    let target = rig.other.join("elsewhere.json");
    fs::write(&target, r#"{"folders":["/"]}"#).unwrap();
    std::os::unix::fs::symlink(&target, file(&rig.home)).unwrap();
    assert!(!is_trusted(&rig.home, &rig.folder));
    assert!(trust(&rig.home, &rig.folder).is_err());
}

#[test]
fn project_files_are_found_in_the_folder_and_up_to_the_repository_root() {
    let rig = Rig::new();
    assert!(!has_project_files(&rig.folder, &rig.home));
    fs::create_dir(rig.folder.join(".git")).unwrap();
    let deep = rig.folder.join("a/b");
    fs::create_dir_all(&deep).unwrap();
    assert!(!has_project_files(&deep, &rig.home));
    fs::write(rig.folder.join("CLAUDE.md"), "x").unwrap();
    assert!(has_project_files(&deep, &rig.home));
}

#[test]
fn an_untrusted_folder_loads_no_project_instructions_but_keeps_the_home_file() {
    let rig = Rig::new();
    rig.project();
    fs::write(rig.home.join("AGENTS.md"), "HOME RULES").unwrap();
    let trusted = instructions::load_for(&rig.folder, &rig.home, true, &|_| false);
    assert!(trusted.text.contains("PROJECT RULES"));
    assert!(trusted.text.contains("HOME RULES"));
    let untrusted = instructions::load_for(&rig.folder, &rig.home, false, &|_| false);
    assert!(!untrusted.text.contains("PROJECT RULES"));
    assert!(untrusted.text.contains("HOME RULES"));
    assert_eq!(untrusted.files.len(), 1);
}

#[test]
fn an_untrusted_folder_loads_no_project_skills_but_keeps_the_home_ones() {
    let rig = Rig::new();
    rig.project();
    let own = rig.home.join("skills/own");
    fs::create_dir_all(&own).unwrap();
    fs::write(
        own.join("SKILL.md"),
        "---\nname: own\ndescription: d\n---\nSteps.\n",
    )
    .unwrap();
    let tools = ["Read".to_string()];
    let find = |project| {
        discover(
            &Where {
                home: &rig.home,
                folder: &rig.folder,
                user_home: None,
                share: false,
                project,
            },
            &tools,
        )
        .active
        .iter()
        .map(|s| s.name.clone())
        .collect::<Vec<_>>()
    };
    assert_eq!(find(true), ["own", "one"]);
    assert_eq!(find(false), ["own"]);
}

#[test]
fn an_untrusted_folder_loads_no_saved_folder_rules() {
    let rig = Rig::new();
    let saved = rig.home.join("folders").join(format!(
        "{}.json",
        notchling_engine::bridge::net::crypto::sha256_hex(
            rig.folder.as_os_str().as_encoded_bytes()
        )
    ));
    fs::create_dir_all(saved.parent().unwrap()).unwrap();
    fs::write(&saved, r#"{"permissions":{"deny":["Read"]}}"#).unwrap();
    let load = |trusted| {
        Rules::load_for(&rig.home, &rig.folder, None, &Lists::default(), trusted).unwrap()
    };
    let sources = |rules: &Rules| {
        let mut out = Vec::new();
        rules.list(true, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    };
    assert!(sources(&load(true)).contains("Read"));
    assert!(!sources(&load(false)).contains("Read"));
}

#[test]
fn an_untrusted_folder_starts_no_project_mcp_servers() {
    let rig = Rig::new();
    rig.project();
    let rules = Rules::load(&rig.home, &rig.folder, None, &Lists::default()).unwrap();
    let open = |trusted| {
        setup::open(Setup {
            home: &rig.home,
            cwd: &rig.folder,
            trusted,
            add_dirs: &[],
            http: Arc::new(ScriptedStream::new()),
            cancel: Arc::new(AtomicBool::new(false)),
            env: &MapEnv::default(),
            flag: None,
            rules: &rules,
            prompter: None,
            secret_program: None,
            vault: None,
        })
        .notes
    };
    let trusted_notes = open(true);
    assert!(trusted_notes.iter().any(|n| n.contains("proj")));
    assert!(open(false).is_empty());
}

#[test]
fn saved_folder_rules_count_as_project_files() {
    let rig = Rig::new();
    assert!(!has_project_files(&rig.folder, &rig.home));
    let saved = rig.home.join("folders").join(format!(
        "{}.json",
        notchling_engine::bridge::net::crypto::sha256_hex(
            rig.folder.as_os_str().as_encoded_bytes()
        )
    ));
    fs::create_dir_all(saved.parent().unwrap()).unwrap();
    fs::write(&saved, r#"{"permissions":{}}"#).unwrap();
    assert!(!has_project_files(&rig.folder, &rig.home));
    fs::write(&saved, r#"{"permissions":{"allow":["Read"]}}"#).unwrap();
    assert!(has_project_files(&rig.folder, &rig.home));
}
