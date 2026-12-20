use serde_json::{json, Value};

use super::model::*;

fn config() -> Value {
    json!({
        "phase": 0,
        "tiers": {"t2": ["**"], "t0": [], "t0NewOnly": ["changes/*.md"]},
        "size": {"t0Lines": 300, "t1Lines": 400, "t1Files": 20, "t1Commits": 3},
        "train": {"batch": 1},
        "reviewerApp": null,
        "runners": {"linux": ["github"], "windows": ["github"], "macos": ["self-hosted", "macos"], "maxJobs": 2},
    })
}

fn ready() -> DeliveryModel {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    m.finish(
        m.load_id(),
        Ok(json!({"state": "valid", "config": config()})),
    );
    m
}

#[test]
fn projects_are_listed_by_repo_once_and_those_without_one_are_left_out() {
    let mut m = DeliveryModel::default();
    m.set_projects(&json!({"projects": [
        {"name": "b", "repo": "octo/two"},
        {"name": "a", "repo": "octo/one"},
        {"name": "a2", "repo": "octo/one"},
        {"name": "c", "repo": ""},
        {"name": "d"},
    ]}));
    let repos: Vec<&str> = m.projects.iter().map(|p| p.1.as_str()).collect();
    assert_eq!(repos, vec!["octo/one", "octo/two"]);
}

#[test]
fn choosing_a_project_loads_and_a_reply_fills_the_fields() {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    assert_eq!(m.load, Load::Loading);
    assert!(!m.can_save());
    m.finish(
        m.load_id(),
        Ok(json!({"state": "valid", "config": config()})),
    );
    assert_eq!(m.load, Load::Ready);
    assert_eq!(m.paths(T2), vec!["**".to_string()]);
    assert_eq!(m.value("size.t0Lines"), json!(300));
    assert!(!m.adopting());
    m.finish(m.load_id(), Err("no daemon".into()));
    assert_eq!(m.load, Load::Failed("no daemon".into()));
}

#[test]
fn a_project_without_the_file_offers_adopting_and_a_broken_one_says_why() {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    m.finish(
        m.load_id(),
        Ok(json!({"state": "missing", "config": config()})),
    );
    m.add_path(APPROVERS, "octocat");
    assert!(m.can_adopt());
    m.finish(
        m.load_id(),
        Ok(json!({"state": "broken", "problem": "bad", "config": config()})),
    );
    assert_eq!(m.base, Base::Broken("bad".into()));
    assert!(!m.can_adopt());
}

#[test]
fn adding_and_removing_paths_makes_changes_and_undoing_them_makes_none() {
    let mut m = ready();
    assert!(m.add_path(T0, " docs/** "));
    assert!(!m.add_path(T0, "docs/**"));
    assert!(!m.add_path(T0, "  "));
    assert_eq!(m.paths(T0), vec!["docs/**".to_string()]);
    assert_eq!(
        m.changes(),
        vec![Change {
            key: T0.into(),
            value: json!(["docs/**"])
        }]
    );
    assert!(m.can_save());
    m.remove_path(T0, "docs/**");
    assert!(m.changes().is_empty());
    assert!(!m.can_save());
}

#[test]
fn numbers_must_be_whole_and_the_same_number_is_no_change() {
    let mut m = ready();
    assert!(!m.set_number("size.t0Lines", "many"));
    assert!(!m.set_number("size.t0Lines", "-1"));
    assert!(m.set_number("size.t0Lines", "300"));
    assert!(m.changes().is_empty());
    assert!(m.set_number("size.t0Lines", " 250 "));
    assert_eq!(m.value("size.t0Lines"), json!(250));
    assert_eq!(m.changes()[0].key, "size.t0Lines");
}

#[test]
fn the_reviewer_rule_can_be_cleared_with_empty_text() {
    let mut m = ready();
    m.set_reviewer("notchling-delivery[bot]");
    assert_eq!(m.value("reviewerApp"), json!("notchling-delivery[bot]"));
    m.set_reviewer("   ");
    assert!(m.changes().is_empty());
}

