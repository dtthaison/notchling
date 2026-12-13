use super::editors::Key;
use super::forms::{AddField, JobField, RepoField};
use super::parity_fixtures::Operation;
use gpui::{px, App, Entity, TestAppContext, VisualTestContext, Window};
use notchling_engine::machines::engine_plan::PlanKind;
use notchling_engine::machines::registry::AdminAccess;
use notchling_engine::machines::runner::OFF;
use notchling_engine::machines::step::StepId;
use Operation::*;

use super::browse::Filter;
use super::model::Sheet;
use super::model_tests::{mac, with_job};
use super::parity_fixtures::{open, open_at, Fixture};
use super::view::MachinesView;

#[derive(Clone, Copy, Debug)]
enum Confirmation {
    Direct,
    Plan,
    Destructive,
}

fn issue(verb: &str, flags: &[&str]) -> Operation {
    Issue(
        [verb, "1", "-R", "me/app"]
            .into_iter()
            .chain(flags.iter().copied())
            .map(str::to_owned)
            .collect(),
    )
}

fn requeue(label: &str) -> Operation {
    issue(
        "edit",
        &["--add-label", "sd:queued", "--remove-label", label],
    )
}

fn reply(text: &str, label: &str) -> Vec<Operation> {
    vec![
        issue("comment", &["--body", &format!("notchling: {text}")]),
        requeue(label),
    ]
}

type Effect = fn(&MachinesView, &Window, &App) -> bool;
enum Expected {
    Local(Effect),
    Dispatch(fn() -> Vec<Operation>),
    Both(Effect, fn() -> Vec<Operation>),
}
use Expected::*;

struct Action {
    original: &'static str,
    destination: &'static str,
    required: Fixture,
    selector: &'static str,
    effect: Expected,
    confirmation: Confirmation,
    disabled: &'static str,
}

macro_rules! actions {
    ($(($old:literal, $new:literal, $state:ident, $control:literal, $effect:expr, $confirm:ident, $disabled:literal)),+ $(,)?) => {
        const ACTIONS: &[Action] = &[$(Action {
            original: $old, destination: $new, required: Fixture::$state, selector: $control,
            effect: $effect, confirmation: Confirmation::$confirm, disabled: $disabled,
        }),+];
    };
}

fn plan(v: &MachinesView, machine: &str, kind: PlanKind) -> bool {
    matches!(v.model.sheet(), Some(Sheet::Fix(p)) if p.plan.machine == machine && p.plan.kind == kind)
}

fn admin_is(v: &MachinesView, access: AdminAccess) -> bool {
    v.model.machine("m1").is_some_and(|m| m.admin() == access)
}

