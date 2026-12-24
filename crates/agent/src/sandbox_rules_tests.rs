use super::*;
use crate::rules::{Lists, Rules};

fn filters(start: &str) -> String {
    shape(start).unwrap().filters
}

#[test]
fn a_plain_folder_or_file_is_a_subpath() {
    assert_eq!(filters("/1/2/**"), r#"(subpath "/1/2")"#);
    assert_eq!(filters("/1/.9"), r#"(subpath "/1/.9")"#);
    assert_eq!(filters(r"/1/\*+9"), r#"(subpath "/1/*+9")"#);
}

#[cfg(target_os = "macos")]
#[test]
fn a_path_with_letters_is_matched_in_any_case() {
    assert_eq!(
        filters("/A/b.1"),
        r##"(subpath "/A/b.1") (regex #"^/[aA]/[bB]\.1(/.*)?$")"##
    );
    assert_eq!(filters("/é/*"), r##"(regex #"^/(é|É)/[^/]*$")"##);
}

#[test]
fn a_glob_is_a_regex_escaped_exactly() {
    for (start, regex) in [
        ("/1/**/*.9", r"^/1/(.*/)?[^/]*\.9(/.*)?$"),
        ("/1/2/*", r"^/1/2/[^/]*$"),
        ("/1/{2,3}/4?", r"^/1/(2|3)/4[^/](/.*)?$"),
        ("/1/[!2]", r"^/1/[^2](/.*)?$"),
        ("/1/[2-4.]", r"^/1/(\.|2|3|4)(/.*)?$"),
        (r"/1/\*+(*)|^$", r"^/1/\*\+\([^/]*\)\|\^\$(/.*)?$"),
    ] {
        assert_eq!(filters(start), format!("(regex #\"{regex}\")"), "{start}");
    }
    let loose = shape("/1/**/2/3").unwrap();
    assert_eq!(loose.loose, Some(PathBuf::from("/1")));
    assert_eq!(loose.parents, [r"^/1/(.*/)?2".trim_start_matches('^')]);
    let near = shape("/1/*/2").unwrap();
    assert_eq!(near.loose, None);
    assert_eq!(near.parents, ["/1/[^/]*"]);
}

#[test]
fn a_path_the_profile_cannot_hold_is_refused() {
    for start in ["/1/a\"b", "/1/a\nb", "/1/{2,}", "/1/[é]"] {
        assert!(shape(start).is_none(), "{start:?}");
    }
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().canonicalize().unwrap().join("work");
    for dir in ["secret", "src", "keys/deep"] {
        std::fs::create_dir_all(folder.join(dir)).unwrap();
    }
    for file in ["secret/x.txt", "keys/deep/a.key", "locked.txt", "src/a.txt"] {
        std::fs::write(folder.join(file), "content\n").unwrap();
    }
    (root, folder)
}

fn rules(folder: &Path, deny: &[&str]) -> Rules {
    let mut flags = Lists::default();
    flags.deny = deny.iter().map(|rule| rule.to_string()).collect();
    Rules::load(&folder.join(".agent"), folder, None, &flags).unwrap()
}

const DENY: &[&str] = &["Read(secret/**)", "Edit(locked.txt)", "Read(**/*.key)"];

#[test]
fn the_profile_denies_reads_writes_and_moves_of_what_the_rules_cover() {
    let (_root, folder) = project();
    let hidden = rules(&folder, DENY).hidden();
    let compiled = compile(&hidden, std::slice::from_ref(&folder));
    assert!(compiled.unexpressed.is_empty());
    let at = folder.display();
    let lines: Vec<&str> = compiled.text.lines().collect();
    for start in [
        format!("(deny file-read* file-write* (subpath \"{at}/secret\")"),
        format!("(deny file-write* (subpath \"{at}/locked.txt\")"),
        "(deny file-read* file-write* (regex #\"^".to_string(),
        format!("(deny file-write-unlink (literal \"{at}\")"),
        format!("(deny file-write-unlink (literal \"{at}/keys\")"),
        format!("(deny file-write-unlink (literal \"{at}/keys/deep\")"),
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(&start)),
            "{start}\n{}",
            compiled.text
        );
    }
}

#[test]
fn a_rule_that_cannot_be_expressed_is_named() {
    let (_root, folder) = project();
    let hidden = rules(&folder, &["Read(a\"b)", "Read(secret/**)"]).hidden();
    let compiled = compile(&hidden, std::slice::from_ref(&folder));
    assert_eq!(compiled.unexpressed, ["Read(a\"b)"]);
    assert!(compiled.text.contains("secret"));
}

#[test]
fn a_refusal_in_the_output_is_traced_to_its_rule() {
    let (_root, folder) = project();
    let hidden = rules(&folder, DENY).hidden();
    for output in [
        "cat: secret/x.txt: Operation not permitted",
        "PermissionError: [Errno 1] Operation not permitted: 'secret/x.txt'",
        "ls: secret: Operation not permitted",
    ] {
        assert_eq!(
            hidden.named_in(&folder, output),
            Some("Read(secret/**)"),
            "{output}"
        );
    }
    for output in [
        "cat: src/a.txt: Operation not permitted",
        "secret/x.txt is here",
    ] {
        assert_eq!(hidden.named_in(&folder, output), None, "{output}");
    }
    assert!(hidden.unreadable(&folder.join("secret/x.txt")));
    assert!(!hidden.unreadable(&folder.join("locked.txt")));
}

#[cfg(target_os = "macos")]
#[test]
fn a_sandboxed_command_cannot_reach_what_a_rule_denies() {
    use crate::permission::Mode;
    use crate::sandbox_paths::{Sandbox, Settings};
    use crate::secrets::MapEnv;
    use crate::tools::{bash::Bash, grep::Grep, Tool, ToolContext};
    use serde_json::json;
    use std::sync::{atomic::AtomicBool, Arc};

    if !crate::sandbox::available() {
        return;
    }
    let (_root, folder) = project();
    let mut sandbox = Sandbox::new(
        &folder,
        &folder.join(".agent"),
        &MapEnv::default(),
        None,
        Settings {
            added: &[],
            mode: Mode::Full,
            network: false,
            disabled: false,
            probe: true,
        },
    )
    .unwrap();
    assert!(sandbox.profile.is_some());
    let mut rules = rules(&folder, DENY);
    sandbox.enforce(&mut rules);
    let mut ctx = ToolContext::new(folder.clone(), Arc::new(AtomicBool::new(false)));
    ctx.set_sandbox(&sandbox, Mode::Full, folder.join("spill"));
    let bash = Bash::with_env(vec![("PATH".into(), "/usr/bin:/bin".into())]);
    let run = |command: &str| bash.run(&json!({"command": command, "timeout": 30_000}), &ctx);

    std::fs::write(folder.join("src/read.sh"), "cat \"$1\"\n").unwrap();
    for command in [
        "sh src/read.sh secret/x.txt",
        "sh src/read.sh SECRET/X.TXT",
        "sh src/read.sh keys/deep/a.key",
        "ln -s ../secret/x.txt src/soft && sh src/read.sh src/soft",
        "ln secret/x.txt src/hard && sh src/read.sh src/hard",
        "cp -c secret/x.txt src/clone && sh src/read.sh src/clone",
        "mv secret pub && sh src/read.sh pub/x.txt",
        "mv keys/deep/a.key src/a2 && sh src/read.sh src/a2",
        "mv keys moved",
        "echo changed > secret/x.txt",
        "echo changed > locked.txt",
        "mv locked.txt free.txt",
        "ln locked.txt src/second && echo changed > src/second",
    ] {
        let output = run(command);
        assert!(output.is_error, "{command}: {}", output.content);
        assert!(
            !output.content.contains("content"),
            "{command}: {}",
            output.content
        );
    }
    let kept = |file: &str| std::fs::read_to_string(folder.join(file)).unwrap();
    assert_eq!(kept("locked.txt"), "content\n");
    assert_eq!(kept("secret/x.txt"), "content\n");

    let refused = run("cat secret/x.txt");
    assert!(
        refused.content.contains(RULE_REFUSED),
        "{}",
        refused.content
    );
    assert!(
        refused.content.contains("Read(secret/**)"),
        "{}",
        refused.content
    );
    assert!(
        !refused.content.contains("Set unsandboxed"),
        "{}",
        refused.content
    );

    let read = run("cat locked.txt");
    assert!(!read.is_error, "{}", read.content);
    let built = run("mkdir out && cp src/a.txt out/b && mv out built && cat built/b");
    assert!(!built.is_error, "{}", built.content);
    assert_eq!(built.content.trim(), "content");

    let found = Grep.run(&json!({"pattern": "content", "path": "."}), &ctx);
    assert!(found.content.contains("src/a.txt"), "{}", found.content);
    assert!(!found.content.contains("x.txt"), "{}", found.content);
    assert!(!found.content.contains("a.key"), "{}", found.content);
}
