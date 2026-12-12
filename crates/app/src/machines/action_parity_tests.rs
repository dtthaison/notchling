use gpui::{px, size, App, Entity, TestAppContext, VisualTestContext, Window};
use notchling_engine::machines::actions::MorningActions;
use notchling_engine::machines::merge::MergeOutcome;
use notchling_engine::machines::morning::{MorningEntry, MorningItem, MorningKind};
use notchling_engine::machines::registry::{AdminAccess, RegistryState};
use notchling_engine::machines::status::NeedsYouEntry;
use notchling_engine::machines::step::{CheckResult, StepId};
use notchling_engine::vault::entry::{Kind, VaultEntry};
use std::sync::Arc;

use super::browse::Filter;
use super::forms::AddForm;
use super::model::Sheet;
use super::model_tests::{mac, off_world, with_job};
use super::renders::{model, Shown};
use super::view::MachinesView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fixture {
    ClusterRequest,
    Machine,
    RootSsh,
    HowToOpen,
    Off,
    Empty,
    Unreadable,
    More,
    Jobs,
    NoJob,
    Ready,
    Idle,
    Sending,
    NeedsYou,
    Stuck,
    Diff,
    Adding,
    Draft,
    Secrets,
    Fix,
    Editing,
}

#[derive(Clone, Copy, Debug)]
enum Confirmation {
    Direct,
    Plan,
    Destructive,
}

type Effect = fn(&MachinesView, &Window, &App) -> bool;

