use super::swap::{
    apply, aside_path, lsregister_bin, plan, validate, Outcome, Step, SwapHost, SwapPlan,
};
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
    redeemed: Option<String>,
    verified: RefCell<Option<Option<String>>>,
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

    fn redeem(&self, token: &str) -> Result<Option<String>, String> {
        self.note(format!("redeem {token}"))?;
        Ok(self.redeemed.clone())
    }

    fn verify(&self, plan: &SwapPlan) -> Result<(), String> {
        *self.verified.borrow_mut() = Some(plan.release_team.clone());
        self.note("verify".into())
    }

    fn quiet(&self) -> Result<(), String> {
        self.note("quiet".into())
    }

    fn stop_app(&self) -> Result<(), String> {
        self.note("stop app".into())
    }

    fn stop_daemon(&self) -> Result<(), String> {
        self.note("stop daemon".into())
    }

    fn stop_new(&self, installed: &Path) -> Result<(), String> {
        self.note(format!("stop new {}", installed.display()))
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
    assert_eq!(steps[0], Step::Quiet);
    assert_eq!(steps[1], Step::StopApp);
    assert_eq!(steps[2], Step::StopDaemon);
    assert_eq!(steps[3], renamed(&p.installed, &p.aside));
    assert_eq!(steps[4], renamed(&p.staged, &p.installed));
    let Step::Run(reg) = &steps[5] else {
        panic!("lsregister -f");
    };
    assert_eq!(reg[0], lsregister_bin());
    assert_eq!(reg[1], "-f");
    let Step::Run(unreg) = &steps[6] else {
        panic!("lsregister -u");
    };
    assert_eq!(unreg[1], "-u");
    assert!(matches!(steps[8], Step::WaitDaemon(_)));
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
    assert_eq!(steps[4], Step::Quiet);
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

fn stops(log: &[String]) -> Vec<&str> {
    let lines = log.iter().map(String::as_str);
    lines.filter(|l| l.starts_with("stop")).collect()
}

#[test]
fn a_rollback_stops_the_new_processes_by_path_not_the_old_pids() {
    let p = sample(None);
    let host = FakeHost::new(&[&p.installed, &p.staged], false);
    assert!(rolled_back(&apply(&p, &host)));
    let log = host.log();
    let want = format!("stop new {}", p.installed.display());
    assert_eq!(stops(&log), ["stop app", "stop daemon", want.as_str()]);
}

#[test]
fn a_failed_stop_after_the_signal_rolls_back_instead_of_refusing() {
    let p = sample(None);
    let mut host = FakeHost::new(&[&p.installed, &p.staged], true);
    host.fail_on = Some("stop app".into());
    let outcome = apply(&p, &host);
    assert!(rolled_back(&outcome), "{outcome:?}");
    assert!(host.log().last().is_some_and(|l| l.starts_with("open ")));
}

#[test]
fn held_messages_or_a_refused_approval_or_check_stop_nothing() {
    for fail in ["quiet", "redeem", "verify"] {
        let p = sample(Some("HASH"));
        let mut host = FakeHost::new(&[&p.installed, &p.staged], true);
        host.fail_on = Some(fail.into());
        assert!(refused(&apply(&p, &host)), "{fail}");
        let log = host.log();
        assert!(stops(&log).is_empty(), "{fail}: {log:?}");
        if fail != "quiet" {
            assert!(!log.iter().any(|l| l.starts_with("codesign")), "{log:?}");
        }
    }
}

#[test]
fn the_approval_is_presented_before_anything_else() {
    let mut p = sample(Some("HASH"));
    p.token = "one-use".into();
    let host = FakeHost::new(&[&p.installed, &p.staged], true);
    assert_eq!(apply(&p, &host), installed());
    let log = host.log();
    assert_eq!(log[0], "redeem one-use");
    assert_eq!(log[1], "verify");
}

#[test]
fn only_a_plan_in_the_updates_folder_for_the_canonical_app_is_valid() {
    let updates = root().join("updates");
    let canonical = root().join("Applications").join("Notchling.app");
    let staged = updates.join("2.10.0").join("Notchling.app");
    let mut p = plan("2.9.0", "2.10.0", &canonical, &staged, None);
    p.token = "one-use".into();
    let file = updates.join("2.10.0").join("plan.json");
    let ok = |p: &SwapPlan, f: &Path| validate(p, f, &updates, &canonical).is_ok();
    assert!(ok(&p, &file));
    let mut bad = p.clone();
    bad.token.clear();
    assert!(!ok(&bad, &file));
    assert!(!ok(&p, &root().join("tmp").join("plan.json")));
    let mut bad = p.clone();
    bad.installed = root().join("Users").join("Notchling.app");
    assert!(!ok(&bad, &file));
    let mut bad = p.clone();
    bad.staged = root().join("Downloads").join("Notchling.app");
    assert!(!ok(&bad, &file));
    let mut bad = p.clone();
    bad.aside = root().join("Applications").join("Other.app");
    assert!(!ok(&bad, &file));
    let mut bad = p;
    bad.to = "..".into();
    assert!(!ok(&bad, &file));
}

#[test]
fn the_team_the_daemon_confirms_is_checked_whatever_the_plan_file_says() {
    let release = Some("RELEASE123".to_string());
    let edited = sample(None);
    let mut host = FakeHost::new(&[&edited.installed, &edited.staged], true);
    host.redeemed = release.clone();
    assert_eq!(apply(&edited, &host), installed());
    assert_eq!(*host.verified.borrow(), Some(release.clone()));
    let forged = sample(None).released_by(Some("OTHER12345".into()));
    let mut host = FakeHost::new(&[&forged.installed, &forged.staged], true);
    host.redeemed = None;
    apply(&forged, &host);
    assert_eq!(*host.verified.borrow(), Some(None));
}

#[test]
fn the_plan_checks_the_staged_team_only_when_the_release_names_one() {
    let release = Some("RELEASE123");
    let unnamed = sample(None);
    assert!(unnamed.team_check(release).is_ok());
    assert!(unnamed.team_check(Some("OTHER12345")).is_ok());
    assert!(unnamed.team_check(None).is_ok());
    let named = sample(None).released_by(release.map(str::to_string));
    assert!(named.team_check(release).is_ok());
    assert!(named.team_check(Some("OTHER12345")).is_err());
    assert!(named.team_check(None).is_err());
    let text = serde_json::to_string(&named).unwrap();
    let back: SwapPlan = serde_json::from_str(&text).unwrap();
    assert_eq!(back.release_team.as_deref(), release);
}