#[test]
fn the_phase_reads_from_the_config_and_a_pick_is_a_draft() {
    let mut m = ready();
    assert_eq!(m.phase(), 0);
    m.set_phase(1);
    assert_eq!(m.phase(), 1);
    assert_eq!(m.changes().len(), 1);
    assert_eq!(m.changes()[0].key, PHASE);
    assert_eq!(m.changes()[0].value, json!(1));
    m.set_phase(0);
    assert!(m.changes().is_empty());
    m.set_phase(9);
    assert_eq!(m.phase(), 3);
}

#[test]
fn a_lane_is_github_hosted_or_its_own_labels() {
    let mut m = ready();
    assert!(m.hosted("linux"));
    assert!(!m.hosted("macos"));
    m.set_hosted("linux", false, &[]);
    assert_eq!(m.paths("runners.linux"), vec!["self-hosted", "linux"]);
    assert!(!m.hosted("linux"));
    m.set_hosted("linux", false, &["m1".to_string()]);
    assert_eq!(m.paths("runners.linux"), vec!["m1"]);
    m.set_hosted("linux", true, &[]);
    assert!(m.changes().is_empty());
}

#[test]
fn saving_opens_a_pull_request_and_clears_the_draft_but_a_failure_keeps_it() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let job = m.begin_propose(false).expect("job");
    assert_eq!(job.project, "octo/hello");
    m.landed(job.id, Err("not set up".into()));
    assert_eq!(m.saved, Saved::Failed("not set up".into()));
    assert!(m.can_save());
    let job = m.begin_propose(false).expect("job");
    m.landed(
        job.id,
        Ok(json!({"pull": {"number": 9, "url": "https://github.com/octo/hello/pull/9"}})),
    );
    assert_eq!(
        m.saved,
        Saved::Opened {
            number: 9,
            url: "https://github.com/octo/hello/pull/9".into()
        }
    );
    assert!(m.changes().is_empty());
    m.add_path(T0, "x/**");
    assert_eq!(m.saved, Saved::No);
    m.discard();
    assert!(m.changes().is_empty());
}

#[test]
fn another_project_starts_clean() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    m.choose("octo/other");
    assert_eq!(m.load, Load::Loading);
    assert!(m.changes().is_empty());
    assert_eq!(m.paths(T0), Vec::<String>::new());
}

#[test]
fn a_number_that_does_not_parse_is_marked_and_blocks_saving_until_fixed() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    assert!(m.can_save());
    assert!(!m.set_number("size.t1Files", "x"));
    assert!(m.is_bad("size.t1Files"));
    assert!(!m.can_save());
    assert!(m.set_number("size.t1Files", "20"));
    assert!(!m.is_bad("size.t1Files"));
    assert!(m.can_save());
}

#[test]
fn a_preview_is_asked_for_only_with_changes_and_a_stale_reply_is_dropped() {
    let mut m = ready();
    assert!(m.begin_preview().is_none());
    assert_eq!(m.preview, Preview::Idle);
    m.add_path(T0, "docs/**");
    let first = m.begin_preview().expect("job");
    assert_eq!(first.project, "octo/hello");
    assert_eq!(m.preview, Preview::Checking);
    m.add_path(T0, "more/**");
    let second = m.begin_preview().expect("job");
    m.finish_preview(first.id, Err("late".into()));
    assert_eq!(m.preview, Preview::Checking);
    m.finish_preview(
        second.id,
        Ok(json!({"changes": [
            {"key": "tiers.t0", "from": [], "to": ["docs/**", "more/**"]},
            {"nope": 1},
        ]})),
    );
    assert_eq!(
        m.preview,
        Preview::Ready(vec![Line {
            key: "tiers.t0".into(),
            from: json!([]),
            to: json!(["docs/**", "more/**"]),
        }])
    );
    assert_eq!(show(&json!(["a", "b"])), "a, b");
    assert_eq!(show(&Value::Null), "");
    assert_eq!(show(&json!(3)), "3");
}

#[test]
fn a_refused_preview_blocks_saving() {
    let mut m = ready();
    m.set_number("train.batch", "9");
    let job = m.begin_preview().expect("job");
    m.finish_preview(job.id, Err("train.batch is above maxBatch".into()));
    assert!(!m.can_save());
    m.discard();
    assert_eq!(m.preview, Preview::Idle);
}