#[rustfmt::skip]
actions![
    ("Cluster request", "add_to_overlay", ClusterRequest, "add-to-again", Local(|v, _, _| v.add_to.epoch == 2), Direct, "refused only"),
    ("Cluster request", "add_to_overlay", ClusterRequest, "add-to-close", Local(|v, _, _| !v.add_to_open()), Direct, "always available"),
    ("Tabs", "sidebar", Machine, "worker-jobs", Local(|v, _, _| v.filter == Filter::Jobs), Direct, "always available"),
    ("Tabs", "sidebar", Jobs, "all-machines", Local(|v, _, _| v.filter == Filter::All), Direct, "always available"),
    ("Tabs", "top_bar", Machine, "refresh", Dispatch(|| vec![Refresh]), Direct, "acting off"),
    ("Machines", "top_bar", Machine, "add-machine", Local(|v, _, _| matches!(v.model.sheet(), Some(Sheet::Add(_)))), Direct, "add_block"),
    ("Machines", "empty", Empty, "add-first-machine", Local(|v, _, _| matches!(v.model.sheet(), Some(Sheet::Add(_)))), Direct, "add_block"),
    ("Machines", "banners", Unreadable, "check-again", Dispatch(|| vec![Refresh]), Direct, "unreadable only"),
    ("Machines", "banners", Machine, "dismiss-migration", Local(|v, _, _| v.model.migration_note.is_none()), Direct, "migration only"),
    ("Machines", "banners", Machine, "rename-secrets", Dispatch(|| vec![Rename("sd-worker-m1".into(), "m1-github-issues".into())]), Direct, "legacy names only"),
    ("Machines", "banners", Machine, "update-offer", Local(|v, _, _| plan(v, "", PlanKind::Update("claude-worker".into()))), Plan, "busy"),
    ("Machine", "administration", Machine, "admin-m1-root-ssh", Both(|v, _, _| admin_is(v, AdminAccess::RootSsh), || vec![Save]), Direct, "always available"),
    ("Machine", "administration", RootSsh, "admin-m1-sudo", Both(|v, _, _| admin_is(v, AdminAccess::Sudo), || vec![Save]), Direct, "always available"),
    ("Machine", "card_header", Machine, "check-m1", Dispatch(|| vec![Check("m1".into())]), Direct, "busy or acting off"),
    ("Machine", "card_header", Machine, "set-up-all-m1", Local(|v, _, _| plan(v, "m1", PlanKind::SetUpAll)), Plan, "busy or acting off"),
    ("Machine", "card_header", Machine, "machine-more", Local(|v, _, _| v.more.as_deref() == Some("m1")), Direct, "always available"),
    ("Machine", "more_menu", More, "remove-m1", Local(|v, _, _| matches!(v.confirming, Some(super::view::Confirming::Remove(_)))), Destructive, "confirmation required"),
    ("Machine", "node_row", Machine, "cluster-node-m1", Both(|v, _, _| v.model.machine("m1").is_some_and(|m| m.node.is_some()), || vec![Save, Check("m1".into())]), Direct, "busy or registry unreadable"),
    ("Machine", "node_row", Joining, "join-cluster-m1", Both(|v, _, _| plan(v,"m1",PlanKind::SetUpAll) && v.model.machine("m1").is_some_and(|m| m.node.is_some()), || vec![Save]), Plan, "busy or registry unreadable"),
    ("Machine", "node_row", Machine, "add-to-cluster-m1", Local(|v, _, _| v.add_to_open()), Direct, "busy, unreadable or already open"),
    ("Machine", "step_action", Machine, "set-up-m1-stays-awake", Local(|v, _, _| plan(v,"m1",PlanKind::Fix(StepId::STAYS_AWAKE))), Plan, "busy or acting off"),
    ("Machine", "step_action", Machine, "replace-key", Local(|v, _, _| plan(v,"m1",PlanKind::Replace(StepId::deploy_key("me/app")))), Plan, "busy, acting off or not offered"),
    ("Machine", "step_action", Machine, "how-to-m1-reachable", Local(|v, _, _| v.how_to.contains_key("m1")), Direct, "failed manual step only"),
    ("Machine", "step_action", HowToOpen, "how-to-m1-reachable", Local(|v, _, _| !v.how_to.contains_key("m1")), Direct, "open instructions only"),
    ("Machine", "secrets", Secrets, "send-again", Local(|v, _, _| plan(v,"m1",PlanKind::SendAgain(v.model.secret_rows(&with_job(mac("m1")))[1].usage.clone()))), Plan, "entry missing, busy or acting off"),
    ("Machine", "secrets", Machine, "renew", Dispatch(|| vec![Renew("m1-github-issues".into())]), Direct, "usage only"),
    ("Machine", "log", Machine, "log-toggle", Local(|v, _, _| !v.log_open.is_empty()), Direct, "empty log"),
    ("Add", "add_field", Adding, "add-field-Name", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Add(AddField::Name))), Direct, "draft only"),
    ("Add", "add_field", Adding, "add-field-Host", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Add(AddField::Host))), Direct, "draft only"),
    ("Add", "add_field", Adding, "add-field-User", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Add(AddField::User))), Direct, "draft only"),
    ("Add", "add_sheet", Draft, "add-check", Both(|v, _, _| matches!(v.model.sheet(), Some(Sheet::Add(f)) if f.check.as_ref().is_some_and(|c| c.inputs == f.inputs())), || vec![DraftCheckFor(vec!["m3".into(), "m3.test".into(), "agent".into()])]), Direct, "invalid, unreadable or checking"),
    ("Add", "add_sheet", Adding, "add-close", Local(|v, _, _| v.model.sheet().is_none()), Direct, "always available"),
    ("Fix", "fix_sheet", Fix, "fix-password", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Password)), Direct, "password required only"),
    ("Fix", "fix_sheet", Fix, "fix-vault-use", Local(|v, _, _| v.model.vault_pick.is_open()), Direct, "password required only"),
    ("Fix", "fix_sheet", Fix, "fix-close", Local(|v, _, _| v.model.sheet().is_none()), Direct, "always available"),
    ("Jobs", "running_switch", Jobs, "running-m1", Local(|v, _, _| plan(v,"m1",PlanKind::Running(false))), Plan, "busy, blocked or unknown"),
    ("Jobs", "job_card", Jobs, "edit-job-m1", Local(|v, _, _| matches!(v.model.sheet(), Some(Sheet::Job(_)))), Direct, "existing job only"),
    ("Jobs", "job_card", NoJob, "add-job-m2", Local(|v, _, _| matches!(v.model.sheet(), Some(Sheet::Job(_)))), Direct, "no job only"),
    ("Job editor", "repo_fields", Editing, "job-field-0-Github", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Job(JobField::Repo(0, RepoField::Github)))), Direct, "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-LocalPath", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Job(JobField::Repo(0, RepoField::LocalPath)))), Direct, "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-CheckCommand", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Job(JobField::Repo(0, RepoField::CheckCommand)))), Direct, "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-MachinePath", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Job(JobField::Repo(0, RepoField::MachinePath)))), Direct, "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-VerifySkill", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Job(JobField::Repo(0, RepoField::VerifySkill)))), Direct, "repository required"),
    ("Job editor", "job_sheet", Editing, "add-repo", Local(|v, _, _| job_repos(v) == 2), Direct, "always available"),
    ("Job editor", "repo_fields", Editing, "remove-repo-0", Local(|v, _, _| job_repos(v) == 0), Direct, "repository required"),
    ("Job editor", "job_sheet", Editing, "job-field-health", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Job(JobField::Health))), Direct, "draft only"),
    ("Job editor", "job_sheet", Editing, "token-all-repos", Local(|v, _, _| matches!(v.model.sheet(), Some(Sheet::Job(f)) if f.draft.token_all_repos)), Direct, "draft only"),
    ("Job editor", "job_sheet", Editing, "job-save", Both(|v, _, _| v.model.sheet().is_none() && v.model.machine("m1").and_then(|m| m.sd_worker().cloned()).is_some_and(|job| job.health_url.as_deref() == Some("https://m1.test/health")), || vec![Save]), Direct, "invalid draft"),
    ("Job editor", "job_sheet", Editing, "job-close", Local(|v, _, _| v.model.sheet().is_none()), Direct, "always available"),
    ("Ready", "ready_card", Ready, "diff-item", Local(|v, _, _| v.model.diff.is_some()), Direct, "always available"),
    ("Diff", "diff_overlay", Diff, "diff-close", Local(|v, _, _| v.model.diff.is_none()), Direct, "always available"),
    ("Ready", "ready_card", Ready, "send-back-item", Local(|v, _, _| v.sending_back.contains("item")), Direct, "running or done"),
    ("Ready", "ready_card", Sending, "note-item", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Note("item".into()))), Direct, "send back only"),
    ("Ready", "ready_card", Ready, "close-item", Local(|v, _, _| matches!(v.confirming, Some(super::view::Confirming::Close(_)))), Destructive, "running or done"),
    ("Ready", "ready_card", Ready, "retry-push-item", Dispatch(|| vec![RetryPush]), Direct, "requires checked unpushed merge and idle"),
    ("Ready", "ready_card", Ready, "undo-merge-item", Dispatch(|| vec![UndoMerge]), Direct, "requires undoable merge and idle"),
    ("Ready", "ready_card", Idle, "merge-item", Dispatch(|| vec![Merge]), Direct, "running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "option-0-item", Dispatch(|| reply("a", "sd:needs-you")), Direct, "running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "note-item", Local(|v, w, cx| v.editors.focused(w, cx) == Some(Key::Note("item".into()))), Direct, "needs input"),
    ("Needs You", "needs_you_card", NeedsYou, "use-recommended-item", Dispatch(|| reply("use recommended", "sd:needs-you")), Direct, "no recommendation, running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "close-item", Local(|v, _, _| matches!(v.confirming, Some(super::view::Confirming::Close(_)))), Destructive, "running or done"),
    ("Stuck", "stuck_card", Stuck, "retry-item", Dispatch(|| vec![requeue("sd:stuck")]), Direct, "running or done"),
    ("Stuck", "stuck_card", Stuck, "drop-item", Local(|v, _, _| matches!(v.confirming, Some(super::view::Confirming::Drop(_)))), Destructive, "running or done"),
    ("Add", "add_sheet", Checked, "add-add", Both(|v, _, _| v.model.sheet().is_none() && v.model.machine("m3").is_some_and(|m| m.host == "m3.test" && m.user == "agent"), || vec![Save, Check("m3".into())]), Direct, "no matching successful check"),
    ("Fix", "fix_sheet", Authorized, "fix-run", Both(|v, _, _| v.model.sheet().is_none(), || vec![Run("m1".into(), PlanKind::Fix(StepId::STAYS_AWAKE))]), Direct, "admin password missing"),
    ("Ready", "ready_card", SendNote, "send-item", Both(|v, _, _| !v.notes.contains_key("item") && !v.sending_back.contains("item"), || reply("revise", "sd:ready")), Direct, "empty note"),
    ("Needs You", "needs_you_card", AnswerNote, "answer-item", Both(|v, _, _| !v.notes.contains_key("item"), || reply("proceed", "sd:needs-you")), Direct, "empty answer"),
];

