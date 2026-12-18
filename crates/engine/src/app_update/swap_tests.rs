use super::swap::{apply, aside_path, lsregister_bin, plan, Outcome, Step, SwapHost, SwapPlan};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Default)]
struct FakeHost {
    paths: RefCell<BTreeSet<PathBuf>>,
    log: RefCell<Vec<String>>,
    answers: bool,
    fail_on: Option<String>,
}

impl FakeHost {
    fn new(paths: &[&PathBuf], answers: bool) -> FakeHost {
        let paths = paths.iter().map(|p| (*p).clone()).collect();
        FakeHost {
            paths: RefCell::new(paths),
            answers,
            ..FakeHost::default()
        }
    }

    fn note(&self, line: String) -> Result<(), String> {
        let failing = match &self.fail_on {
            Some(f) => line.starts_with(f.as_str()),
            None => false,
        };
        self.log.borrow_mut().push(line.clone());
        if failing {
            Err(format!("{line} failed"))
        } else {
            Ok(())
        }
    }

    fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }

    fn has(&self, path: &Path) -> bool {
        self.paths.borrow().contains(path)
    }
}

impl SwapHost for FakeHost {
    fn run(&self, argv: &[String]) -> Result<(), String> {
        let name = argv[0].rsplit('/').next().unwrap_or_default();
        let rest = argv[1..].join(" ");
        self.note(format!("{name} {rest}"))
    }

    fn stop_app(&self) -> Result<(), String> {
        self.note("stop app".into())
    }

    fn stop_daemon(&self) -> Result<(), String> {
        self.note("stop daemon".into())
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        self.note(format!("rename {} {}", from.display(), to.display()))?;
        let mut paths = self.paths.borrow_mut();
        if !paths.remove(from) {
            return Err("missing".into());
        }
        paths.insert(to.to_path_buf());
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.has(path)
    }

    fn daemon_answers(&self, within: Duration) -> bool {
        let _ = self.note(format!("wait {}", within.as_secs()));
        self.answers
    }

    fn remove(&self, path: &Path) -> Result<(), String> {
        self.note(format!("remove {}", path.display()))?;
        self.paths.borrow_mut().remove(path);
        Ok(())
    }
}

fn root() -> PathBuf {
    std::env::temp_dir().join("nl-swap-plan")
}

fn sample(identity: Option<&str>) -> SwapPlan {
    let installed = root().join("Applications").join("Notchling.app");
    let staged = root().join("updates").join("2.10.0").join("Notchling.app");
    let identity = identity.map(str::to_string);
    plan("2.9.0", "2.10.0", &installed, &staged, identity)
}

fn renamed(from: &Path, to: &Path) -> Step {
    let from = from.to_path_buf();
    let to = to.to_path_buf();
    Step::Rename { from, to }
}

fn installed() -> Outcome {
    let version = "2.10.0".to_string();
    Outcome::Installed { version }
}

fn rolled_back(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::RolledBack { .. })
}

fn refused(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Refused { .. })
}

#[test]
fn the_plan_stops_swaps_registers_launches_waits_then_deletes_the_old_one() {
    let p = sample(None);
    let apps = root().join("Applications");
    assert_eq!(p.aside, apps.join(".Notchling.app.2.9.0.old"));
    let steps = p.steps();
    assert_eq!(steps[0], Step::StopApp);
    assert_eq!(steps[1], Step::StopDaemon);
    assert_eq!(steps[2], renamed(&p.installed, &p.aside));
    assert_eq!(steps[3], renamed(&p.staged, &p.installed));
    let Step::Run(reg) = &steps[4] else {
        panic!("lsregister -f");
    };
    assert_eq!(reg[0], lsregister_bin());
    assert_eq!(reg[1], "-f");
    let Step::Run(unreg) = &steps[5] else {
        panic!("lsregister -u");
    };
    assert_eq!(unreg[1], "-u");
    assert!(matches!(steps[7], Step::WaitDaemon(_)));
    assert_eq!(steps.last(), Some(&Step::Remove(p.aside.clone())));
}

#[test]
fn a_signed_plan_signs_the_staged_copy_before_anything_stops() {
    let p = sample(Some("HASH"));
    let steps = p.steps();
    assert_eq!(p.sign_steps().len(), 4);
    for step in &steps[..4] {
        let Step::Run(argv) = step else {
            panic!("codesign first");
        };
        assert_eq!(argv[0], "/usr/bin/codesign");
        assert!(argv.iter().any(|a| a.contains("updates")));
    }
    assert_eq!(steps[4], Step::StopApp);
}

#[test]
fn a_new_daemon_that_answers_finishes_the_install() {
    let p = sample(None);
    let host = FakeHost::new(&[&p.installed, &p.staged], true);
    assert_eq!(apply(&p, &host), installed());
    assert!(host.has(&p.installed));
    assert!(!host.has(&p.staged));
    assert!(!host.has(&p.aside));
    let log = host.log();
    assert!(log.last().is_some_and(|l| l.starts_with("remove")));
}

#[test]
fn a_new_daemon_that_never_answers_puts_the_old_one_back() {
    let p = sample(None);
    let host = FakeHost::new(&[&p.installed, &p.staged], false);
    let outcome = apply(&p, &host);
    assert!(rolled_back(&outcome), "{outcome:?}");
    assert!(host.has(&p.installed));
    assert!(host.has(&p.staged), "the new copy goes back");
    assert!(!host.has(&p.aside));
    let log = host.log();
    assert!(!log.iter().any(|l| l.starts_with("remove")), "{log:?}");
    assert!(log.last().is_some_and(|l| l.starts_with("open ")));
}

#[test]
fn a_failed_move_in_restores_the_old_bundle() {
    let p = sample(None);
    let mut host = FakeHost::new(&[&p.installed, &p.staged], true);
    host.fail_on = Some(format!("rename {}", p.staged.display()));
    let outcome = apply(&p, &host);
    assert!(rolled_back(&outcome), "{outcome:?}");
    assert!(host.has(&p.installed));
    assert!(!host.has(&p.aside));
}

#[test]
fn a_failed_signature_changes_nothing() {
    let p = sample(Some("HASH"));
    let mut host = FakeHost::new(&[&p.installed, &p.staged], true);
    host.fail_on = Some("codesign".into());
    let outcome = apply(&p, &host);
    assert!(refused(&outcome), "{outcome:?}");
    assert!(!host.log().iter().any(|l| l.starts_with("stop")));
}

#[test]
fn missing_bundles_or_a_left_over_copy_are_refused_up_front() {
    let p = sample(None);
    let host = FakeHost::new(&[&p.installed], true);
    assert!(refused(&apply(&p, &host)));
    let host = FakeHost::new(&[&p.installed, &p.staged, &p.aside], true);
    assert!(refused(&apply(&p, &host)));
    assert!(host.log().is_empty());
    let bare = Path::new("Notchling.app");
    let relative = plan("2.9.0", "2.10.0", bare, &p.staged, None);
    let host = FakeHost::new(&[&relative.installed, &p.staged], true);
    assert!(refused(&apply(&relative, &host)));
}

#[test]
fn a_rollback_that_cannot_rename_says_where_the_old_one_is() {
    let p = sample(None);
    let mut host = FakeHost::new(&[&p.installed, &p.staged], false);
    host.fail_on = Some(format!("rename {}", p.aside.display()));
    let outcome = apply(&p, &host);
    let Outcome::Broken { undo, .. } = outcome else {
        panic!("{outcome:?}");
    };
    let old = aside_path(&p.installed, "2.9.0");
    assert_eq!(undo, old.to_string_lossy());
}
