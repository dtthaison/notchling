use super::catalog;
use super::fakes_b::*;
use super::registry::{Machine, MachineRepo};
use super::runner::Recorded;
use super::step::{Cadence, Probe, SetupStep, StepFix, StepId};
use super::tests_repo::fix_rig;
use std::fmt::Write;

const GOLDEN: &str = include_str!("golden/repo_steps.txt");

fn repo_steps(m: &Machine) -> Vec<SetupStep> {
    let repos: Vec<String> = m.repos().iter().map(|r| r.github.clone()).collect();
    catalog::steps(m, std::slice::from_ref(m))
        .into_iter()
        .filter(|s| {
            let raw = s.id.raw();
            repos.iter().any(|r| raw.ends_with(&format!(":{r}")))
        })
        .collect()
}

const GH_ON_THE_GOLDEN_MAC: &str = "/opt/homebrew/bin/gh";

fn portable(text: &str) -> String {
    text.replace(&super::repo_common::gh(), GH_ON_THE_GOLDEN_MAC)
}

fn dump_steps(out: &mut String, steps: &[SetupStep]) {
    for s in steps {
        let _ = writeln!(out, "== {}", s.id.raw());
        let _ = writeln!(out, "title: {}", s.title);
        let needs: Vec<&str> = s.needs.iter().map(StepId::raw).collect();
        let _ = writeln!(out, "needs: {}", needs.join(","));
        let cadence = match s.cadence {
            Cadence::EveryRefresh => "every-refresh",
            Cadence::Slow => "slow",
        };
        let _ = writeln!(out, "cadence: {cadence}");
        match &s.probe {
            Probe::Remote { script, .. } => {
                let _ = writeln!(out, "probe:\n{}", portable(script));
            }
            Probe::Local(_) => {
                let _ = writeln!(out, "probe: local");
            }
        }
        match &s.fix {
            StepFix::Run(p) => {
                let _ = writeln!(
                    out,
                    "fix run admin={}:\n{}",
                    p.needs_admin,
                    portable(&p.display)
                );
            }
            StepFix::HowTo(t) => {
                let _ = writeln!(out, "fix howto: {}", portable(t));
            }
            StepFix::Toggle { needs_admin } => {
                let _ = writeln!(out, "fix toggle admin={needs_admin}");
            }
        }
        match &s.replace {
            Some(p) => {
                let _ = writeln!(
                    out,
                    "replace admin={}:\n{}",
                    p.needs_admin,
                    portable(&p.display)
                );
            }
            None => {
                let _ = writeln!(out, "replace: none");
            }
        }
    }
}

fn dump_calls(out: &mut String, calls: &[Recorded], tmp: &str) {
    for c in calls {
        let argv: Vec<String> = c
            .argv
            .iter()
            .map(|a| {
                let a = portable(&a.replace(tmp, "$TMP"));
                if a.starts_with("$TMP") {
                    a.replace('\\', "/")
                } else {
                    a
                }
            })
            .collect();
        let _ = writeln!(out, "call: {argv:?}");
        if let Some(stdin) = &c.stdin {
            let _ = writeln!(
                out,
                "stdin: {}",
                portable(&String::from_utf8_lossy(stdin).replace(tmp, "$TMP"))
            );
        }
    }
}

fn with_repo(m: &mut Machine, github: &str, machine_path: Option<&str>) {
    let mut r: MachineRepo = m.repos()[0].clone();
    r.github = github.into();
    r.machine_path = machine_path.map(str::to_string);
    m.sd_worker_mut().unwrap().repos = vec![r];
}

fn render() -> String {
    let mut out = String::new();
    let mut linux_m = linux("w1");
    with_repo(&mut linux_m, "Some-Org/App.v2", Some("/srv/app dir"));
    let mut bad = mac("m2");
    with_repo(&mut bad, "not a repo", None);
    for (label, m) in [("mac", mac("m1")), ("linux", linux_m), ("invalid", bad)] {
        let _ = writeln!(out, "##### {label}");
        dump_steps(&mut out, &repo_steps(&m));
    }

    let rig = fix_rig(None, 0, "[]");
    let steps = repo_steps(&rig.machine);
    for id in [StepId::deploy_key(REPO), StepId::clone_repo(REPO)] {
        let step = find(&steps, &id);
        let plan = step.plan().expect("a fix to run").clone();
        let outcome = (plan.run)(&rig.fix());
        let _ = writeln!(
            out,
            "##### run {}: ok={} {}",
            id.raw(),
            outcome.ok,
            portable(&outcome.message)
        );
    }
    let tmp = rig.tmp.path().to_string_lossy().into_owned();
    dump_calls(&mut out, &rig.calls(), &tmp);

    let rig = fix_rig(None, 0, "[]");
    let steps = repo_steps(&rig.machine);
    let replace = find(&steps, &StepId::deploy_key(REPO))
        .replace
        .expect("a replace plan");
    let outcome = (replace.run)(&rig.fix());
    let _ = writeln!(
        out,
        "##### run replace: ok={} {}",
        outcome.ok,
        portable(&outcome.message)
    );
    let tmp = rig.tmp.path().to_string_lossy().into_owned();
    dump_calls(&mut out, &rig.calls(), &tmp);
    out
}

#[test]
fn the_github_repo_steps_match_the_golden() {
    let now = render();
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/src/machines/golden/repo_steps.txt"
            ),
            &now,
        )
        .unwrap();
        return;
    }
    crate::test_golden::assert_golden("repo steps", GOLDEN, &now);
}

#[test]
fn a_repo_entry_reads_as_a_github_remote() {
    use crate::code_host::{HostKind, HostRules};
    let m = mac("m1");
    let repo = &m.repos()[0];
    let url = repo.remote_url().expect("a remote");
    assert_eq!(url.clean(), "git@github.com:dtthaison/lingeva-mono.git");
    assert_eq!(repo.kind(&HostRules::default()), HostKind::Github);

    let mut bad = repo.clone();
    bad.github = "not a repo".into();
    assert!(bad.remote_url().is_none());
    assert_eq!(bad.kind(&HostRules::default()), HostKind::Github);
}

#[test]
fn every_stored_repo_still_gets_the_github_steps() {
    use crate::code_host::HostRules;
    let m = mac("m1");
    let repo = m.repos()[0].clone();
    let through = super::repo_steps::steps(&m, &repo, &HostRules::default());
    let direct = super::steps_repo::all(&m, &repo);
    let ids = |v: &[SetupStep]| v.iter().map(|s| s.id.raw().to_string()).collect::<Vec<_>>();
    assert_eq!(ids(&through), ids(&direct));
    assert_eq!(
        ids(&through),
        [
            "deploy-key:dtthaison/lingeva-mono",
            "clone:dtthaison/lingeva-mono",
            "push-refused:dtthaison/lingeva-mono"
        ]
    );
}