const INERT: &[(Fixture, &str, &str)] = &[
    (Fixture::Off, "refresh", OFF),
    (Fixture::Off, "check-m1", OFF),
    (Fixture::Off, "set-up-all-m1", OFF),
    (Fixture::Draft, "add-add", "Check these details first."),
    (Fixture::Fix, "fix-run", "Enter the admin password."),
    (Fixture::Sending, "send-item", "Enter a note."),
    (Fixture::NeedsYou, "answer-item", "Enter an answer."),
];

fn job_repos(v: &MachinesView) -> usize {
    match v.model.sheet() {
        Some(Sheet::Job(form)) => form.draft.repos.len(),
        _ => usize::MAX,
    }
}

fn press(window: &mut VisualTestContext, selector: &'static str) -> Option<()> {
    let mut bounds = window.debug_bounds(selector)?;
    if let Some(details) = window.debug_bounds("browse-details") {
        if bounds.bottom() > details.bottom() && bounds.center().x >= details.left() {
            window.simulate_event(gpui::ScrollWheelEvent {
                position: details.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(
                    px(0.),
                    details.center().y - bounds.center().y,
                )),
                ..Default::default()
            });
            window.run_until_parked();
            window.update(|w, cx| w.draw(cx).clear());
            bounds = window.debug_bounds(selector)?;
        }
    }
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    window.update(|w, _| {
        let size = w.viewport_size();
        let center = bounds.center();
        assert!(
            center.x >= px(0.)
                && center.x < size.width
                && center.y >= px(0.)
                && center.y < size.height,
            "{selector} outside {size:?}: {bounds:?}"
        );
    });
    window.simulate_click(bounds.center(), Default::default());
    window.run_until_parked();
    window.update(|w, cx| w.draw(cx).clear());
    Some(())
}

