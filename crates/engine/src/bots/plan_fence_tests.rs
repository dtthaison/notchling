use super::plan_fence::{
    decide, file_name, session_name_ok, BotFence, Verdict, BAD_INPUT, EXPIRED, FLAG, HEREDOC,
    NOT_ALLOWED, NOT_LISTED, OPERATORS, OUTSIDE,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const NOW: i64 = 1_000;

struct Tree {
    base: PathBuf,
    root: PathBuf,
}

impl Tree {
    fn new(name: &str) -> Tree {
        let base = std::env::temp_dir().join(format!("nl-fence-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("root");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(base.join("outside")).unwrap();
        std::fs::write(root.join("src").join("a.rs"), "x").unwrap();
        std::fs::write(base.join("outside").join("secret"), "s").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("outside"), root.join("out")).unwrap();
            std::os::unix::fs::symlink(base.join("outside/secret"), root.join("src/link.rs"))
                .unwrap();
        }
        let root = std::fs::canonicalize(&root).unwrap();
        Tree { base, root }
    }

    fn fence(&self) -> BotFence {
        BotFence {
            session: "s-1".into(),
            run: "run-1".into(),
            root: self.root.to_string_lossy().into_owned(),
            tools: ["Read", "Grep", "Glob", "Bash"].map(String::from).to_vec(),
            commands: [
                "git log",
                "rg",
                "notchling work task",
                "notchling work note",
                "notchling work report",
                "notchling work propose",
            ]
            .map(String::from)
            .to_vec(),
            expires: NOW + 1_000,
            write: false,
        }
    }

    fn run(&self, tool: &str, input: Value) -> Verdict {
        self.run_at(tool, input, NOW)
    }

    fn run_at(&self, tool: &str, input: Value, now: i64) -> Verdict {
        let event = json!({"session_id": "s-1", "hook_event_name": "PreToolUse",
            "tool_name": tool, "tool_input": input});
        decide(&self.fence(), &event, now, &|p: &Path| {
            std::fs::canonicalize(p).ok()
        })
    }

    fn bash(&self, command: &str) -> Verdict {
        self.run("Bash", json!({"command": command}))
    }

    fn path(&self, rel: &str) -> String {
        let mut out = self.root.clone();
        for part in rel.split('/') {
            out.push(part);
        }
        out.to_string_lossy().into_owned()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn denied(v: &Verdict, why: &str) {
    assert_eq!(v, &Verdict::Deny(why.to_string()), "{v:?}");
}

#[test]
fn a_read_inside_the_root_passes() {
    let t = Tree::new("read-in");
    assert_eq!(
        t.run("Read", json!({"file_path": t.path("src/a.rs")})),
        Verdict::Allow
    );
    assert_eq!(
        t.run("Read", json!({"file_path": "src/a.rs"})),
        Verdict::Allow
    );
    assert_eq!(
        t.run("Read", json!({"file_path": t.path("src/missing.rs")})),
        Verdict::Allow
    );
}

#[test]
fn a_read_outside_the_root_is_denied_after_links_are_resolved() {
    let t = Tree::new("read-out");
    let outside = t.base.join("outside").join("secret");
    denied(&t.run("Read", json!({"file_path": "/etc/passwd"})), OUTSIDE);
    denied(&t.run("Read", json!({"file_path": outside})), OUTSIDE);
    denied(
        &t.run("Read", json!({"file_path": "C:/outside/secret"})),
        OUTSIDE,
    );
    denied(
        &t.run("Read", json!({"file_path": "C:outside/secret"})),
        OUTSIDE,
    );
    denied(
        &t.run("Read", json!({"file_path": "../outside/secret"})),
        OUTSIDE,
    );
    denied(
        &t.run("Read", json!({"file_path": "src/../../outside/secret"})),
        OUTSIDE,
    );
    #[cfg(unix)]
    {
        denied(
            &t.run("Read", json!({"file_path": t.path("out/secret")})),
            OUTSIDE,
        );
        denied(
            &t.run("Read", json!({"file_path": t.path("src/link.rs")})),
            OUTSIDE,
        );
        denied(
            &t.run("Read", json!({"file_path": t.path("out/new.txt")})),
            OUTSIDE,
        );
    }
    denied(
        &t.run("Read", json!({"file_path": t.path("nope/../../x")})),
        OUTSIDE,
    );
}

#[test]
fn a_sibling_folder_with_the_same_prefix_is_outside() {
    let t = Tree::new("prefix");
    let sibling = t.base.join("root-other");
    std::fs::create_dir_all(&sibling).unwrap();
    let file = sibling.join("f");
    std::fs::write(&file, "x").unwrap();
    denied(&t.run("Read", json!({"file_path": file})), OUTSIDE);
    let canon = std::fs::canonicalize(&file).unwrap();
    denied(&t.run("Read", json!({"file_path": canon})), OUTSIDE);
}

#[test]
fn a_read_needs_a_path_and_a_string() {
    let t = Tree::new("read-bad");
    denied(&t.run("Read", json!({})), BAD_INPUT);
    denied(&t.run("Read", json!({"file_path": ""})), BAD_INPUT);
    denied(&t.run("Read", json!({"file_path": 4})), BAD_INPUT);
    denied(&t.run("Read", json!({"file_path": "a\u{0}b"})), BAD_INPUT);
}

#[test]
fn grep_and_glob_check_their_paths_and_patterns() {
    let t = Tree::new("grep");
    assert_eq!(t.run("Grep", json!({"pattern": "x"})), Verdict::Allow);
    assert_eq!(
        t.run(
            "Grep",
            json!({"pattern": "x", "path": "src", "glob": "*.rs"})
        ),
        Verdict::Allow
    );
    denied(
        &t.run("Grep", json!({"pattern": "x", "path": "/etc"})),
        OUTSIDE,
    );
    let outside = t.base.join("outside");
    denied(
        &t.run("Grep", json!({"pattern": "x", "path": outside})),
        OUTSIDE,
    );
    #[cfg(unix)]
    denied(
        &t.run("Grep", json!({"pattern": "x", "path": t.path("out")})),
        OUTSIDE,
    );
    denied(
        &t.run("Grep", json!({"pattern": "x", "glob": "../**"})),
        OUTSIDE,
    );
    denied(
        &t.run("Grep", json!({"pattern": "x", "glob": "/etc/*"})),
        OUTSIDE,
    );
    denied(
        &t.run("Grep", json!({"pattern": "x", "glob": "C:/*"})),
        OUTSIDE,
    );
    assert_eq!(
        t.run("Glob", json!({"pattern": "src/**/*.rs"})),
        Verdict::Allow
    );
    denied(&t.run("Glob", json!({"pattern": "/etc/*"})), OUTSIDE);
    denied(&t.run("Glob", json!({"pattern": "C:/*"})), OUTSIDE);
    denied(&t.run("Glob", json!({"pattern": "\\etc\\*"})), OUTSIDE);
    denied(&t.run("Glob", json!({"pattern": "../*"})), OUTSIDE);
    denied(
        &t.run("Glob", json!({"pattern": "*", "path": "/"})),
        OUTSIDE,
    );
    denied(
        &t.run("Glob", json!({"pattern": "*", "path": 3})),
        BAD_INPUT,
    );
}

#[test]
fn write_edit_and_every_unlisted_tool_are_denied() {
    let t = Tree::new("tools");
    for tool in [
        "Write",
        "Edit",
        "MultiEdit",
        "NotebookEdit",
        "WebFetch",
        "WebSearch",
        "Task",
        "Agent",
        "Artifact",
        "mcp__shardx__browser_click",
        "mcp__claude-in-chrome__navigate",
        "",
        "read",
    ] {
        denied(
            &t.run(tool, json!({"file_path": t.path("src/a.rs")})),
            NOT_LISTED,
        );
    }
}

#[test]
fn a_tool_in_the_fence_that_the_code_does_not_know_is_still_denied() {
    let t = Tree::new("unknown");
    let mut fence = t.fence();
    fence.tools.push("Write".into());
    let event = json!({"tool_name": "Write", "tool_input": {"file_path": t.path("src/a.rs")}});
    let v = decide(&fence, &event, NOW, &|p: &Path| {
        std::fs::canonicalize(p).ok()
    });
    denied(&v, NOT_LISTED);
}

#[test]
fn a_call_with_no_tool_name_or_input_is_denied() {
    let t = Tree::new("shape");
    let fence = t.fence();
    let resolve = |p: &Path| std::fs::canonicalize(p).ok();
    denied(&decide(&fence, &json!({}), NOW, &resolve), BAD_INPUT);
    denied(
        &decide(&fence, &json!({"tool_name": 4}), NOW, &resolve),
        BAD_INPUT,
    );
    denied(
        &decide(&fence, &json!({"tool_name": "Read"}), NOW, &resolve),
        BAD_INPUT,
    );
    denied(
        &decide(
            &fence,
            &json!({"tool_name": "Read", "tool_input": []}),
            NOW,
            &resolve,
        ),
        BAD_INPUT,
    );
}

#[test]
fn the_listed_commands_pass() {
    let t = Tree::new("cmds");
    for command in [
        "git log --oneline -20",
        "git log --oneline -- src/a.rs",
        "rg -n \"fn main\" src",
        "rg -n 'a|b' src/",
        "rg -n foo",
        "notchling work task add item-1 \"Read the inbox row\"",
        "notchling work note item-1 \"a plain note\"",
        "notchling work propose item-1 --title 'x'",
        "notchling work report item-1 --outcome blocked --question 'which one?'",
    ] {
        assert_eq!(t.bash(command), Verdict::Allow, "{command}");
    }
}

#[test]
fn other_commands_are_denied() {
    let t = Tree::new("others");
    for command in [
        "ls",
        "ls -la",
        "cat src/a.rs",
        "git status",
        "git push",
        "git -C /tmp log",
        "gitlog",
        "rgx foo",
        "notchling work",
        "notchling work approve item-1",
        "notchling session new /tmp",
        "curl https://example.com",
        "env rg foo",
        "FOO=1 rg foo",
        "sh -c 'rg foo'",
        "",
        "   ",
    ] {
        denied(&t.bash(command), NOT_ALLOWED);
    }
}

#[test]
fn shell_operators_are_denied() {
    let t = Tree::new("ops");
    for command in [
        "rg foo; ls",
        "rg foo && ls",
        "rg foo || ls",
        "rg foo | head",
        "rg foo & ",
        "rg foo `ls`",
        "rg $(ls)",
        "rg foo > out.txt",
        "rg foo >> out.txt",
        "rg foo < in.txt",
        "rg foo 2>&1",
        "rg \"$HOME\"",
        "rg \"`ls`\"",
        "rg $HOME",
        "rg src/*",
        "rg foo ~",
        "rg foo\nls",
        "rg foo\r\nls",
        "rg (foo)",
        "rg {a,b}",
        "rg foo \\; ls",
        "rg 'unterminated",
        "rg \"unterminated",
        "rg foo #x",
        "git log !!",
    ] {
        denied(&t.bash(command), OPERATORS);
    }
}

#[test]
fn quoted_operators_are_data_not_syntax() {
    let t = Tree::new("quoted");
    for command in [
        "rg 'a;b' src",
        "rg 'a && b' src",
        "rg 'a|b' src",
        "rg 'x$' src",
        "rg \"a;b\" src",
        "rg 'a>b' src",
        "notchling work note item-1 'uses `x` and $(y)'",
    ] {
        assert_eq!(t.bash(command), Verdict::Allow, "{command}");
    }
}

#[test]
fn paths_in_commands_stay_inside_the_root() {
    let t = Tree::new("cmd-paths");
    denied(&t.bash("rg foo /etc"), OUTSIDE);
    denied(&t.bash("rg foo C:/etc"), OUTSIDE);
    denied(&t.bash("rg foo 'C:\\Windows'"), OUTSIDE);
    denied(&t.bash("rg foo ../outside"), OUTSIDE);
    denied(&t.bash("rg foo src/../../outside"), OUTSIDE);
    #[cfg(unix)]
    {
        denied(&t.bash("rg foo out"), OUTSIDE);
        denied(&t.bash("rg foo out/secret"), OUTSIDE);
        denied(&t.bash("rg foo src/link.rs"), OUTSIDE);
    }
    denied(&t.bash("rg --file=/etc/passwd foo"), OUTSIDE);
    denied(&t.bash("rg --file=C:/etc/passwd foo"), OUTSIDE);
    denied(&t.bash("rg -f/etc/passwd foo"), OUTSIDE);
    denied(&t.bash("rg --ignore-file ../x foo"), OUTSIDE);
    denied(&t.bash("git log -- ../outside"), OUTSIDE);
    denied(
        &t.bash("notchling work report item-1 --result @/etc/passwd"),
        OUTSIDE,
    );
    denied(
        &t.bash("notchling work report item-1 --result @C:/etc/passwd"),
        OUTSIDE,
    );
    assert_eq!(t.bash("rg foo src"), Verdict::Allow);
    assert_eq!(t.bash("rg --files src"), Verdict::Allow);
    assert_eq!(t.bash("rg -g '*.rs' foo"), Verdict::Allow);
}

#[test]
fn options_that_run_programs_or_write_files_are_denied() {
    let t = Tree::new("flags");
    denied(&t.bash("rg --pre cat foo"), FLAG);
    denied(&t.bash("rg --pre=cat foo"), FLAG);
    denied(&t.bash("rg --pre-glob '*.x' foo"), FLAG);
    denied(&t.bash("rg --hostname-bin x foo"), FLAG);
    denied(&t.bash("git log --output=x.txt"), FLAG);
    denied(&t.bash("git log --ext-diff"), FLAG);
    denied(&t.bash("git log --textconv"), FLAG);
}

#[test]
fn a_short_option_cluster_is_checked_at_every_suffix() {
    let t = Tree::new("flags-cluster");
    denied(&t.bash("rg -if/abs/file foo"), OUTSIDE);
    denied(&t.bash("rg -in/etc/passwd foo"), OUTSIDE);
    denied(&t.bash("rg -ie../x foo"), OUTSIDE);
    denied(&t.bash("rg -f=/abs/file foo"), OUTSIDE);
    assert_eq!(t.bash("rg -in foo src"), Verdict::Allow);
    assert_eq!(t.bash("rg -C3 foo src"), Verdict::Allow);
}

#[test]
fn git_options_are_banned_by_prefix_and_rg_options_are_not_abbreviated() {
    let t = Tree::new("flags-prefix");
    denied(&t.bash("git log --ext"), FLAG);
    denied(&t.bash("git log --ext-d"), FLAG);
    denied(&t.bash("git log --out=x.txt"), FLAG);
    denied(&t.bash("git log --text"), FLAG);
    denied(&t.bash("git log --no-ind"), FLAG);
    assert_eq!(t.bash("git log --pretty=oneline"), Verdict::Allow);
    assert_eq!(t.bash("git log --oneline"), Verdict::Allow);
    assert_eq!(t.bash("rg --pretty foo"), Verdict::Allow);
}

const REPORT: &str = "notchling work report item-1 --outcome pass --summary \"done\" --result - <<'EOF'\n{\"spec\": {\"v\": 1, \"goal\": \"a; b | c `d` $(e) > f\"}}\nEOF";

#[test]
fn a_here_document_passes_only_for_work_report() {
    let t = Tree::new("heredoc");
    assert_eq!(t.bash(REPORT), Verdict::Allow);
    assert_eq!(t.bash(&format!("{REPORT}\n")), Verdict::Allow);
    assert_eq!(t.bash(&REPORT.replace("\nEOF", "\r\nEOF")), Verdict::Allow);
    denied(
        &t.bash("notchling work note item-1 - <<'EOF'\nx\nEOF"),
        HEREDOC,
    );
    denied(&t.bash("rg foo <<'EOF'\nx\nEOF"), HEREDOC);
    denied(&t.bash("git log <<'EOF'\nx\nEOF"), HEREDOC);
}

#[test]
fn a_here_document_must_be_quoted_closed_and_last() {
    let t = Tree::new("heredoc-bad");
    denied(&t.bash(&REPORT.replace("<<'EOF'", "<<EOF")), OPERATORS);
    denied(&t.bash(&REPORT.replace("<<'EOF'", "<<\"EOF\"")), OPERATORS);
    denied(&t.bash(&format!("{REPORT}\nrm -rf /")), HEREDOC);
    denied(&t.bash(&format!("{REPORT}\nEOF\nrm -rf /")), HEREDOC);
    denied(
        &t.bash("notchling work report item-1 --result - <<'EOF'\n{}\n"),
        HEREDOC,
    );
    denied(
        &t.bash("notchling work report item-1 --result - <<'eof'\n{}\neof"),
        HEREDOC,
    );
    denied(
        &t.bash("notchling work report item-1 <<'EOF' --x\n{}\nEOF"),
        HEREDOC,
    );
    denied(
        &t.bash("notchling work report item-1; ls <<'EOF'\n{}\nEOF"),
        OPERATORS,
    );
    denied(
        &t.bash("notchling work report item-1 > x <<'EOF'\n{}\nEOF"),
        OPERATORS,
    );
}

#[test]
fn a_very_long_call_is_denied() {
    let t = Tree::new("long");
    denied(
        &t.bash(&format!("rg {}", "a".repeat(5_000))),
        "That call is too long.",
    );
    let big = format!(
        "notchling work report item-1 --result - <<'EOF'\n{}\nEOF",
        "x".repeat(70_000)
    );
    denied(&t.bash(&big), "That call is too long.");
    let many = format!("rg {}", "a ".repeat(70));
    denied(&t.bash(&many), NOT_ALLOWED);
}

#[test]
fn an_expired_fence_denies_everything() {
    let t = Tree::new("expired");
    let at = NOW + 1_000;
    for (tool, input) in [
        ("Read", json!({"file_path": t.path("src/a.rs")})),
        ("Grep", json!({"pattern": "x"})),
        ("Bash", json!({"command": "rg foo"})),
        ("Write", json!({})),
    ] {
        denied(&t.run_at(tool, input, at), EXPIRED);
    }
    assert_eq!(
        t.run_at("Bash", json!({"command": "rg foo"}), at - 1),
        Verdict::Allow
    );
}

#[test]
fn a_missing_root_denies_everything() {
    let t = Tree::new("noroot");
    let mut fence = t.fence();
    fence.root = t.base.join("gone").to_string_lossy().into_owned();
    let event = json!({"tool_name": "Grep", "tool_input": {"pattern": "x"}});
    let v = decide(&fence, &event, NOW, &|p: &Path| {
        std::fs::canonicalize(p).ok()
    });
    assert!(matches!(v, Verdict::Deny(_)));
}

#[test]
fn the_fence_round_trips_and_refuses_a_bad_file() {
    let t = Tree::new("file");
    let fence = t.fence();
    assert_eq!(BotFence::parse(&fence.to_bytes()), Some(fence.clone()));
    assert!(BotFence::parse(b"not json").is_none());
    assert!(BotFence::parse(b"{}").is_none());
    let mut v = fence.to_json();
    v["v"] = json!(2);
    assert!(BotFence::parse(v.to_string().as_bytes()).is_none());
    let mut v = fence.to_json();
    v["root"] = json!("relative/path");
    assert!(BotFence::parse(v.to_string().as_bytes()).is_none());
    let mut v = fence.to_json();
    v["session"] = json!("../x");
    assert!(BotFence::parse(v.to_string().as_bytes()).is_none());
    let mut v = fence.to_json();
    v["tools"] = json!([1]);
    assert!(BotFence::parse(v.to_string().as_bytes()).is_none());
    let big = vec![b' '; 20_000];
    assert!(BotFence::parse(&big).is_none());
}

#[test]
fn a_session_names_a_safe_file() {
    assert_eq!(file_name("0f3a-bc_1").as_deref(), Some("0f3a-bc_1.json"));
    for bad in ["", "../x", "a/b", "a.b", "a b", &"a".repeat(81)] {
        assert!(!session_name_ok(bad), "{bad:?}");
        assert!(file_name(bad).is_none());
    }
}
