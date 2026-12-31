use super::*;
use crate::checks::repro_box::{ended_at_start, refusal_text, sandbox_refused};
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;

fn run_in(dir: &Path, argv: &[&str], env: &dyn Fn(&str) -> Option<String>) -> StepResult {
    let mut s = set(&[("run", argv, Some(120))], 120, false);
    s.name = "repro".into();
    let limit = Duration::from_secs(120);
    run_step(&s, 0, &plan(dir, true), &[], limit, env)
}

fn with_toolchain(name: &str) -> Option<String> {
    let home = std::env::var("HOME").ok()?;
    let cargo = Path::new(&home).join(".cargo/bin/cargo");
    let there = cargo.is_file() && Path::new(&home).join(".rustup/toolchains").is_dir();
    (name == "HOME" && there).then_some(home)
}

#[test]
fn a_system_program_and_a_shell_start_in_a_reproductions_sandbox() {
    if !sandbox_available() {
        return;
    }
    let dir = temp("repro-starts");
    let still = run_in(&dir, &["/usr/bin/true"], &path_only);
    assert_eq!(still.exit, Some(0), "{still:?}");
    let said = run_in(&dir, &["/bin/sh", "-c", "echo ok"], &path_only);
    assert_eq!(said.exit, Some(0), "{said:?}");
    assert_eq!(said.output.trim(), "ok");
}

#[test]
fn a_tiny_crate_is_built_and_its_test_runs_in_a_reproductions_sandbox() {
    if !sandbox_available() || with_toolchain("HOME").is_none() {
        return;
    }
    let dir = temp("repro-crate");
    let project = dir.join("project");
    for (file, text) in [
        (
            "Cargo.toml",
            "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "Cargo.lock",
            "version = 3\n\n[[package]]\nname = \"tiny\"\nversion = \"0.1.0\"\n",
        ),
        ("src/lib.rs", "pub fn two() -> u8 {\n    2\n}\n"),
        (
            "rust-toolchain.toml",
            include_str!("../../../../rust-toolchain.toml"),
        ),
        (
            "tests/repro_issue_1.rs",
            "#[test]\nfn repro_issue_1() {\n    assert_eq!(tiny::two(), 3);\n}\n",
        ),
    ] {
        let at = project.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    let test = "repro_issue_1";
    let argv = [
        "cargo",
        "test",
        "--offline",
        "--locked",
        "--test",
        test,
        "--",
        "--exact",
        test,
    ];
    let ran = run_in(&dir, &argv, &with_toolchain);
    assert_eq!(ran.exit, Some(101), "{ran:?}");
    assert!(
        ran.output
            .contains("test result: FAILED. 0 passed; 1 failed"),
        "{}",
        ran.output
    );
}

fn refused(ran: &StepResult) -> bool {
    ran.exit == Some(1) && ran.output.contains("Operation not permitted")
}

#[test]
fn a_reproduction_reads_the_root_folders_list_and_nothing_beside_its_own_folders() {
    if !sandbox_available() {
        return;
    }
    let (dir, elsewhere) = (real(&temp("repro-shut")), real(&temp("repro-elsewhere")));
    let own = dir.join("project").join("own.txt");
    let beside = dir.join("beside.txt");
    let other = elsewhere.join("other.txt");
    for at in [&own, &beside, &other] {
        std::fs::write(at, "words of a file").unwrap();
    }
    let look = |program: &str, at: &Path| {
        let at = at.display().to_string();
        run_in(&dir, &[program, &at], &path_only)
    };
    assert_eq!(look("/bin/cat", &own).output, "words of a file");
    let root = look("/bin/ls", Path::new("/"));
    assert!(root.output.lines().any(|name| name == "Users"), "{root:?}");
    let users = Path::new("/Users");
    let mut files = vec![beside, other, PathBuf::from("/private/etc/hosts")];
    files.extend(Some(users.join(".localized")).filter(|at| at.is_file()));
    for at in &files {
        assert!(std::fs::read(at).is_ok(), "{}", at.display());
        let ran = look("/bin/cat", at);
        assert!(refused(&ran), "{}: {ran:?}", at.display());
    }
    for at in [users, &dir, &elsewhere, Path::new("/private/etc")] {
        let ran = look("/bin/ls", at);
        assert!(refused(&ran), "{}: {ran:?}", at.display());
    }
}

#[test]
fn a_reproduction_sees_that_rustups_folder_is_there_and_reads_only_the_toolchains() {
    if !sandbox_available() {
        return;
    }
    let dir = real(&temp("repro-rustup"));
    let home = dir.join("home");
    std::fs::create_dir_all(home.join(".rustup/update-hashes")).unwrap();
    let text = home.display().to_string();
    let env = |name: &str| (name == "HOME").then(|| text.clone());
    for (file, open) in [
        (".rustup/settings.toml", true),
        (".rustup/toolchains/one/lib.txt", true),
        (".rustup/update-hashes/one", false),
        (".rustup/other.txt", false),
        (".cargo/credentials.toml", false),
        ("own.txt", false),
    ] {
        let at = home.join(file);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, "words of a file").unwrap();
        let ran = run_in(&dir, &["/bin/cat", &at.display().to_string()], &env);
        assert_eq!(ran.exit == Some(0), open, "{file}: {ran:?}");
        assert_eq!(refused(&ran), !open, "{file}: {ran:?}");
    }
    for folder in [".rustup", ".rustup/update-hashes"] {
        let folder = home.join(folder).display().to_string();
        let there = run_in(&dir, &["/bin/test", "-d", &folder], &env);
        assert_eq!(there.exit, Some(0), "{there:?}");
        let listed = run_in(&dir, &["/bin/ls", &folder], &env);
        assert!(refused(&listed), "{listed:?}");
    }
}

