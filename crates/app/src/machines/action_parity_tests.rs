use gpui::{px, size, TestAppContext};
use notchling_engine::machines::actions::MorningActions;
use notchling_engine::machines::merge::MergeOutcome;
use notchling_engine::machines::morning::{MorningEntry, MorningItem, MorningKind};
use notchling_engine::machines::registry::RegistryState;
use notchling_engine::machines::status::NeedsYouEntry;
use notchling_engine::machines::step::{CheckResult, StepId};
use notchling_engine::vault::entry::{Kind, VaultEntry};
use std::sync::Arc;

use super::browse::Filter;
use super::model_tests::{mac, off_world, with_job};
use super::renders::{model, Shown};
use super::view::MachinesView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fixture {
    ClusterRequest,
    Machine,
    Empty,
    Unreadable,
    More,
    Jobs,
    NoJob,
    Ready,
    Sending,
    NeedsYou,
    Stuck,
    Diff,
    Adding,
    Fix,
    Editing,
}

#[derive(Clone, Copy, Debug)]
enum Confirmation {
    Direct,
    Plan,
    Destructive,
}

struct Action {
    original: &'static str,
    destination: &'static str,
    required: Fixture,
    selector: &'static str,
    handler: &'static str,
    confirmation: Confirmation,
    result: &'static str,
    disabled: &'static str,
}

macro_rules! actions {
    ($(($old:literal, $new:literal, $state:ident, $control:literal, $op:literal, $confirm:ident, $result:literal, $disabled:literal)),+ $(,)?) => {
        const ACTIONS: &[Action] = &[$(Action {
            original: $old, destination: $new, required: Fixture::$state, selector: $control,
            handler: $op, confirmation: Confirmation::$confirm, result: $result, disabled: $disabled,
        }),+];
    };
}