#[test]
fn adopting_sends_the_draft_or_one_default_so_the_file_gets_made() {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    m.finish(
        m.load_id(),
        Ok(json!({"state": "missing", "config": config()})),
    );
    let changes = m.adopt_changes();
    assert_eq!(
        changes,
        vec![Change {
            key: ADOPT_KEY.into(),
            value: json!(300)
        }]
    );
    m.add_path(T0, "docs/**");
    assert_eq!(m.adopt_changes()[0].key, T0);
}

#[test]
fn an_already_proposed_change_is_said_so_and_other_failures_keep_their_words() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let id = m.begin_propose(false).expect("job").id;
    m.landed_failure(id, "proposed", Some(&json!({"reason": "already_proposed"})));
    assert_eq!(m.saved, Saved::Already);
    assert!(m.can_save());
    let id = m.begin_propose(false).expect("job").id;
    m.landed_failure(id, "no key", Some(&json!({"reason": "vault_off"})));
    assert_eq!(m.saved, Saved::Failed("no key".into()));
    let id = m.begin_propose(false).expect("job").id;
    m.landed_failure(id, "down", None);
    assert_eq!(m.saved, Saved::Failed("down".into()));
}

#[test]
fn status_and_metrics_replies_give_the_same_numbers_and_none_is_empty() {
    let snapshot = json!({
        "at": 1000, "days": 30, "complete": true,
        "metrics": {"merged": 12, "mainRed": {"count": 2, "shas": []},
            "flake": {"rate": 0.25}, "followUps": {"rate": null}},
    });
    let mut m = ready();
    let project = m.begin_health().expect("project");
    assert_eq!(m.health, Health::Loading);
    m.finish_health(
        &project,
        Ok(json!({"projects": [{"last": snapshot}]})),
        false,
    );
    let want = Numbers {
        at: 1000,
        days: 30,
        merged: 12,
        main_red: 2,
        flake_rate: Some(0.25),
        follow_up_rate: None,
        complete: true,
    };
    assert_eq!(m.health, Health::Ready(want.clone()));
    m.finish_health(&project, Ok(json!({"projects": [snapshot]})), true);
    assert_eq!(m.health, Health::Ready(want));
    m.finish_health(&project, Ok(json!({"projects": [{"last": null}]})), false);
    assert_eq!(m.health, Health::Empty);
    m.finish_health(&project, Err("down".into()), false);
    assert_eq!(m.health, Health::Failed("down".into()));
    let late = Ask {
        id: project.id,
        project: "octo/other".into(),
    };
    m.finish_health(&late, Err("late".into()), false);
    assert_eq!(m.health, Health::Failed("down".into()));
}

#[test]
fn the_train_row_counts_what_is_held_and_ejected() {
    let mut m = ready();
    let ask = m.begin_train().expect("project");
    m.finish_train(
        &ask,
        Ok(json!({"on": true, "projects": [{
            "landed": 4,
            "held": {"project": false, "prs": [{"pr": 1, "reason": "x"}]},
            "ejected": [{"pr": 2, "reason": "y"}, {"pr": 3, "reason": "z"}],
        }]})),
    );
    assert_eq!(
        m.train,
        Some(Train {
            on: true,
            landed: 4,
            held: 1,
            ejected: 2
        })
    );
    m.finish_train(&ask, Ok(json!({"on": false, "projects": []})));
    assert_eq!(m.train, Some(Train::default()));
    m.finish_train(&ask, Err("down".into()));
    assert_eq!(m.train, None);
}

fn adopting() -> DeliveryModel {
    let mut m = DeliveryModel::default();
    m.choose("octo/hello");
    m.finish(
        m.load_id(),
        Ok(json!({"state": "missing", "config": config()})),
    );
    m
}

