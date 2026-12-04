#![cfg(unix)]
use crate::permission::{Answer, Mode, Permissions, Prompter, Request, Verdict};
use crate::rules::{Lists, Rules};
use crate::sandbox_permissions::Access;
use crate::secrets::Masker;
use crate::tools::Class;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

struct Scripted {
    answer: Answer,
    seen: Mutex<Vec<(String, bool)>>,
}

impl Scripted {
    fn new(answer: Answer) -> Arc<Scripted> {
        Arc::new(Scripted {
            answer,
            seen: Mutex::new(Vec::new()),
        })
    }

    fn asked(&self) -> Vec<(String, bool)> {
        self.seen.lock().unwrap().clone()
    }
}

impl Prompter for Scripted {
    fn confirm(&self, tool: &str, _detail: &str) -> Answer {
        self.confirm_with_always(tool, _detail, false)
    }

    fn confirm_with_always(&self, tool: &str, _detail: &str, always: bool) -> Answer {
        self.seen.lock().unwrap().push((tool.into(), always));
        self.answer
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        None
    }
}

struct Fixture {
    _root: TempDir,
    folder: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new(allow: &[&str], ask: &[&str], deny: &[&str]) -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("repo");
        let home = root.path().join("agent");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&home).unwrap();
        let settings = json!({"permissions":{"allow":allow,"ask":ask,"deny":deny}});
        fs::write(home.join("settings.json"), settings.to_string()).unwrap();
        Fixture {
            folder: folder.canonicalize().unwrap(),
            home: home.canonicalize().unwrap(),
            _root: root,
        }
    }

    fn rules(&self) -> Rules {
        Rules::load(&self.home, &self.folder, None, &Lists::default()).unwrap()
    }
}

fn decide(
    permissions: &mut Permissions,
    class: Class,
    tool: &str,
    grant: &str,
    access: &Access,
    input: &Value,
) -> (Verdict, Vec<(String, String)>) {
    let request = Request {
        class,
        tool,
        detail: "detail",
        grant: grant.into(),
    };
    let mut notes = Vec::new();
    let verdict = permissions.decide_access(
        &request,
        access,
        input,
        &Masker::none(),
        &mut |state, by, _| notes.push((state.to_string(), by.to_string())),
    );
    (verdict, notes)
}

fn bash(permissions: &mut Permissions, sandboxed: bool, command: &str) -> (Verdict, usize) {
    let input = json!({"command": command});
    let (verdict, notes) = decide(
        permissions,
        Class::Shell,
        "Bash",
        &format!("Bash:{command}"),
        &Access::Shell { sandboxed },
        &input,
    );
    (verdict, notes.iter().filter(|(_, by)| by == "rule").count())
}

#[test]
fn a_bash_allow_rule_runs_only_when_the_call_is_sandboxed() {
    let f = Fixture::new(&["Bash(cargo test)"], &[], &[]);
    let prompt = Scripted::new(Answer::No);
    for mode in [Mode::Ask, Mode::Edits, Mode::Full] {
        let mut permissions = Permissions::new(mode, Some(prompt.clone())).with_rules(f.rules());
        assert_eq!(
            bash(&mut permissions, true, "cargo test"),
            (Verdict::Run, 1),
            "{mode:?}"
        );
        assert_eq!(prompt.asked().len(), 0, "{mode:?}");
        let (verdict, _) = bash(&mut permissions, false, "cargo test");
        assert!(matches!(verdict, Verdict::Refused(_)), "{mode:?}");
        assert_eq!(prompt.asked(), [("Bash".to_string(), false)], "{mode:?}");
        prompt.seen.lock().unwrap().clear();
    }
}

#[test]
fn an_unsandboxed_bash_call_asks_even_in_full_mode_and_headless_refuses_it() {
    let f = Fixture::new(&["Bash(cargo test)"], &[], &[]);
    let mut permissions = Permissions::headless(Mode::Full).with_rules(f.rules());
    let (verdict, _) = bash(&mut permissions, false, "cargo test");
    let Verdict::Refused(reason) = verdict else {
        panic!("unsandboxed Bash must not run headless");
    };
    assert!(reason.contains("no one to ask"), "{reason}");
    assert_eq!(
        bash(&mut permissions, true, "cargo test"),
        (Verdict::Run, 1)
    );
}

#[test]
fn always_is_offered_and_saved_for_sandboxed_bash_only() {
    let f = Fixture::new(&[], &[], &[]);
    let prompt = Scripted::new(Answer::Always);
    let mut permissions = Permissions::new(Mode::Ask, Some(prompt.clone())).with_rules(f.rules());
    let (verdict, _) = bash(&mut permissions, false, "make check");
    assert_eq!(verdict, Verdict::Refused("The user denied this.".into()));
    assert_eq!(prompt.asked(), [("Bash".to_string(), false)]);
    assert_eq!(
        bash(&mut permissions, true, "make check"),
        (Verdict::Run, 0)
    );
    assert_eq!(prompt.asked()[1], ("Bash".to_string(), true));
    assert_eq!(
        bash(&mut permissions, true, "make check"),
        (Verdict::Run, 1)
    );
    assert_eq!(prompt.asked().len(), 2);
    let (verdict, _) = bash(&mut permissions, false, "make check");
    assert!(matches!(verdict, Verdict::Refused(_)));
    assert_eq!(prompt.asked().len(), 3);
}