fn reveal(view: &Entity<MachinesView>, window: &mut VisualTestContext, selector: &'static str) {
    let more = window.update(|_, cx| view.update(cx, |v, _| v.more.take()));
    let steps: &[&str] = if more.is_some() {
        &["enter"]
    } else {
        &["enter", "browse-filters"]
    };
    for &step in steps {
        if window.debug_bounds(selector).is_some() {
            break;
        }
        if step == "enter" {
            window.simulate_keystrokes("enter");
        } else if let Some(bounds) = window.debug_bounds(step) {
            window.update(|w, _| {
                let size = w.viewport_size();
                let center = bounds.center();
                assert!(
                    center.x >= px(0.)
                        && center.x < size.width
                        && center.y >= px(0.)
                        && center.y < size.height,
                    "{selector} outside {size:?}: {bounds:?}"
                );
            });
            window.simulate_click(bounds.center(), Default::default());
        }
        window.run_until_parked();
        window.update(|w, cx| w.draw(cx).clear());
    }
    if more.is_some() {
        window.update(|w, cx| {
            view.update(cx, |v, _| v.more = more);
            w.draw(cx).clear();
        });
    }
}

#[gpui::test]
fn every_original_action_reaches_a_control_and_does_its_job(cx: &mut TestAppContext) {
    let failures = every_action(960., cx);
    assert!(failures.is_empty(), "{failures:#?}");
}

#[gpui::test]
fn one_column_reaches_every_action_through_details_or_filters(cx: &mut TestAppContext) {
    let failures = every_action(599., cx);
    assert!(failures.is_empty(), "{failures:#?}");
}

fn operations(view: &Entity<MachinesView>, window: &mut VisualTestContext) -> Vec<Operation> {
    window.update(|_, cx| view.update(cx, |v, _| v.recording.as_mut().unwrap().take_operations()))
}