#[test]
fn a_reproductions_rules_open_no_service_no_network_and_no_folder_of_people() {
    let dir = temp("repro-rules");
    for name in ["repro", REPRO_FETCH] {
        let mut s = set(&[], 10, false);
        s.name = name.into();
        let cmd = command(&s, &["cargo".into()], &plan(&dir, true), &[], &path_only);
        let mut args = cmd.get_args().filter_map(|a| a.to_str());
        let rules = args.find(|a| a.contains("(version 1)")).unwrap();
        assert!(rules.contains("(deny default)") && rules.contains("(deny network*)"));
        assert_eq!(rules.matches("(literal \"/\")").count(), 1);
        assert!(rules.contains("(allow file-read-data (literal \"/\"))"));
        for never in [
            "(allow default)",
            "(allow network",
            "mach-lookup",
            "(subpath \"/\")",
            "\"/Users",
            "\"/private/var/folders",
            "\"/private/tmp",
        ] {
            assert!(!rules.contains(never), "{name}: {never}");
        }
    }
}

#[test]
fn a_program_ended_before_it_said_a_word_was_refused_by_the_sandbox() {
    let aborted = ExitStatus::from_raw(libc::SIGABRT);
    assert!(ended_at_start(&aborted, ""));
    assert!(ended_at_start(&aborted, "\n"));
    assert!(!ended_at_start(&aborted, "running 1 test"));
    assert!(!ended_at_start(&ExitStatus::from_raw(libc::SIGKILL), ""));
    assert!(!ended_at_start(&ExitStatus::from_raw(101 << 8), ""));
    if !sandbox_available() {
        return;
    }
    let dir = temp("repro-aborted");
    let abort = ["/usr/bin/perl", "-MPOSIX", "-e", "POSIX::abort()"];
    let ran = run_in(&dir, &abort, &path_only);
    assert!(sandbox_refused(&ran), "{ran:?}");
    assert_eq!((ran.verdict, ran.exit), (Verdict::Error, None));
    assert_eq!(ran.output, refusal_text());
    let failed = run_in(&dir, &["/usr/bin/false"], &path_only);
    assert_eq!((failed.verdict, failed.exit), (Verdict::Fail, Some(1)));
    assert!(!sandbox_refused(&failed));
}
