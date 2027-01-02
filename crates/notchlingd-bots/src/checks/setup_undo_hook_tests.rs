use super::setup::Installer;
use super::setup_parts_review_tests::{FakeBuilder, Gate, Rig};
use super::setup_queue_tests::git;
use super::setup_undo_tests::{bare, bench, has, link_runs, parts_of, Bench, HOOKED, WAIT};
use crate::checks_ops::ChecksOps;
use crate::install_ops::{InstallOps, InstallSetup};
use crate::switches::{SwitchFlag, INSTALL, INSTALL_OFF};
use notchling_engine::install::{ToolRoots, GATE_HOOKS};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

fn copy_files(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (at, name) = (entry.path(), entry.file_name());
        match at.is_dir() {
            true if name == ".git" || name == ".notchling" => {}
            true => copy_files(&at, &to.join(name)),
            false => drop(std::fs::copy(&at, to.join(name)).unwrap()),
        }
    }
}

fn in_project(b: &mut Bench, name: &str) {
    let to = b.r.home.join(name);
    if !to.exists() {
        copy_files(&b.r.project, &to);
        git(&to, &["init", "-q", "-b", "main", "--template="]);
        git(&to, &["add", "-A", "-f"]);
        git(&to, &["commit", "-q", "-m", "another base"]);
    }
    b.r.project = to;
}

#[test]
fn the_hook_goes_over_to_the_setup_that_still_needs_it() {
    let mut b = bench("hook-heir");
    for name in ["first", "second"] {
        in_project(&mut b, name);
        b.set_up(&["checks"]);
        b.untouched();
    }
    in_project(&mut b, "first");
    let done = b.undo().expect("undone");
    assert_eq!(parts_of(&done["stays"]), ["hook needed"], "{done}");
    assert!(b.hooked());

    in_project(&mut b, "second");
    assert!(has(&b.plan()["goesBack"], "hook"), "{}", b.plan());
    b.undo().expect("undone");
    assert!(!b.hooked(), "nobody took the hook away");
}

#[test]
fn a_gate_that_waits_elsewhere_keeps_the_hook_it_found() {
    let mut b = bench("hook-waits");
    in_project(&mut b, "first");
    b.set_up(&["checks"]);
    let sets = [("fast".to_string(), "hash".to_string())];
    let waiting = super::setup_pending::PendingGate {
        sets: sets.into_iter().collect(),
        gate: json!({"on": true}),
        hook: false,
        no_hook: false,
    };
    let pending = b.r.checks.gate.pending.as_ref().unwrap();
    pending.put("another", waiting).unwrap();
    let done = b.undo().expect("undone");
    assert_eq!(parts_of(&done["stays"]), ["hook needed"], "{done}");
    assert!(b.hooked());
}

fn installer(r: &Rig, binary: &str) -> Arc<InstallOps> {
    let claude = r.home.join(".claude");
    let setup = InstallSetup {
        settings: claude.join("settings.json"),
        tools: ToolRoots {
            claude,
            codex: r.home.join("codex"),
            antigravity: r.home.join("gemini"),
        },
        binary: Some(r.home.join(binary)),
        os: notchling_platform::paths::Os::Mac,
        skills: Vec::new(),
        guard_data: Some(r.data.clone()),
    };
    let on = SwitchFlag::in_memory(INSTALL, INSTALL_OFF, true);
    let install = Arc::new(InstallOps::new(setup, on));
    r.checks.follow_hook(&install);
    install
}

fn runs(install: &Arc<InstallOps>, op: &'static str) -> Installer {
    let install = install.clone();
    Arc::new(move || install.run(op, &json!({"what": [GATE_HOOKS]})))
}

fn bare_bench(tag: &str) -> Bench {
    let r = bare(tag, FakeBuilder::new(0, Gate::open()), false);
    let settings = r.home.join(".claude/settings.json");
    r.checks.link_claude_settings(settings);
    link_runs(&r, true);
    Bench {
        r,
        unhook: Arc::default(),
    }
}

#[test]
fn a_hook_notchling_itself_updated_still_goes_back() {
    let b = bare_bench("hook-updated");
    let old = installer(&b.r, "old/notchling");
    b.r.checks.link_install_hook(runs(&old, ops::INSTALL_APPLY));
    let new = installer(&b.r, "new/notchling");
    b.r.checks.link_remove_hook(runs(&new, ops::INSTALL_REMOVE));
    b.set_up(&["checks"]);
    let was = b.r.checks.gate_mark().expect("a hook");

    runs(&new, ops::INSTALL_APPLY)().expect("updated");
    let now = b.r.checks.gate_mark().expect("a hook");
    assert_ne!(was, now);
    assert!(has(&b.plan()["goesBack"], "hook"), "{}", b.plan());
    b.undo().expect("undone");
    assert!(!b.hooked());
}

fn gate_waits(checks: Arc<ChecksOps>, path: String) -> Receiver<Value> {
    let (done, waits) = channel();
    std::thread::spawn(move || {
        let args = json!({"path": path, "on": true});
        let _ = done.send(checks.gate_set(&args).expect("on"));
    });
    let early = waits.recv_timeout(Duration::from_millis(100));
    assert_eq!(early, Err(RecvTimeoutError::Timeout));
    waits
}

#[test]
fn no_gate_turns_on_while_the_hook_goes_in_or_out() {
    let b = bare_bench("hook-lock");
    let other = b.r.home.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let other = other.display().to_string();
    let (tell, told) = channel();
    let writes = |text: &'static str| -> Installer {
        let (me, path) = (Arc::downgrade(&b.r.checks), other.clone());
        let file = b.r.home.join(".claude/settings.json");
        let tell = std::sync::Mutex::new(tell.clone());
        Arc::new(move || {
            let checks = me.upgrade().expect("the checks");
            let waits = gate_waits(checks, path.clone());
            tell.lock().unwrap().send(waits).unwrap();
            std::fs::write(&file, text).unwrap();
            Ok(json!({"applied": true}))
        })
    };
    b.r.checks.link_install_hook(writes(HOOKED));
    b.r.checks.link_remove_hook(writes("{}"));
    let turned_on = || told.try_recv().expect("it ran").recv_timeout(WAIT);

    b.set_up(&["checks"]);
    assert_eq!(turned_on().expect("the gate")["slot"], true);
    let off = json!({"path": other, "on": false});
    b.r.checks.gate_set(&off).expect("off");
    b.undo().expect("undone");
    assert_eq!(turned_on().expect("the gate")["slot"], false);
    assert!(!b.hooked());
}