#[rustfmt::skip]
actions![
    ("Cluster request", "add_to_overlay", ClusterRequest, "add-to-again", "add_to_again(", Direct, "retry request", "refused only"),
    ("Cluster request", "add_to_overlay", ClusterRequest, "add-to-close", "add_to.close(", Direct, "dismiss status", "always available"),
    ("Tabs", "sidebar", Machine, "all-machines", "Filter::All", Direct, "machine list", "always available"),
    ("Tabs", "sidebar", Machine, "worker-jobs", "Filter::Jobs", Direct, "job list", "always available"),
    ("Tabs", "top_bar", Machine, "refresh", "refresh_all(", Direct, "check registry and machines", "acting off"),
    ("Machines", "top_bar", Machine, "add-machine", "Sheet::Add", Direct, "open draft", "add_block"),
    ("Machines", "empty", Empty, "add-first-machine", "Sheet::Add", Direct, "open draft", "add_block"),
    ("Machines", "banners", Unreadable, "check-again", "refresh_all(", Direct, "reload registry", "unreadable only"),
    ("Machines", "banners", Machine, "dismiss-migration", "dismiss_migration_note(", Direct, "hide migration", "migration only"),
    ("Machines", "banners", Machine, "rename-secrets", "rename_secrets(", Direct, "rename legacy entries", "legacy names only"),
    ("Machines", "banners", Machine, "update-offer", "request_update(", Plan, "offer delivery", "busy"),
    ("Machine", "administration", Machine, "admin-mode", "set_admin(", Direct, "save admin mode", "always available"),
    ("Machine", "card_header", Machine, "check-m1", "this.check(", Direct, "read checks", "busy or acting off"),
    ("Machine", "card_header", Machine, "set-up-all-m1", "request_set_up_all(", Plan, "review setup", "busy or acting off"),
    ("Machine", "more_menu", More, "remove-m1", "Confirming::Remove", Destructive, "remove from registry", "confirmation required"),
    ("Machine", "node_row", Machine, "cluster-node-m1", "set_node(", Direct, "change membership setting", "busy or registry unreadable"),
    ("Machine", "node_row", Machine, "join-cluster-m1", "join_cluster(", Plan, "enable node and check before plan", "busy or registry unreadable"),
    ("Machine", "node_row", Machine, "add-to-cluster-m1", "add_to_cluster(", Direct, "open cluster request", "busy, unreadable, fixture or already open"),
    ("Machine", "step_action", Machine, "set-up-m1-stays-awake", "request_set_up(", Plan, "review failed step", "busy or acting off"),
    ("Machine", "step_action", Machine, "replace-key", "request_replace_key(", Plan, "review replacement", "busy, acting off or not offered"),
    ("Machine", "step_action", Machine, "how-to-m1-reachable", "how_to.insert(", Direct, "show instructions", "failed manual step only"),
    ("Machine", "step_action", Machine, "how-to-m1-reachable", "how_to.remove(", Direct, "hide instructions", "open instructions only"),
    ("Machine", "secrets", Machine, "send-again", "request_send_again(", Plan, "review delivery", "entry missing, busy or acting off"),
    ("Machine", "secrets", Machine, "renew", "this.renew(", Direct, "open renewal", "usage only"),
    ("Machine", "log", Machine, "log-toggle", "log_open.insert(", Direct, "toggle log tail", "empty log"),
    ("Add", "add_field", Adding, "add-field-Name", "Key::Add", Direct, "edit name", "draft only"),
    ("Add", "add_field", Adding, "add-field-Host", "Key::Add", Direct, "edit host", "draft only"),
    ("Add", "add_field", Adding, "add-field-User", "Key::Add", Direct, "edit user", "draft only"),
    ("Add", "add_sheet", Adding, "add-check", "check_draft(", Direct, "read draft checks", "invalid, unreadable or checking"),
    ("Add", "add_sheet", Adding, "add-add", "add_machine(", Direct, "register checked draft", "matching successful check required"),
    ("Add", "add_sheet", Adding, "add-close", "cancel_sheet(", Direct, "discard draft", "always available"),
    ("Fix", "fix_sheet", Fix, "fix-password", "Key::Password", Direct, "masked input", "password required only"),
    ("Fix", "fix_sheet", Fix, "fix-vault", "MachinesView::vault_event", Direct, "choose or clear vault entry", "password required only"),
    ("Fix", "fix_sheet", Fix, "fix-run", "confirm_sheet(", Direct, "execute approved plan", "blocked or password missing"),
    ("Fix", "fix_sheet", Fix, "fix-close", "cancel_sheet(", Direct, "cancel and clear password", "always available"),
    ("Jobs", "running_switch", Jobs, "running-m1", "request_toggle(", Plan, "review running change", "busy, blocked or unknown"),
    ("Jobs", "job_card", Jobs, "edit-job-m1", "JobDraft::of(", Direct, "edit worker", "existing job only"),
    ("Jobs", "job_card", NoJob, "add-job-m2", "JobDraft::new(", Direct, "new worker draft", "no job only"),
    ("Job editor", "repo_fields", Editing, "job-field-0-Github", "JobField::Repo", Direct, "edit repository", "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-LocalPath", "JobField::Repo", Direct, "edit checkout", "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-CheckCommand", "JobField::Repo", Direct, "edit check", "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-MachinePath", "JobField::Repo", Direct, "edit remote path", "repository required"),
    ("Job editor", "repo_fields", Editing, "job-field-0-VerifySkill", "JobField::Repo", Direct, "edit optional skill", "repository required"),
    ("Job editor", "job_sheet", Editing, "add-repo", "add_repo(", Direct, "append repository", "always available"),
    ("Job editor", "repo_fields", Editing, "remove-repo-0", "remove_repo(", Direct, "remove draft repository", "repository required"),
    ("Job editor", "job_sheet", Editing, "job-kind", "toggle_kind(", Direct, "change kinds", "supported kinds only"),
    ("Job editor", "job_sheet", Editing, "job-field-health", "JobField::Health", Direct, "edit health URL", "draft only"),
    ("Job editor", "job_sheet", Editing, "token-all-repos", "toggle_all_repos(", Direct, "change token scope warning", "draft only"),
    ("Job editor", "job_sheet", Editing, "job-save", "save_job(", Direct, "save settings", "invalid draft"),
    ("Job editor", "job_sheet", Editing, "job-close", "cancel_sheet(", Direct, "discard draft", "always available"),
    ("Ready", "ready_card", Ready, "merge-item", "acts.merge(", Direct, "merge and check", "running or done"),
    ("Ready", "ready_card", Ready, "diff-item", "show_diff(", Direct, "fetch diff", "always available"),
    ("Diff", "diff_overlay", Diff, "diff-close", "model.diff = None", Direct, "dismiss diff", "always available"),
    ("Ready", "ready_card", Ready, "send-back-item", "sending_back.insert(", Direct, "open note", "running or done"),
    ("Ready", "ready_card", Sending, "note-item", "note_field(", Direct, "edit note", "send back only"),
    ("Ready", "ready_card", Sending, "send-item", "send_note(", Direct, "send back to worker", "empty, running or done"),
    ("Ready", "ready_card", Ready, "close-item", "Confirming::Close", Destructive, "close issue", "running or done"),
    ("Ready", "ready_card", Ready, "retry-push-item", "acts.retry_push(", Direct, "push and close", "requires checked unpushed merge and idle"),
    ("Ready", "ready_card", Ready, "undo-merge-item", "acts.undo_merge(", Direct, "undo local merge", "requires undoable merge and idle"),
    ("Needs You", "needs_you_card", NeedsYou, "option-0-item", "acts.answer(", Direct, "send choice", "running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "note-item", "note_field(", Direct, "edit answer", "needs input"),
    ("Needs You", "needs_you_card", NeedsYou, "answer-item", "send_note(", Direct, "answer issue", "empty, running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "use-recommended-item", "acts.use_recommended(", Direct, "send recommendation", "no recommendation, running or done"),
    ("Needs You", "needs_you_card", NeedsYou, "close-item", "Confirming::Close", Destructive, "close issue", "running or done"),
    ("Stuck", "stuck_card", Stuck, "retry-item", "acts.retry(", Direct, "requeue", "running or done"),
    ("Stuck", "stuck_card", Stuck, "drop-item", "Confirming::Drop", Destructive, "drop issue", "running or done"),
];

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
        _ => off_world(machines).model,
    };
    if which == Unreadable {
        data.registry = RegistryState::Unreadable("fixture".into());
    }
    if which == Machine {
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
        data.engine()
            .show("m1", StepId::REACHABLE, CheckResult::fail("fixture"));
        data.engine()
            .show("m1", StepId::STAYS_AWAKE, CheckResult::fail("fixture"));
        data.engine().show(
            "m1",
            StepId::deploy_key("me/app"),
            CheckResult::pass("fixture"),
        );
    }
    let morning = match which {
        Ready | Sending | Diff => {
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
    view
}

#[gpui::test]
fn every_original_action_reaches_a_control_and_retains_its_handler(cx: &mut TestAppContext) {
    let sources = [
        include_str!("cards.rs"),
        include_str!("chrome_view.rs"),
        include_str!("sheets_view.rs"),
        include_str!("node_view.rs"),
        include_str!("jobs_view.rs"),
        include_str!("morning_view.rs"),
        include_str!("add_to_view.rs"),
        include_str!("diff_view.rs"),
        include_str!("browse_view.rs"),
    ];
    let mut missing = Vec::new();
    let mut checked = Vec::new();
    for fixture_id in ACTIONS.iter().map(|a| a.required) {
        if checked.contains(&fixture_id) {
            continue;
        }
        checked.push(fixture_id);
        let (_, window) = cx.add_window_view(move |_, cx| fixture(fixture_id, cx));
        window.simulate_resize(size(px(960.), px(780.)));
        window.update(|w, cx| w.draw(cx).clear());
        for action in ACTIONS.iter().filter(|a| a.required == fixture_id) {
            let context = format!(
                "{} -> {} ({fixture_id:?}): {} should {} unless {}",
                action.original,
                action.destination,
                action.selector,
                action.result,
                action.disabled
            );
            let Some(bounds) = window.debug_bounds(action.selector) else {
                missing.push(context);
                continue;
            };
            assert!(
                bounds.size.width > px(0.) && bounds.size.height > px(0.),
                "{context}: {bounds:?}"
            );
            let method = sources
                .iter()
                .find_map(|s| {
                    s.split_once(&format!("fn {}(", action.destination))
                        .map(|(_, s)| s.split("\n    }").next().unwrap())
                })
                .unwrap_or_else(|| panic!("{context}"));
            assert!(
                method.contains(action.handler),
                "{context}: lost {}",
                action.handler
            );
            match action.confirmation {
                Confirmation::Plan => assert!(
                    !method.contains("confirm_sheet(") && !method.contains(".execute("),
                    "{context}"
                ),
                Confirmation::Destructive => assert!(
                    include_str!("cards.rs").contains("if yes {")
                        && method.contains("confirming = Some("),
                    "{context}"
                ),
                Confirmation::Direct => {}
            }
        }
    }
    assert!(missing.is_empty(), "Missing controls: {missing:#?}");
}