fn every_action(width: f32, cx: &mut TestAppContext) -> Vec<String> {
    let mut failures = Vec::new();
    for action in ACTIONS {
        let context = format!(
            "{width} {} -> {} ({:?}): {} unless {}",
            action.original, action.destination, action.required, action.selector, action.disabled
        );
        let paths: &[bool] = match action.confirmation {
            Confirmation::Direct => &[false],
            _ => &[false, true],
        };
        for &yes in paths {
            let (view, window) = open_at(action.required, width, cx);
            if width < 600. {
                reveal(&view, window, action.selector);
            }
            let (effect, expected) = match action.effect {
                Local(check) => (Some(check), vec![]),
                Dispatch(ops) => (None, ops()),
                Both(check, ops) => (Some(check), ops()),
            };
            let matches = |window: &mut VisualTestContext| {
                effect.is_some_and(|check| window.update(|w, cx| check(view.read(cx), w, cx)))
            };
            assert!(!matches(window), "{context} already satisfied before click");
            assert!(
                operations(&view, window).is_empty(),
                "{context} acted before click"
            );
            if press(window, action.selector).is_none() {
                failures.push(format!("{context}: no control"));
                break;
            }
            let actual = operations(&view, window);
            if actual != expected || effect.is_some() && !matches(window) {
                failures.push(format!(
                    "{context}: wrong result, expected {expected:?}, got {actual:?}"
                ));
                break;
            }
            let mut expected = vec![];
            let next = match action.confirmation {
                Confirmation::Direct => continue,
                Confirmation::Plan => {
                    let (machine, kind) = window.update(|w, cx| {
                        view.update(cx, |v, cx| {
                            let Some(Sheet::Fix(prompt)) = v.model.sheet() else {
                                panic!("{context}: no plan")
                            };
                            let target = (prompt.plan.machine.clone(), prompt.plan.kind.clone());
                            if yes && prompt.needs_password() {
                                v.model.password_field().unwrap().push('x');
                                cx.notify();
                            }
                            w.focus(&v.focus);
                            target
                        })
                    });
                    if yes {
                        expected.push(Run(machine, kind));
                        "fix-run"
                    } else {
                        "fix-close"
                    }
                }
                Confirmation::Destructive if yes => {
                    if action.selector == "remove-m1" {
                        expected.push(Save);
                    } else {
                        expected.push(issue("close", &["--reason", "not planned"]));
                    }
                    "alert-confirm"
                }
                Confirmation::Destructive => "alert-cancel",
            };
            window.update(|w, cx| w.draw(cx).clear());
            press(window, next).unwrap_or_else(|| panic!("{context}: no {next}"));
            let actual = operations(&view, window);
            let closed = view.read_with(window, |v, _| {
                v.confirming.is_none()
                    && v.model.sheet().is_none()
                    && (action.selector != "remove-m1" || v.model.machine("m1").is_none() == yes)
            });
            if !closed || actual != expected {
                failures.push(format!(
                    "{context} -> {next}: closed {closed}, expected {expected:?}, got {actual:?}"
                ));
            }
        }
    }
    failures
}

#[gpui::test]
fn every_job_kind_toggles_on_its_own(cx: &mut TestAppContext) {
    let (view, window) = open(Fixture::Editing, cx);
    let kinds = window.update(|_, cx| match view.read(cx).model.sheet() {
        Some(Sheet::Job(form)) => form.kinds().to_vec(),
        _ => vec![],
    });
    assert!(kinds.len() > 1);
    for kind in kinds {
        let has = |window: &mut VisualTestContext| {
            window.update(|_, cx| match view.read(cx).model.sheet() {
                Some(Sheet::Job(form)) => form.has_kind(kind),
                _ => panic!("the sheet closed"),
            })
        };
        let was = has(window);
        let selector: &'static str = Box::leak(format!("kind-{kind}").into_boxed_str());
        press(window, selector).unwrap_or_else(|| panic!("no {selector}"));
        assert_ne!(has(window), was, "{selector}");
        assert!(operations(&view, window).is_empty(), "{selector}");
    }
}

#[gpui::test]
fn disabled_controls_explain_why_and_do_not_dispatch(cx: &mut TestAppContext) {
    for &(which, selector, why) in INERT {
        let (view, window) = open(which, cx);
        let reason = |window: &mut VisualTestContext| {
            view.read_with(window, |v, _| match selector {
                "refresh" | "check-m1" | "set-up-all-m1" => v.model.off_reason(),
                "add-add" => match v.model.sheet() {
                    Some(Sheet::Add(form)) => form.add_block(&v.model.names(), v.model.can_add()),
                    _ => None,
                },
                "fix-run" => match v.model.sheet() {
                    Some(Sheet::Fix(p)) => p.run_block(v.model.password_ready()),
                    _ => None,
                },
                "send-item" | "answer-item" => v.note_block(&v.model.items[0]),
                _ => panic!("uncovered {selector}"),
            })
        };
        assert_eq!(reason(window), Some(why), "{selector}");
        press(window, selector).unwrap_or_else(|| panic!("{which:?}: no {selector}"));
        assert_eq!(reason(window), Some(why), "{selector}");
        assert_eq!(operations(&view, window), [], "{selector}");
        view.read_with(window, |v, _| {
            assert!(v.confirming.is_none());
            if which == Fixture::Off {
                assert!(v.model.sheet().is_none());
            }
        });
    }
}
