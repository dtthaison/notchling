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
    let found = |start: &str| shape(start).unwrap().loose;
    let head = || PathBuf::from("/1");
    let any = Loose {
        head: head(),
        depth: None,
    };
    let two = Loose {
        head: head(),
        depth: Some(2),
    };
    assert_eq!(found("/1/**/2/3"), Some(any));
    assert_eq!(found("/1/*/2"), Some(two));
    assert_eq!(found("/1/2/*"), None);
}

#[test]
fn a_path_the_profile_cannot_hold_is_refused() {
    for start in [
        "/1/a\"b",
        "/1/a\nb",
        "/1/{2,}",
        "/1/[é]",
        "/1/{**,2}",
        "/1/{**/2,3}",
        "/1/{2/3,4}",
    ] {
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

fn put(folder: &Path, file: &str, text: &str) {
    let path = folder.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn rules(folder: &Path, deny: &[&str]) -> Rules {
    let mut flags = Lists::default();
    flags.deny = deny.iter().map(|rule| rule.to_string()).collect();
    Rules::load(&folder.join(".agent"), folder, None, &flags).unwrap()
}

fn compiled(folder: &Path, deny: &[&str]) -> Compiled {
    let hidden = rules(folder, deny).hidden();
    compile(&hidden, &[folder.to_path_buf()], &AtomicBool::new(false))
}

const DENY: &[&str] = &["Read(secret/**)", "Edit(locked.txt)", "Read(**/*.key)"];

fn in_profile(filters: &str, path: &str) -> bool {
    let quoted = |mark: &str| {
        let (_, rest) = filters.split_once(mark)?;
        rest.split_once("\")").map(|(found, _)| found)
    };
    let below = quoted("(subpath \"")
        .is_some_and(|head| path == head || path.starts_with(&format!("{head}/")));
    let matched = quoted("(regex #\"").is_some_and(|text| {
        regex::bytes::RegexBuilder::new(text)
            .unicode(false)
            .build()
            .unwrap()
            .is_match(path.as_bytes())
    });
    below || matched
}

#[test]
fn a_glob_in_the_profile_matches_what_its_rule_matches() {
    let specs = [
        "secret/**",
        "secret",
        "**",
        "*",
        "*.key",
        "**/*.key",
        "**/*.{pem,key}",
        "{**/*.pem,**/*.key}",
        "{a/b,c}",
        "a{**,x}",
        "{secret,keys}/**",
        "*/.env",
        "**/.env",
        "**/secret/**",
        "a/**",
        "a/**/c.key",
        "a/*",
        "a*/b",
        "a/***/b",
        "a**b",
        "a{*,?}",
        "x{1,{2,3}}",
        "?.key",
        "a[12]",
        "a[!1]",
        "a[!1]/b",
        "a[^1]b",
        "a/[!b]/c",
        "a[!1]*",
        "[a-c]*",
        "[!a-z]*",
        "[]a]",
        "[-a]x",
        "a[.]env",
        "a[/]b",
        r"\*+",
        "a,b",
        "x(1)|y",
    ];
    let paths = [
        "server.key",
        "a/server.key",
        "a/b/c.key",
        "deep/er/server.key",
        "Server.KEY",
        "x.pem",
        "a/x.pem",
        "secret",
        "secret/x",
        "secret/a/b",
        "Secret/x",
        "a/secret/x",
        "keys/a.key",
        ".env",
        "a/.env",
        "a/b/.env",
        "a.env",
        "a/b.env",
        "a",
        "ab",
        "ac",
        "a1",
        "a2",
        "a3",
        "a1/b",
        "a2/b",
        "ax",
        "a/b",
        "a/c",
        "a/b/c",
        "a/x/c",
        "a/B/c",
        "Report.txt",
        "a/x/y/b",
        "aXb",
        "x1",
        "x2",
        "x3",
        "x23",
        "ax/b",
        "a/x/b",
        "]",
        "-x",
        "c",
        "c/d",
        "*+",
        "a,b",
        "x(1)|y",
        "é.key",
        "a/é.key",
        "a.key",
    ];
    let (_root, folder) = project();
    let mut refused = Vec::new();
    let mut wrong = Vec::new();
    for spec in specs {
        let hidden = rules(&folder, &[&format!("Read({spec})")]).hidden();
        let rule = &hidden.0[0];
        let Some(filters) = rule
            .starts
            .iter()
            .map(|start| shape(start).map(|shape| shape.filters))
            .collect::<Option<Vec<_>>>()
        else {
            refused.push(spec);
            continue;
        };
        for path in paths {
            let full = folder.join(path);
            let full = full.to_str().unwrap();
            let itself = filters
                .iter()
                .any(|filters| filters.starts_with(&format!("(subpath \"{full}\")")));
            let walled = filters.iter().any(|filters| in_profile(filters, full));
            if !itself && walled != rule.covers(Path::new(full)) {
                wrong.push((spec, path, walled));
            }
        }
    }
    assert!(wrong.is_empty(), "rule, path, in the profile: {wrong:?}");
    assert_eq!(refused, ["{**/*.pem,**/*.key}", "{a/b,c}", "a{**,x}"]);
}

#[test]
fn the_profile_denies_reads_writes_and_moves_of_what_the_rules_cover() {
    let (_root, folder) = project();
    let compiled = compiled(&folder, DENY);
    assert!(compiled.unexpressed.is_empty());
    assert_eq!(compiled.short, None);
    let at = folder.display();
    let lines: Vec<&str> = compiled.text.lines().collect();
    for start in [
        format!("(deny file-read-xattr file-write* file-clone (subpath \"{at}/secret\")"),
        format!("(deny file-read-data (require-all (require-not (vnode-type DIRECTORY)) (require-any (subpath \"{at}/secret\")"),
        format!("(deny file-write* (subpath \"{at}/locked.txt\")"),
        "(deny file-read-xattr file-write* file-clone (regex #\"^".to_string(),
        "(deny file-clone (vnode-type DIRECTORY))".to_string(),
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
    let compiled = compiled(&folder, &["Read(a\"b)", "Read(secret/**)"]);
    assert_eq!(compiled.unexpressed, ["Read(a\"b)"]);
    assert!(compiled.text.contains("secret"));
}

#[test]
fn a_glob_with_accented_letters_is_not_taken_as_enforced() {
    let (_root, folder) = project();
    let compiled = compiled(&folder, &["Read(**/Löhne/**)", "Read(Löhne/**)"]);
    assert_eq!(compiled.unexpressed, ["Read(**/Löhne/**)"]);
}

#[test]
fn a_scan_that_takes_too_long_or_a_profile_too_big_leaves_the_rules_unenforced() {
    let (_root, folder) = project();
    let hidden = rules(&folder, &["Read(**/*.key)", "Read(secret/**)"]).hidden();
    let writable = std::slice::from_ref(&folder);
    let run = AtomicBool::new(false);
    let late = compile_within(&hidden, writable, &run, Duration::ZERO, TEXT_MOST);
    let stopped = compile(&hidden, writable, &AtomicBool::new(true));
    for found in [late, stopped] {
        assert_eq!(found.short, Some(Short::Scan));
        assert_eq!(found.unexpressed, ["Read(**/*.key)"]);
    }
    let big = compile_within(&hidden, writable, &run, WALK_LONGEST, 10);
    assert_eq!(big.short, Some(Short::Size));
    assert_eq!(big.unexpressed, ["Read(**/*.key)", "Read(secret/**)"]);
    assert!(big.text.is_empty());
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

#[test]
fn a_refused_file_that_cannot_be_traced_is_flagged_and_a_refused_connection_is_not() {
    let (_root, folder) = project();
    let hidden = rules(&folder, DENY).hidden();
    let flagged = |hidden: &Hidden, output: &str| {
        hidden
            .note(&folder, "make", output, false)
            .contains(RULE_REFUSED)
    };
    for output in [
        "Operation not permitted (os error 1)",
        "cat: nowhere/x: Operation not permitted",
        "cat: nowhere/socket/listen.rs: Operation not permitted",
        "PermissionError: [Errno 1] Operation not permitted",
        "thread 'tests::connect_reads_the_key' panicked: Operation not permitted",
        "test socket_reads_the_key ... FAILED: Operation not permitted",
        "/bin/sh: nowhere/x: Operation not permitted",
        "/usr/bin/python3: can't open file 'nowhere/x': [Errno 1] Operation not permitted",
        "npm error code EPERM",
    ] {
        assert!(flagged(&hidden, output), "{output}");
        assert!(!flagged(&Hidden::default(), output), "{output}");
    }
    for output in [
        "Error: listen EPERM: operation not permitted 127.0.0.1:3000",
        "curl: (7) Failed to connect to 1.1.1.1 port 80: Operation not permitted",
        "    sock.connect(address)\n    ~~~~\nPermissionError: [Errno 1] Operation not permitted",
        "Sandbox: curl(1) deny(1) network-outbound",
        "a test said to deny it",
    ] {
        assert!(!flagged(&hidden, output), "{output}");
    }
}

#[test]
fn a_refused_path_that_no_rule_covers_is_not_flagged() {
    let (_root, folder) = project();
    let hidden = rules(&folder, DENY).hidden();
    let flagged = |output: &str| {
        hidden
            .note(&folder, "make", output, false)
            .contains(RULE_REFUSED)
    };
    for output in [
        "npm error code EPERM\nnpm error [Error: EPERM: operation not permitted, open '/Users/nobody/.npm/a b']",
        "npm error [Error: EPERM: operation not permitted, rename '/Users/nobody/a' -> '/Users/nobody/b']",
        "cp: /usr/local/made-up: Operation not permitted",
        "/bin/sh: /Users/nobody/made-up: Operation not permitted",
        "dd: failed to open '/Users/nobody/made-up': Operation not permitted",
        "PermissionError: [Errno 1] Operation not permitted: '/Users/nobody/made-up'",
        "error: could not lock config file /Users/nobody/made-up: Operation not permitted",
        "Sandbox: tool(1) deny(1) file-write-create /Users/nobody/made-up",
    ] {
        assert!(!flagged(output), "{output}");
    }
}

#[test]
fn text_that_only_talks_of_refusals_flags_nothing_and_a_huge_line_is_read_in_part() {
    let (_root, folder) = project();
    let hidden = rules(&folder, &["Read(secret/**)"]).hidden();
    let log = "+    assert!(text.contains(\"Operation not permitted\"));\n";
    let note = hidden.rule_note(&folder, "git log -p", log);
    assert!(!note.contains(RULE_REFUSED), "{note}");
    assert!(!refusal("function usePermission(filePermissions) {"));
    assert!(refusal("npm ERR! code EPERM"));
    let far = format!("EPERM {}secret/x.txt", "a ".repeat(WORDS_MOST));
    assert_eq!(hidden.named_in(&folder, &far), None);
    let near = "EPERM: operation not permitted, open 'secret/x.txt'";
    assert_eq!(hidden.named_in(&folder, near), Some("Read(secret/**)"));
}

#[test]
fn a_git_step_that_fails_on_a_denied_file_is_not_told_to_go_on() {
    let (_root, folder) = project();
    put(&folder, ".env", "content\n");
    let hidden = rules(&folder, &["Read(.env)"]).hidden();
    let output = "error: open(\".env\"): Operation not permitted\nfatal: adding files failed";
    for command in ["git add .", "git add -A && git commit -m one"] {
        assert!(!hidden.only_walks(&folder, command), "{command}");
        let note = hidden.note(&folder, command, output, false);
        assert!(note.contains(RULE_REFUSED), "{command}: {note}");
        assert!(!note.contains("left out"), "{command}: {note}");
    }
}

#[test]
fn a_command_that_only_walks_the_tree_is_told_from_one_that_aims_at_a_file() {
    let (_root, folder) = project();
    let hidden = rules(&folder, DENY).hidden();
    for command in ["rg x .", "ls -la", "find .", "grep -r content ."] {
        assert!(hidden.only_walks(&folder, command), "{command}");
    }
    for command in [
        "cat secret/x.txt",
        "grep -r content secret",
        "make",
        "sh src/a.txt",
        "python3 src/a.txt",
    ] {
        assert!(!hidden.only_walks(&folder, command), "{command}");
    }
}

#[cfg(target_os = "macos")]
mod walled {
    use super::*;
    use crate::permission::Mode;
    use crate::sandbox_paths::{Sandbox, Settings};
    use crate::secrets::{MapEnv, Masker};
    use crate::tools::{bash::Bash, grep::Grep, Tool, ToolContext, ToolOutput};
    use serde_json::json;
    use std::sync::Arc;

    struct Walled {
        ctx: ToolContext,
        bash: Bash,
    }

    impl Walled {
        fn run(&self, command: &str) -> ToolOutput {
            let input = json!({"command": command, "timeout": 30_000});
            self.bash.run(&input, &self.ctx)
        }
    }

    fn sandboxed(folder: &Path) -> Option<Sandbox> {
        if !crate::sandbox::available() {
            return None;
        }
        let sandbox = Sandbox::new(
            folder,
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
        Some(sandbox)
    }

    fn walled(folder: &Path, deny: &[&str]) -> Option<Walled> {
        let mut sandbox = sandboxed(folder)?;
        let mut rules = rules(folder, deny);
        let note = sandbox.enforce(&mut rules, &AtomicBool::new(false));
        assert_eq!(note, None);
        let made = json!({"command": "make"});
        let check = rules.check("Bash", &made, true, &Masker::none());
        assert!(check.path_denies.is_empty(), "the rules aren't enforced");
        let mut ctx = ToolContext::new(folder.to_path_buf(), Arc::default());
        ctx.set_sandbox(&sandbox, Mode::Full, folder.join("spill"));
        let bash = Bash::with_env(vec![("PATH".into(), "/usr/bin:/bin".into())]);
        Some(Walled { ctx, bash })
    }

    #[test]
    fn a_rule_the_sandbox_cannot_hold_is_told_to_the_user() {
        let (_root, folder) = project();
        let Some(mut sandbox) = sandboxed(&folder) else {
            return;
        };
        let mut rules = rules(&folder, &["Read(**/Löhne/**)", "Read(secret/**)"]);
        let note = sandbox
            .enforce(&mut rules, &AtomicBool::new(false))
            .unwrap();
        assert!(note.contains("Read(**/Löhne/**)"), "{note}");
        assert!(!note.contains("Read(secret/**)"), "{note}");
        assert!(note.contains("ask first"), "{note}");
    }

    #[test]
    fn a_call_with_the_network_keeps_every_limit_on_files() {
        let (_root, folder) = project();
        let Some(walled) = walled(&folder, DENY) else {
            return;
        };
        let run = |command: &str, network: bool| {
            let input = json!({"command": command, "network": network, "timeout": 30_000});
            walled.bash.run(&input, &walled.ctx)
        };
        put(&folder, "src/read.sh", "cat \"$1\"\n");
        for command in [
            "sh src/read.sh secret/x.txt",
            "echo changed > locked.txt",
            "touch ../outside.txt",
            "touch .notchling/made",
        ] {
            let output = run(command, true);
            assert!(output.is_error, "{command}: {}", output.content);
            assert!(!output.content.contains("content"), "{}", output.content);
        }
        let bind = |port: u16| {
            format!("perl -MIO::Socket::INET -e 'IO::Socket::INET->new(Listen => 1, LocalAddr => \"127.0.0.1\", LocalPort => {port}) or die \"no: $!\"'")
        };
        assert!(run(&bind(0), false).is_error);
        let open = run(&bind(0), true);
        assert!(!open.is_error, "{}", open.content);
        let adb = run(&bind(5037), true);
        assert!(adb.content.contains("not permitted"), "{}", adb.content);
    }

    #[test]
    fn a_sandboxed_command_cannot_reach_what_a_rule_denies() {
        let (_root, folder) = project();
        let Some(walled) = walled(&folder, DENY) else {
            return;
        };
        put(&folder, "src/read.sh", "cat \"$1\"\n");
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
            let output = walled.run(command);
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

        let refused = walled.run("cat secret/x.txt");
        for part in [RULE_REFUSED, "Read(secret/**)"] {
            assert!(refused.content.contains(part), "{}", refused.content);
        }
        assert!(
            !refused.content.contains("Set unsandboxed"),
            "{}",
            refused.content
        );

        let read = walled.run("cat locked.txt");
        assert!(!read.is_error, "{}", read.content);
        let built = walled.run("mkdir out && cp src/a.txt out/b && mv out built && cat built/b");
        assert!(!built.is_error, "{}", built.content);
        assert_eq!(built.content.trim(), "content");

        let found = Grep.run(&json!({"pattern": "content", "path": "."}), &walled.ctx);
        assert!(found.content.contains("src/a.txt"), "{}", found.content);
        assert!(!found.content.contains("x.txt"), "{}", found.content);
        assert!(!found.content.contains("a.key"), "{}", found.content);
    }

    #[test]
    fn names_are_listed_and_a_search_leaves_denied_files_out_without_a_refusal() {
        let (_root, folder) = project();
        put(&folder, ".env", "content\n");
        let Some(walled) = walled(&folder, &["Read(secret/**)", "Read(.env)"]) else {
            return;
        };
        for command in ["ls -la . secret", "find ."] {
            let output = walled.run(command);
            assert!(!output.is_error, "{command}: {}", output.content);
            assert!(output.content.contains("x.txt"), "{}", output.content);
            assert!(
                !output.content.contains("not permitted"),
                "{command}: {}",
                output.content
            );
        }
        let searched = walled.run("grep -r content .").content;
        assert!(searched.contains("src/a.txt:content"), "{searched}");
        assert!(!searched.contains("x.txt:content"), "{searched}");
        assert!(!searched.contains(".env:content"), "{searched}");
        assert!(
            searched.contains("left out because of a deny rule (Read("),
            "{searched}"
        );
        assert!(!searched.contains(RULE_REFUSED), "{searched}");
        assert!(!searched.contains("Set unsandboxed"), "{searched}");
        let aimed = walled.run("grep -r content secret").content;
        assert!(aimed.contains(RULE_REFUSED), "{aimed}");
    }

    #[test]
    fn a_folder_with_no_denied_file_can_be_moved_and_removed() {
        let (_root, folder) = project();
        put(&folder, "config/.env", "hidden\n");
        put(&folder, "dist/a.txt", "content\n");
        let Some(walled) = walled(&folder, &["Read(*/.env)"]) else {
            return;
        };
        for command in [
            "mv dist built",
            "mkdir out && mv out gone && rmdir gone",
            "mv keys/deep keys/lower",
        ] {
            let output = walled.run(command);
            assert!(!output.is_error, "{command}: {}", output.content);
        }
        for command in ["mv config pub && cat pub/.env", "cat config/.env"] {
            let output = walled.run(command);
            assert!(output.is_error, "{command}: {}", output.content);
            assert!(!output.content.contains("hidden"), "{}", output.content);
        }
    }

    #[test]
    fn a_clone_of_a_folder_holds_no_denied_file() {
        let (_root, folder) = project();
        put(&folder, "a/secret/x.txt", "hidden\n");
        let Some(walled) = walled(&folder, &["Read(a/secret/**)"]) else {
            return;
        };
        put(
            &folder,
            "src/clone.py",
            "import ctypes, sys\nctypes.CDLL(None).clonefile(sys.argv[1].encode(), sys.argv[2].encode(), 0)\n",
        );
        for command in [
            "python3 src/clone.py a up; cat up/secret/x.txt",
            "python3 src/clone.py a/secret own; cat own/x.txt",
            "python3 src/clone.py a/secret/x.txt one; cat one",
            "python3 src/clone.py . src/all; cat src/all/a/secret/x.txt",
        ] {
            let output = walled.run(command);
            assert!(
                !output.content.contains("hidden"),
                "{command}: {}",
                output.content
            );
        }
        let copied = walled.run("cp -c src/a.txt src/b.txt && cat src/b.txt");
        assert_eq!(copied.content.trim(), "content");
    }

    #[test]
    fn a_refusal_a_pipe_hides_is_still_told() {
        let (_root, folder) = project();
        put(&folder, "src/build.sh", "cat secret/x.txt\n");
        put(&folder, "src/notes.md", "cat: x: Operation not permitted\n");
        let Some(walled) = walled(&folder, DENY) else {
            return;
        };
        let output = walled.run("sh src/build.sh 2>&1 | tail -20");
        assert!(!output.is_error, "{}", output.content);
        assert!(output.content.contains(RULE_REFUSED), "{}", output.content);
        assert!(!output.content.contains("Set unsandboxed"));
        let printed = walled.run("cat src/notes.md").content;
        assert!(!printed.contains(RULE_REFUSED), "{printed}");
        let plain = walled.run("sh src/build.sh 2>/dev/null; cat src/a.txt");
        assert_eq!(plain.content.trim(), "content");
    }

    #[test]
    fn a_refusal_below_another_folder_is_flagged() {
        let (_root, folder) = project();
        put(&folder, "api/secret/x.txt", "hidden\n");
        put(&folder, "api/run.sh", "cat secret/x.txt\n");
        let Some(walled) = walled(&folder, &["Read(api/secret/**)"]) else {
            return;
        };
        let output = walled.run("cd api && sh run.sh").content;
        assert!(!output.contains("hidden"), "{output}");
        assert!(output.contains(RULE_REFUSED), "{output}");
    }
}