struct Action {
    original: &'static str,
    destination: &'static str,
    required: Fixture,
    selector: &'static str,
    effect: Effect,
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

fn changed(_: &MachinesView, _: &Window, _: &App) -> bool {
    true
}

fn sheet_is(v: &MachinesView, prefix: &str) -> bool {
    format!("{:?}", v.model.sheet()).starts_with(prefix)
}

fn focused_is(v: &MachinesView, window: &Window, cx: &App, key: &str) -> bool {
    format!("{:?}", v.editors.focused(window, cx)).contains(key)
}

fn admin_is(v: &MachinesView, access: AdminAccess) -> bool {
    v.model.machine("m1").is_some_and(|m| m.admin() == access)
}

#[rustfmt::skip]
actions![
    ("Cluster request", "add_to_overlay", ClusterRequest, "add-to-again", |v, _, _| v.add_to.epoch == 2, Direct, "refused only"),
    ("Cluster request", "add_to_overlay", ClusterRequest, "add-to-close", |v, _, _| !v.add_to_open(), Direct, "always available"),
    ("Tabs", "sidebar", Machine, "worker-jobs", |v, _, _| v.filter == Filter::Jobs, Direct, "always available"),
    ("Tabs", "sidebar", Jobs, "all-machines", |v, _, _| v.filter == Filter::All, Direct, "always available"),
    ("Tabs", "top_bar", Machine, "refresh", changed, Direct, "acting off"),
    ("Machines", "top_bar", Machine, "add-machine", |v, _, _| sheet_is(v, "Some(Add("), Direct, "add_block"),
    ("Machines", "empty", Empty, "add-first-machine", |v, _, _| sheet_is(v, "Some(Add("), Direct, "add_block"),
    ("Machines", "banners", Unreadable, "check-again", changed, Direct, "unreadable only"),
    ("Machines", "banners", Machine, "dismiss-migration", |v, _, _| v.model.migration_note.is_none(), Direct, "migration only"),
    ("Machines", "banners", Machine, "rename-secrets", changed, Direct, "legacy names only"),
    ("Machines", "banners", Machine, "update-offer", |v, _, _| v.model.sheet().is_some(), Plan, "busy"),
    ("Machine", "administration", Machine, "admin-m1-root-ssh", |v, _, _| admin_is(v, AdminAccess::RootSsh), Direct, "always available"),
    ("Machine", "administration", RootSsh, "admin-m1-sudo", |v, _, _| admin_is(v, AdminAccess::Sudo), Direct, "always available"),
    ("Machine", "card_header", Machine, "check-m1", changed, Direct, "busy or acting off"),
    ("Machine", "card_header", Machine, "set-up-all-m1", |v, _, _| v.model.sheet().is_some(), Plan, "busy or acting off"),
    ("Machine", "card_header", Machine, "machine-more", |v, _, _| v.more.as_deref() == Some("m1"), Direct, "always available"),
    ("Machine", "more_menu", More, "remove-m1", |v, _, _| matches!(v.confirming, Some(super::view::Confirming::Remove(_))), Destructive, "confirmation required"),
    ("Machine", "node_row", Machine, "cluster-node-m1", |v, _, _| v.model.machine("m1").is_some_and(|m| m.node.is_some()), Direct, "busy or registry unreadable"),
    ("Machine", "node_row", Machine, "join-cluster-m1", changed, Plan, "busy or registry unreadable"),
    ("Machine", "node_row", Machine, "add-to-cluster-m1", |v, _, _| v.add_to_open(), Direct, "busy, unreadable or already open"),
    ("Machine", "step_action", Machine, "set-up-m1-stays-awake", |v, _, _| v.model.sheet().is_some(), Plan, "busy or acting off"),
    ("Machine", "step_action", Machine, "replace-key", |v, _, _| v.model.sheet().is_some(), Plan, "busy, acting off or not offered"),
    ("Machine", "step_action", Machine, "how-to-m1-reachable", |v, _, _| v.how_to.contains_key("m1"), Direct, "failed manual step only"),
    ("Machine", "step_action", HowToOpen, "how-to-m1-reachable", |v, _, _| !v.how_to.contains_key("m1"), Direct, "open instructions only"),
    ("Machine", "secrets", Secrets, "send-again", |v, _, _| v.model.sheet().is_some(), Plan, "entry missing, busy or acting off"),
    ("Machine", "secrets", Machine, "renew", changed, Direct, "usage only"),
    ("Machine", "log", Machine, "log-toggle", |v, _, _| !v.log_open.is_empty(), Direct, "empty log"),
    ("Add", "add_field", Adding, "add-field-Name", |v, w, cx| focused_is(v, w, cx, "Name"), Direct, "draft only"),
    ("Add", "add_field", Adding, "add-field-Host", |v, w, cx| focused_is(v, w, cx, "Host"), Direct, "draft only"),
    ("Add", "add_field", Adding, "add-field-User", |v, w, cx| focused_is(v, w, cx, "User"), Direct, "draft only"),
    ("Add", "add_sheet", Draft, "add-check", changed, Direct, "invalid, unreadable or checking"),
    ("Add", "add_sheet", Adding, "add-close", |v, _, _| v.model.sheet().is_none(), Direct, "always available"),
    ("Fix", "fix_sheet", Fix, "fix-password", |v, w, cx| focused_is(v, w, cx, "Password"), Direct, "password required only"),
    ("Fix", "fix_sheet", Fix, "fix-vault-use", |v, _, _| v.model.vault_pick.is_open(), Direct, "password required only"),
    ("Fix", "fix_sheet", Fix, "fix-close", |v, _, _| v.model.sheet().is_none(), Direct, "always available"),
    ("Jobs", "running_switch", Jobs, "running-m1", |v, _, _| v.model.sheet().is_some(), Plan, "busy, blocked or unknown"),
    ("Jobs", "job_card", Jobs, "edit-job-m1", |v, _, _| sheet_is(v, "Some(Job("), Direct, "existing job only"),
    ("Jobs", "job_card", NoJob, "add-job-m2", |v, _, _| sheet_is(v, "Some(Job("), Direct, "no job only"),
    ("Job editor", "repo_fields", Editing, "job-field-0-Github", |v, w, cx| focused_is(v, w, cx, "Github"), Direct, "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-LocalPath", |v, w, cx| focused_is(v, w, cx, "LocalPath"), Direct, "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-CheckCommand", |v, w, cx| focused_is(v, w, cx, "CheckCommand"), Direct, "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-MachinePath", |v, w, cx| focused_is(v, w, cx, "MachinePath"), Direct, "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-VerifySkill", |v, w, cx| focused_is(v, w, cx, "VerifySkill"), Direct, "repository required"),
    ("Job editor", "job_sheet", Editing, "add-repo", |v, _, _| job_repos(v) == 2, Direct, "always available"),
    ("Job editor", "repo_fields", Editing, "remove-repo-0", |v, _, _| job_repos(v) == 0, Direct, "repository required"),
    ("Job editor", "job_sheet", Editing, "job-field-health", |v, w, cx| focused_is(v, w, cx, "Health"), Direct, "draft only"),
    ("Job editor", "job_sheet", Editing, "token-all-repos", changed, Direct, "draft only"),
    ("Job editor", "job_sheet", Editing, "job-save", changed, Direct, "invalid draft"),
    ("Job editor", "job_sheet", Editing, "job-close", |v, _, _| v.model.sheet().is_none(), Direct, "always available"),
    ("Ready", "ready_card", Ready, "diff-item", |v, _, _| v.model.diff.is_some(), Direct, "always available"),
    ("Diff", "diff_overlay", Diff, "diff-close", |v, _, _| v.model.diff.is_none(), Direct, "always available"),
    ("Ready", "ready_card", Ready, "send-back-item", |v, _, _| v.sending_back.contains("item"), Direct, "running or done"),
    ("Ready", "ready_card", Sending, "note-item", |v, w, cx| focused_is(v, w, cx, "Note"), Direct, "send back only"),
    ("Ready", "ready_card", Ready, "close-item", |v, _, _| matches!(v.confirming, Some(super::view::Confirming::Close(_))), Destructive, "running or done"),
    ("Ready", "ready_card", Ready, "retry-push-item", changed, Direct, "requires checked unpushed merge and idle"),
    ("Ready", "ready_card", Ready, "undo-merge-item", changed, Direct, "requires undoable merge and idle"),
    ("Ready", "ready_card", Idle, "merge-item", changed, Direct, "running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "option-0-item", changed, Direct, "running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "note-item", |v, w, cx| focused_is(v, w, cx, "Note"), Direct, "needs input"),
    ("Needs You", "needs_you_card", NeedsYou, "use-recommended-item", changed, Direct, "no recommendation, running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "close-item", |v, _, _| matches!(v.confirming, Some(super::view::Confirming::Close(_))), Destructive, "running or done"),
    ("Stuck", "stuck_card", Stuck, "retry-item", changed, Direct, "running or done"),
    ("Stuck", "stuck_card", Stuck, "drop-item", |v, _, _| matches!(v.confirming, Some(super::view::Confirming::Drop(_))), Destructive, "running or done"),
];

const INERT: &[(Fixture, &str, &str)] = &[
    (Fixture::Off, "refresh", "acting off"),
    (Fixture::Off, "check-m1", "acting off"),
    (Fixture::Off, "set-up-all-m1", "acting off"),
    (Fixture::Adding, "add-add", "no matching successful check"),
    (Fixture::Fix, "fix-run", "admin password missing"),
    (Fixture::Sending, "send-item", "empty note"),
    (Fixture::NeedsYou, "answer-item", "empty answer"),
];

fn job_repos(v: &MachinesView) -> usize {
    match v.model.sheet() {
        Some(Sheet::Job(form)) => form.draft.repos.len(),
        _ => usize::MAX,
    }
}

fn snapshot(v: &MachinesView, window: &Window, cx: &App) -> String {
    let m = &v.model;
    let e = m.engine();
    format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{:?}|{:?}|{:?}",
        v.filter,
        v.more,
        v.typing,
        v.notes,
        v.sending_back,
        v.confirming,
        v.log_open,
        v.how_to,
        m.sheet(),
        m.diff.is_some(),
        v.add_to.epoch,
        v.add_to.run.is_some(),
        m.migration_note,
        m.rename_note,
        m.notice,
        m.machines,
        e.revision(),
        m.names().iter().map(|n| e.running(n)).collect::<Vec<_>>(),
        m.parts.actions.running(),
        m.parts.actions.notes(),
        m.parts.actions.outcomes(),
        m.parts.actions.last_error("item"),
        v.editors.focused(window, cx),
        m.vault_pick.is_open(),
        m.items,
        m.outcomes.keys().collect::<Vec<_>>(),
        m.registry,
    )
}

fn fixture(which: Fixture, cx: &mut gpui::Context<MachinesView>) -> MachinesView {
    use Fixture::*;
    let m1 = with_job(mac("m1"));
    let machines = match which {
        Empty | Unreadable => vec![],
        NoJob => vec![mac("m2")],
        _ => vec![m1.clone()],
    };
    let mut data = match which {
        Adding => model(Shown::Add),
        Fix => model(Shown::Fix),
        Editing => model(Shown::JobSheet),
        Off => model(Shown::Machines),
        _ => off_world(machines).model,
    };
    if which == Unreadable {
        data.registry = RegistryState::Unreadable("fixture".into());
    }
    if matches!(which, Empty | Unreadable | Draft) {
        data.parts.off = None;
    }
    if which == Draft {
        data.open_sheet(Sheet::Add(Box::new(AddForm {
            name: "m3".into(),
            host: "m3.test".into(),
            user: "agent".into(),
            ..AddForm::new()
        })));
    }
    if matches!(which, Machine | RootSsh | HowToOpen | Secrets | Jobs) {
        data.parts.off = None;
        data.engine()
            .show("m1", StepId::REACHABLE, CheckResult::pass("ok"));
        data.engine()
            .show("m1", StepId::RUNNING, CheckResult::pass("ok"));
        data.request_toggle("m1", false);
        data.confirm().unwrap().execute(data.engine());
        data.migration_note = Some("fixture".into());
        data.vault_entries = vec![
            VaultEntry::new("sd-worker-m1", Kind::Token),
            VaultEntry::new("claude-worker", Kind::Token),
        ];
        data.engine().vault_value_changed("claude-worker");
        if !matches!(which, Secrets | Jobs) {
            data.engine()
                .show("m1", StepId::REACHABLE, CheckResult::fail("fixture"));
        }
        data.engine()
            .show("m1", StepId::STAYS_AWAKE, CheckResult::fail("fixture"));
        data.engine().show(
            "m1",
            StepId::deploy_key("me/app"),
            CheckResult::pass("fixture"),
        );
        if which == RootSsh {
            data.set_admin("m1", AdminAccess::RootSsh);
        }
        if which == Secrets {
            let names: Vec<String> = data
                .secret_rows(&m1)
                .into_iter()
                .map(|r| r.usage.name)
                .collect();
            data.vault_entries = names
                .iter()
                .map(|n| VaultEntry::new(n, Kind::Token))
                .collect();
        }
        if which == Jobs {
            data.engine()
                .show("m1", StepId::RUNNING, CheckResult::pass("ok"));
        }
    }
    let morning = match which {
        Ready | Idle | Sending | Diff => {
            Some((MorningKind::Ready, MorningEntry::Ready(Default::default())))
        }
        NeedsYou => Some((
            MorningKind::NeedsYou,
            MorningEntry::NeedsYou(NeedsYouEntry {
                options: vec!["a".into()],
                recommend: Some("a".into()),
                ..Default::default()
            }),
        )),
        Stuck => Some((MorningKind::Stuck, MorningEntry::Stuck(Default::default()))),
        _ => None,
    };
    let filter = if let Some((kind, entry)) = morning {
        let item = MorningItem {
            id: "item".into(),
            kind,
            entry,
            machine: "m1".into(),
            repo: "me/app".into(),
            issue: 1,
            title: "fixture".into(),
            comment: None,
        };
        if which == Ready {
            let actions = MorningActions::new(
                data.parts.runner.clone(),
                move || vec![m1.clone()],
                std::env::temp_dir(),
            )
            .with_merge(Arc::new(|_, _, _, _| MergeOutcome {
                merged: true,
                checked: true,
                ..Default::default()
            }));
            actions.merge(&item);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while actions.is_running(&item.id) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "the merge never ended"
                );
                std::thread::yield_now();
            }
            data.parts.actions = Arc::new(actions);
        }
        if which == Diff {
            data.show_diff(&item);
        }
        data.items = vec![item];
        Filter::Morning(kind)
    } else if matches!(which, Jobs | NoJob | Editing) {
        Filter::Jobs
    } else {
        Filter::All
    };
    let mut view = MachinesView::fixed(data, cx);
    view.filter = filter;
    if which == ClusterRequest {
        view.add_to
            .begin(crate::cluster::add_by::Target::Machine("m1".into()));
        view.add_to
            .run
            .as_mut()
            .unwrap()
            .answered(Err("fixture".into()));
    }
    if which == More {
        view.more = Some("m1".into());
    }
    if which == Sending {
        view.sending_back.insert("item".into());
    }
    if which == HowToOpen {
        view.how_to.insert("m1".into(), StepId::REACHABLE);
    }
    view.fixed = which == Off;
    view
}