#[test]
fn a_deny_rule_beats_the_mode_and_plan_mode_beats_an_allow_rule() {
    let f = Fixture::new(&["Bash(ls)", "Edit"], &[], &["Bash(rm *)"]);
    let prompt = Scripted::new(Answer::Yes);
    let mut full = Permissions::new(Mode::Full, Some(prompt.clone())).with_rules(f.rules());
    let (verdict, _) = bash(&mut full, true, "rm -rf x");
    assert!(matches!(verdict, Verdict::Refused(r) if r.contains("A rule denies this")));
    let mut plan = Permissions::new(Mode::Plan, Some(prompt.clone())).with_rules(f.rules());
    let (verdict, _) = decide(
        &mut plan,
        Class::Edit,
        "Edit",
        "Edit:.",
        &Access::Edit { outside: false },
        &json!({"file_path":"a.rs"}),
    );
    assert!(matches!(verdict, Verdict::Refused(r) if r.starts_with("Plan mode: ")));
    assert!(prompt.asked().is_empty());
}

#[test]
fn read_allow_rules_cannot_skip_boundary_prompts() {
    let f = Fixture::new(&["Read"], &[], &["Read(.env.denied)"]);
    let cases = [
        ("../outside.txt", true, false),
        (".env.local", false, true),
        (".env.denied", false, true),
    ];
    for mode in [Mode::Plan, Mode::Ask, Mode::Edits] {
        let mut permissions = Permissions::headless(mode).with_rules(f.rules());
        for (path, outside, sensitive) in cases {
            let expected = if path == ".env.denied" {
                "A rule denies this"
            } else {
                "no one to ask"
            };
            let (verdict, _) = decide(
                &mut permissions,
                Class::Read,
                "Read",
                "Read",
                &Access::Read { outside, sensitive },
                &json!({"file_path": path}),
            );
            assert!(
                matches!(&verdict, Verdict::Refused(reason) if reason.contains(expected)),
                "{mode:?}: {path}: {verdict:?}"
            );
        }
    }
}

fn fetch(permissions: &mut Permissions, url: &str) -> Verdict {
    let domain = url
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap();
    decide(
        permissions,
        Class::WebFetch,
        "WebFetch",
        &format!("WebFetch:domain:{domain}"),
        &Access::Standard,
        &json!({"url": url, "prompt": null}),
    )
    .0
}

#[test]
fn webfetch_goes_through_the_rules_and_the_mode_table() {
    let f = Fixture::new(
        &["WebFetch(domain:docs.rs)"],
        &["WebFetch(domain:ask.example)"],
        &["WebFetch(domain:bad.example)"],
    );
    let prompt = Scripted::new(Answer::Session);
    let mut ask = Permissions::new(Mode::Ask, Some(prompt.clone())).with_rules(f.rules());
    assert_eq!(fetch(&mut ask, "https://docs.rs/x"), Verdict::Run);
    assert!(prompt.asked().is_empty());
    let denied = fetch(&mut ask, "https://bad.example/x");
    assert!(matches!(denied, Verdict::Refused(r) if r.contains("WebFetch(domain:bad.example)")));
    assert_eq!(fetch(&mut ask, "https://other.example/x"), Verdict::Run);
    assert_eq!(fetch(&mut ask, "https://other.example/y"), Verdict::Run);
    assert_eq!(prompt.asked().len(), 1);
    assert_eq!(fetch(&mut ask, "https://ask.example/x"), Verdict::Run);
    assert_eq!(fetch(&mut ask, "https://ask.example/x"), Verdict::Run);
    assert_eq!(prompt.asked().len(), 3);

    let prompt = Scripted::new(Answer::No);
    let mut full = Permissions::new(Mode::Full, Some(prompt.clone())).with_rules(f.rules());
    assert_eq!(fetch(&mut full, "https://other.example/x"), Verdict::Run);
    assert!(prompt.asked().is_empty());
    assert!(matches!(
        fetch(&mut full, "https://bad.example/x"),
        Verdict::Refused(_)
    ));
    assert!(matches!(
        fetch(&mut full, "https://ask.example/x"),
        Verdict::Refused(_)
    ));
    assert_eq!(prompt.asked().len(), 1);

    let mut headless = Permissions::headless(Mode::Edits).with_rules(f.rules());
    assert!(matches!(
        fetch(&mut headless, "https://other.example/x"),
        Verdict::Refused(r) if r.contains("no one to ask")
    ));
}