#[test]
fn a_reload_keeps_the_unsaved_draft_and_drops_what_the_file_now_says() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    m.add_path(T2, "x/**");
    let load = m.begin_load().expect("project");
    let mut now = config();
    now["tiers"]["t2"] = json!(["**", "x/**"]);
    m.finish(load.id, Ok(json!({"state": "valid", "config": now})));
    assert_eq!(m.paths(T0), vec!["docs/**".to_string()]);
    assert_eq!(m.changes().len(), 1);
    assert_eq!(m.changes()[0].key, T0);
}

#[test]
fn an_older_load_reply_is_dropped_even_after_going_away_and_back() {
    let mut m = ready();
    m.choose("octo/other");
    let first = m.load_id();
    m.choose("octo/hello");
    let second = m.load_id();
    assert_ne!(first, second);
    m.finish(first, Ok(json!({"state": "valid", "config": config()})));
    assert_eq!(m.load, Load::Loading);
    m.finish(second, Err("down".into()));
    assert_eq!(m.load, Load::Failed("down".into()));
}

#[test]
fn adopting_needs_an_approver_and_whole_numbers() {
    let mut m = adopting();
    assert!(!m.can_adopt());
    assert!(m.begin_propose(true).is_none());
    m.add_path(APPROVERS, "octocat");
    assert!(m.can_adopt());
    m.set_number("size.t1Files", "x");
    assert!(!m.can_adopt());
    assert!(m.begin_propose(true).is_none());
    m.set_number("size.t1Files", "20");
    assert!(m.can_adopt());
    let job = m.begin_propose(true).expect("job");
    assert_eq!(job.changes[0].key, APPROVERS);
    assert_eq!(job.changes[0].value, json!(["octocat"]));
    assert!(!m.can_adopt());
    assert!(m.begin_propose(true).is_none());
}

#[test]
fn adopting_is_closed_once_a_pull_request_is_open_or_already_proposed() {
    let mut m = adopting();
    m.add_path(APPROVERS, "octocat");
    let id = m.begin_propose(true).expect("job").id;
    m.landed_failure(id, "x", Some(&json!({"reason": "already_proposed"})));
    assert_eq!(m.saved, Saved::Already);
    assert!(!m.can_adopt());
    assert!(m.begin_propose(true).is_none());
}

#[test]
fn a_second_proposal_waits_for_the_first() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let job = m.begin_propose(false).expect("job");
    assert!(m.proposing());
    assert!(!m.can_save());
    assert!(m.begin_propose(false).is_none());
    m.landed(job.id, Err("down".into()));
    assert!(!m.proposing());
    assert!(m.begin_propose(false).is_some());
}

#[test]
fn a_late_proposal_reply_does_not_touch_another_project() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let job = m.begin_propose(false).expect("job");
    m.choose("octo/other");
    m.finish(
        m.load_id(),
        Ok(json!({"state": "valid", "config": config()})),
    );
    m.add_path(T2, "x/**");
    m.landed(
        job.id,
        Ok(json!({"pull": {"number": 9, "url": "https://github.com/octo/hello/pull/9"}})),
    );
    assert_eq!(m.saved, Saved::No);
    assert!(!m.proposing());
    assert_eq!(m.paths(T2), vec!["**".to_string(), "x/**".to_string()]);
    m.landed_failure(job.id, "late", None);
    assert_eq!(m.saved, Saved::No);
}

#[test]
fn an_edit_made_while_proposing_survives_the_reply() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let job = m.begin_propose(false).expect("job");
    m.add_path(T2, "later/**");
    m.add_path(T0, "more/**");
    m.landed(
        job.id,
        Ok(json!({"pull": {"number": 9, "url": "https://github.com/octo/hello/pull/9"}})),
    );
    let keys: Vec<String> = m.changes().into_iter().map(|c| c.key).collect();
    assert_eq!(keys, vec![T0.to_string(), T2.to_string()]);
    assert_eq!(
        m.paths(T0),
        vec!["docs/**".to_string(), "more/**".to_string()]
    );
}