fn open(which: Fixture, cx: &mut TestAppContext) -> (Entity<MachinesView>, &mut VisualTestContext) {
    open_at(which, 960., cx)
}

fn open_at(
    which: Fixture,
    width: f32,
    cx: &mut TestAppContext,
) -> (Entity<MachinesView>, &mut VisualTestContext) {
    let bounds = gpui::Bounds::new(gpui::Point::default(), size(px(width), px(4000.)));
    let handle = cx
        .update(|cx| {
            cx.open_window(
                gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |_, cx| gpui::AppContext::new(cx, |cx| fixture(which, cx)),
            )
        })
        .unwrap();
    let view = handle.root(cx).unwrap();
    let window = VisualTestContext::from_window(*handle, cx).into_mut();
    window.run_until_parked();
    window.update(|w, cx| w.draw(cx).clear());
    (view, window)
}

fn press(
    view: &Entity<MachinesView>,
    window: &mut VisualTestContext,
    selector: &'static str,
) -> Option<(String, String)> {
    let before = window.update(|w, cx| snapshot(view.read(cx), w, cx));
    let bounds = window.debug_bounds(selector)?;
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    window.simulate_click(bounds.center(), Default::default());
    window.run_until_parked();
    window.update(|w, cx| w.draw(cx).clear());
    let after = window.update(|w, cx| snapshot(view.read(cx), w, cx));
    Some((before, after))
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

fn every_action(width: f32, cx: &mut TestAppContext) -> Vec<String> {
    let mut failures = Vec::new();
    for action in ACTIONS {
        let context = format!(
            "{width} {} -> {} ({:?}): {} unless {}",
            action.original, action.destination, action.required, action.selector, action.disabled
        );
        let (view, window) = open_at(action.required, width, cx);
        if width < 600. {
            reveal(&view, window, action.selector);
        }
        let Some((before, after)) = press(&view, window, action.selector) else {
            failures.push(format!("{context}: no control"));
            continue;
        };
        let done = window.update(|w, cx| (action.effect)(view.read(cx), w, cx));
        if before == after || !done {
            failures.push(format!("{context}: no effect"));
            continue;
        }
        let ran = window.update(|_, cx| {
            let m = &view.read(cx).model;
            m.names().iter().any(|n| m.engine().running(n).is_some())
        });
        match action.confirmation {
            Confirmation::Plan if ran => failures.push(format!("{context}: ran before confirming")),
            Confirmation::Destructive => {
                let gone = window.update(|_, cx| {
                    let v = view.read(cx);
                    v.model.machines.is_empty() || v.model.parts.actions.is_running("item")
                });
                if gone {
                    failures.push(format!("{context}: acted before confirming"));
                }
            }
            _ => {}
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
        press(&view, window, selector).unwrap_or_else(|| panic!("no {selector}"));
        assert_ne!(has(window), was, "{selector}");
    }
}

#[gpui::test]
fn disabled_controls_do_nothing(cx: &mut TestAppContext) {
    for &(which, selector, why) in INERT {
        let (view, window) = open(which, cx);
        let (before, after) =
            press(&view, window, selector).unwrap_or_else(|| panic!("{which:?}: no {selector}"));
        assert_eq!(before, after, "{which:?}: {selector} acted though {why}");
    }
}
