use super::action::hash;
use super::apply::apply;
use super::check::{check, resolve, rule_status, Choice};
use super::manifest::Manifest;
use super::model::{Cell, Profile, Role};
use super::plan::{plan, ID_RULE};
use super::render::VERSION_TAG;
use super::tests::*;
use crate::catalog::Tool;

const V1_TAG: &str = "notchling-cost v1";

fn v1_world(tag: &str, extra: &str) -> (Rig, Manifest, String) {
    let rig = Rig::new(tag).claude();
    let (have, probe, empty) = (avail(), Fake::all(), Manifest::default());
    let applied = {
        let e = env(&rig, &have, &probe, &empty);
        apply(&e, &plan(&e, &Profile::default(), &everything()), 1)
    };
    let path = rig.rule("notchling-cost.md");
    let v1 = rig
        .read(&path)
        .replace(VERSION_TAG, V1_TAG)
        .lines()
        .map(|l| {
            if l.starts_with("| ") && !l.starts_with("| Role") {
                let cells: Vec<&str> = l.split(" | ").take(2).collect();
                format!(
                    "{} | notchling-builder | opus | medium |",
                    cells.join(" | ")
                )
            } else if l.starts_with("- After two failures") {
                format!("{l}\n- Old v1 line: use opus for every build.")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let extra = if extra.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\n## Your own rules, kept from notchling-cost.md\n\n{}\n",
            extra.trim()
        )
    };
    let mut manifest = applied.manifest.clone();
    let mut entry = manifest.get(ID_RULE).cloned().expect("rule entry");
    entry.hash = Some(hash(&v1));
    manifest.put(entry);
    rig.write(&path, &format!("{v1}{extra}"));
    (rig, manifest, v1)
}

fn assert_only_the_own_line(text: &str, line: &str) {
    let kept = format!("\n## Your own rules, kept from notchling-cost.md\n\n{line}\n");
    assert!(text.ends_with(&kept), "{text}");
    assert_eq!(text.matches("Your own rules").count(), 1);
    let before = &text[..text.len() - kept.len()];
    assert!(!before.contains(line));
    assert!(!text.contains("opus"));
    assert!(!text.contains("Old v1 line"));
    assert!(!text.contains(V1_TAG));
}

fn rule_row(rig: &Rig, manifest: &Manifest, profile: &Profile) -> &'static str {
    let (have, probe) = (avail(), Fake::all());
    let rows = check(&env(rig, &have, &probe, manifest), profile);
    rule_status(&rows)
}

#[test]
fn a_v1_file_nobody_edited_reads_out_of_date_and_update_writes_v2() {
    let (rig, manifest, _) = v1_world("v1-plain", "");
    let profile = Profile::default();
    assert_eq!(rule_row(&rig, &manifest, &profile), "out_of_date");
    let (have, probe) = (avail(), Fake::all());
    let e = env(&rig, &have, &probe, &manifest);
    let out = resolve(&e, &profile, ID_RULE, Choice::Restore, 5).expect("update");
    assert!(out.applied.as_ref().is_some_and(|a| !a.failed()));
    let text = rig.read(&rig.rule("notchling-cost.md"));
    assert!(text.contains(VERSION_TAG));
    assert!(!text.contains(V1_TAG));
    assert!(!text.contains("opus | medium"));
    assert!(!text.contains("Your own rules"));
    assert!(out.profile.imports.is_empty());
    assert_eq!(
        rule_row(
            &rig,
            &out.applied.as_ref().expect("applied").manifest,
            &profile
        ),
        "up_to_date"
    );
}

#[test]
fn an_edited_v1_file_stays_edited_and_update_keeps_the_extra_lines_with_a_backup() {
    let (rig, manifest, _) = v1_world("v1-edited", "- Always say hello first.");
    let profile = Profile::default();
    assert_eq!(rule_row(&rig, &manifest, &profile), "edited");
    let (have, probe) = (avail(), Fake::all());
    let e = env(&rig, &have, &probe, &manifest);
    let out = resolve(&e, &profile, ID_RULE, Choice::Restore, 6).expect("update");
    let applied = out.applied.as_ref().expect("applied");
    assert!(!applied.failed());
    let result = applied
        .results
        .iter()
        .find(|r| r.id == ID_RULE)
        .expect("row");
    let backup = result.backup.clone().expect("a backup");
    assert!(rig.read(&backup).contains("Always say hello first."));
    let text = rig.read(&rig.rule("notchling-cost.md"));
    assert!(text.contains(VERSION_TAG));
    assert_only_the_own_line(&text, "- Always say hello first.");
    assert!(!text.contains("opus | medium"));
    assert_eq!(text.matches("- One task per builder").count(), 1);
    assert_eq!(text.matches("- At most").count(), 1);
    assert_eq!(
        out.profile.cell(Role::Code, Tool::Claude),
        Profile::default().cell(Role::Code, Tool::Claude)
    );
    assert!(out.profile.picks.is_empty());
    let again = resolve(
        &env(&rig, &have, &probe, &applied.manifest),
        &out.profile,
        ID_RULE,
        Choice::Restore,
        7,
    )
    .expect("again");
    let second = rig.read(&rig.rule("notchling-cost.md"));
    assert_eq!(second, text);
    assert_eq!(
        again
            .profile
            .imports
            .iter()
            .map(|i| i.kept.len())
            .sum::<usize>(),
        out.profile
            .imports
            .iter()
            .map(|i| i.kept.len())
            .sum::<usize>()
    );
}