#[test]
fn an_older_status_or_train_reply_is_dropped_after_a_newer_ask() {
    let mut m = ready();
    let old = m.begin_health().expect("project");
    let new = m.begin_health().expect("project");
    m.finish_health(&new, Err("fresh".into()), true);
    m.finish_health(&old, Err("stale".into()), false);
    assert_eq!(m.health, Health::Failed("fresh".into()));
    let old = m.begin_train().expect("project");
    let new = m.begin_train().expect("project");
    m.finish_train(&new, Ok(json!({"on": true, "projects": []})));
    m.finish_train(&old, Err("stale".into()));
    assert_eq!(
        m.train,
        Some(Train {
            on: true,
            ..Train::default()
        })
    );
}

#[test]
fn measuring_waits_while_a_reading_is_under_way() {
    let mut m = ready();
    assert!(m.can_measure());
    let ask = m.begin_health().expect("project");
    assert!(!m.can_measure());
    m.finish_health(&ask, Err("down".into()), false);
    assert!(m.can_measure());
    let mut idle = DeliveryModel::default();
    assert!(!idle.can_measure());
    idle.choose("octo/hello");
    assert!(!idle.can_measure());
}

#[test]
fn a_failed_train_switch_is_kept_for_its_project_only() {
    let mut m = ready();
    let ask = m.begin_train().expect("project");
    m.train_toggled(&ask, Err("no daemon".into()));
    assert_eq!(m.train_failed.as_deref(), Some("no daemon"));
    m.train_toggled(&ask, Ok(json!({})));
    assert_eq!(m.train_failed, None);
    m.train_toggled(&ask, Err("again".into()));
    m.choose("octo/other");
    assert_eq!(m.train_failed, None);
    m.train_toggled(&ask, Err("late".into()));
    assert_eq!(m.train_failed, None);
}

#[test]
fn a_failed_project_list_is_kept_as_the_reason_and_cleared_by_a_good_one() {
    let mut m = DeliveryModel::default();
    m.projects_failed("The daemon isn't running");
    assert_eq!(m.load, Load::Failed("The daemon isn't running".into()));
    assert!(m.projects.is_empty());
    m.set_projects(&json!({"projects": []}));
    assert_eq!(m.load, Load::Idle);
}

#[test]
fn an_older_train_switch_reply_is_dropped_after_a_newer_one() {
    let mut m = ready();
    let older = m.begin_train().expect("project");
    let newer = m.begin_train().expect("project");
    m.train_toggled(&newer, Ok(json!({})));
    assert_eq!(m.train_failed, None);
    m.train_toggled(&older, Err("old failure".into()));
    assert_eq!(m.train_failed, None);
}

#[test]
fn a_preview_reply_for_the_project_left_is_dropped() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let job = m.begin_preview().expect("job");
    m.choose("octo/other");
    m.finish(
        m.load_id(),
        Ok(json!({"state": "valid", "config": config()})),
    );
    m.finish_preview(job.id, Err("belongs to the first project".into()));
    assert_eq!(m.preview, Preview::Idle);
}

#[test]
fn a_number_being_retyped_keeps_the_editors_own_text() {
    let mut m = ready();
    assert_eq!(m.editable_text("size.t0Lines"), Some("300".to_string()));
    m.set_number("size.t0Lines", "");
    assert_eq!(m.editable_text("size.t0Lines"), None);
    m.set_number("size.t0Lines", "250");
    assert_eq!(m.editable_text("size.t0Lines"), Some("250".to_string()));
}

#[test]
fn adopting_waits_for_a_failed_or_running_check() {
    let mut m = adopting();
    m.add_path(APPROVERS, "octocat");
    assert!(m.can_adopt());
    let job = m.begin_preview().expect("job");
    assert_eq!(m.preview, Preview::Checking);
    assert!(!m.can_adopt());
    m.finish_preview(job.id, Err("approvers: bad login".into()));
    assert!(!m.can_adopt());
    assert!(m.begin_propose(true).is_none());
    m.finish_preview(job.id, Ok(json!({"changes": []})));
    assert!(m.can_adopt());
}

#[test]
fn editing_a_project_without_the_file_checks_nothing_until_it_has_an_approver() {
    let mut m = adopting();
    m.set_number("size.t0Lines", "250");
    assert!(m.begin_preview().is_none());
    assert_eq!(m.preview, Preview::Idle);
    m.add_path(APPROVERS, "octocat");
    let job = m.begin_preview().expect("job");
    assert!(job.changes.iter().any(|c| c.key == APPROVERS));
}

#[test]
fn approvers_are_one_per_login_whatever_the_case() {
    let mut m = adopting();
    assert!(m.add_path(APPROVERS, "octocat"));
    assert!(!m.add_path(APPROVERS, "Octocat"));
    assert_eq!(m.paths(APPROVERS), vec!["octocat".to_string()]);
    let mut paths = ready();
    assert!(paths.add_path(T0, "docs/**"));
    assert!(paths.add_path(T0, "Docs/**"));
}

#[test]
fn an_opened_pull_request_clears_the_old_preview_and_discard_waits_for_it() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    assert!(m.can_discard());
    let job = m.begin_preview().expect("job");
    m.finish_preview(
        job.id,
        Ok(json!({"changes": [{"key": T0, "from": [], "to": ["docs/**"]}]})),
    );
    let proposal = m.begin_propose(false).expect("job");
    assert!(!m.can_discard());
    m.landed(
        proposal.id,
        Ok(json!({"pull": {"number": 4, "url": "https://github.com/octo/hello/pull/4"}})),
    );
    assert!(m.changes().is_empty());
    assert_eq!(m.preview, Preview::Idle);
    assert!(!m.can_discard());
}

#[test]
fn a_proposal_reply_for_a_project_left_is_not_current() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let job = m.begin_propose(false).expect("job");
    assert!(m.propose_current(job.id));
    m.choose("octo/other");
    assert!(!m.propose_current(job.id));
}

#[test]
fn a_preview_reply_still_in_flight_is_dropped_after_discard() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let job = m.begin_preview().expect("job");
    m.discard();
    assert_eq!(m.preview, Preview::Idle);
    m.finish_preview(job.id, Err("late".into()));
    assert_eq!(m.preview, Preview::Idle);
    m.finish_preview(
        job.id,
        Ok(json!({"changes": [{"key": T0, "from": [], "to": ["docs/**"]}]})),
    );
    assert_eq!(m.preview, Preview::Idle);
}

#[test]
fn a_preview_reply_still_in_flight_is_dropped_once_a_reload_leaves_nothing_changed() {
    let mut m = ready();
    m.add_path(T0, "docs/**");
    let job = m.begin_preview().expect("job");
    let load = m.begin_load().expect("project");
    let mut now = config();
    now["tiers"]["t0"] = json!(["docs/**"]);
    m.finish(load.id, Ok(json!({"state": "valid", "config": now})));
    assert!(m.changes().is_empty());
    assert_eq!(m.preview, Preview::Idle);
    m.finish_preview(job.id, Err("late".into()));
    assert_eq!(m.preview, Preview::Idle);
}

#[test]
fn edits_on_a_project_without_the_file_ask_for_an_approver_first() {
    let mut m = adopting();
    assert!(!m.needs_approver());
    m.set_number("size.t0Lines", "250");
    assert!(m.needs_approver());
    assert!(m.begin_preview().is_none());
    m.add_path(APPROVERS, "octocat");
    assert!(!m.needs_approver());
    let mut valid = ready();
    valid.set_number("size.t0Lines", "250");
    assert!(!valid.needs_approver());
}

#[test]
fn the_release_switch_is_read_toggled_and_an_older_reply_is_dropped() {
    let mut m = ready();
    assert_eq!(m.release, None);
    let first = m.begin_release();
    m.finish_release(first, Ok(json!({"switchOn": true, "records": []})));
    assert_eq!(m.release, Some(true));
    let old = m.begin_release();
    let newer = m.begin_release();
    m.finish_release(old, Ok(json!({"switchOn": false})));
    assert_eq!(m.release, Some(true));
    assert!(!m.release_toggled(old, Err("late".into())));
    assert!(m.release_toggled(newer, Err("no daemon".into())));
    assert_eq!(m.release_failed.as_deref(), Some("no daemon"));
    assert!(m.release_toggled(newer, Ok(json!({"on": false}))));
    assert_eq!(m.release_failed, None);
    let last = m.begin_release();
    m.finish_release(last, Err("down".into()));
    assert_eq!(m.release, None);
}