#[test]
fn a_line_the_user_deleted_from_the_kept_rules_does_not_come_back() {
    let (rig, manifest, _) = v1_world("v1-deleted", "- Always say hello first.\n- Never say bye.");
    let (have, probe) = (avail(), Fake::all());
    let first = resolve(
        &env(&rig, &have, &probe, &manifest),
        &Profile::default(),
        ID_RULE,
        Choice::Restore,
        6,
    )
    .expect("update");
    let applied = first.applied.as_ref().expect("applied");
    let path = rig.rule("notchling-cost.md");
    let text = rig.read(&path);
    assert!(text.contains("- Never say bye."));
    rig.write(&path, &text.replace("- Never say bye.\n", ""));
    let second = resolve(
        &env(&rig, &have, &probe, &applied.manifest),
        &first.profile,
        ID_RULE,
        Choice::Restore,
        7,
    )
    .expect("again");
    let now = rig.read(&path);
    assert!(now.contains("- Always say hello first."));
    assert!(!now.contains("Never say bye"));
    assert!(!second
        .profile
        .imports
        .iter()
        .any(|i| i.kept.iter().any(|l| l.contains("Never say bye"))));
}

#[test]
fn a_user_line_that_starts_like_a_generated_one_is_kept() {
    let (rig, manifest, _) = v1_world("v1-lookalike", "- At most five builders, my way.");
    let (have, probe) = (avail(), Fake::all());
    let out = resolve(
        &env(&rig, &have, &probe, &manifest),
        &Profile::default(),
        ID_RULE,
        Choice::Restore,
        6,
    )
    .expect("update");
    let text = rig.read(&rig.rule("notchling-cost.md"));
    assert!(text.contains(
        "## Your own rules, kept from notchling-cost.md\n\n- At most five builders, my way.\n"
    ));
    assert!(!out.profile.imports.is_empty());
}

#[test]
fn keep_on_an_edited_v1_file_still_imports_its_old_picks() {
    let (rig, manifest, _) = v1_world("v1-keep", "- mine");
    let (have, probe) = (avail(), Fake::all());
    let e = env(&rig, &have, &probe, &manifest);
    let kept = resolve(&e, &Profile::default(), ID_RULE, Choice::Keep, 8).expect("keep");
    let cell = kept.profile.cell(Role::Code, Tool::Claude);
    assert_eq!(cell, Some(Cell::new("opus", "medium")));
    assert_eq!(rule_row(&rig, &kept.manifest, &kept.profile), "kept");
}

#[test]
fn a_kept_v1_file_reads_kept_and_update_writes_the_current_version() {
    let (rig, manifest, _) = v1_world("v1-kept-update", "- Always say hello first.");
    let profile = Profile::default();
    let (have, probe) = (avail(), Fake::all());
    let kept = resolve(
        &env(&rig, &have, &probe, &manifest),
        &profile,
        ID_RULE,
        Choice::Keep,
        8,
    )
    .expect("keep");
    assert_eq!(rule_row(&rig, &kept.manifest, &kept.profile), "kept");
    let out = resolve(
        &env(&rig, &have, &probe, &kept.manifest),
        &kept.profile,
        ID_RULE,
        Choice::Restore,
        9,
    )
    .expect("update");
    assert!(out.applied.as_ref().is_some_and(|a| !a.failed()));
    let text = rig.read(&rig.rule("notchling-cost.md"));
    assert!(text.contains(VERSION_TAG));
    assert!(!text.contains(V1_TAG));
    assert_only_the_own_line(&text, "- Always say hello first.");
    assert_eq!(
        rule_row(
            &rig,
            &out.applied.as_ref().expect("applied").manifest,
            &out.profile
        ),
        "up_to_date"
    );
}

#[test]
fn the_status_names_each_state_of_the_rule_file() {
    let rig = Rig::new("status").claude();
    let (have, probe, empty) = (avail(), Fake::all(), Manifest::default());
    let profile = Profile::default();
    let applied = {
        let e = env(&rig, &have, &probe, &empty);
        apply(&e, &plan(&e, &profile, &everything()), 1)
    };
    assert_eq!(rule_row(&rig, &applied.manifest, &profile), "up_to_date");
    let path = rig.rule("notchling-cost.md");
    let good = rig.read(&path);
    rig.write(&path, &format!("{good}\n- mine\n"));
    assert_eq!(rule_row(&rig, &applied.manifest, &profile), "edited");
    rig.write(&path, &good);
    let mut changed = profile.clone();
    changed.delegation = vec![Tool::Codex];
    assert_eq!(rule_row(&rig, &applied.manifest, &changed), "out_of_date");
    std::fs::remove_file(&path).expect("remove");
    assert_eq!(rule_row(&rig, &applied.manifest, &profile), "out_of_date");
    assert_eq!(rule_status(&[]), "not_installed");
}
