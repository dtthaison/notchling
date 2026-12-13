use gpui::{px, size, Entity, TestAppContext, VisualTestContext};
use notchling_engine::machines::actions::MorningActions;
use notchling_engine::machines::engine_plan::PlanKind;
use notchling_engine::machines::forms::JobDraft;
use notchling_engine::machines::merge::MergeOutcome;
use notchling_engine::machines::morning::{MorningEntry, MorningItem, MorningKind};
use notchling_engine::machines::registry::{AdminAccess, RegistryState};
use notchling_engine::machines::runner::{CommandResult, ScriptedRunner};
use notchling_engine::machines::status::NeedsYouEntry;
use notchling_engine::machines::step::{CheckResult, StepId};
use notchling_engine::vault::entry::{Kind, VaultEntry};
use std::sync::{Arc, Mutex};
use Operation::*;

use super::browse::Filter;
use super::forms::{AddForm, JobForm};
use super::model::Sheet;
use super::model_tests::{lock, mac, off_world, with_job, FakeVault, MemRegistry};
use super::pieces::DraftCheck;
use super::renders::{model, Shown};
use super::view::MachinesView;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Refresh,
    Check(String),
    DraftCheckFor(Vec<String>),
    Run(String, PlanKind),
    Save,
    Rename(String, String),
    Renew(String),
    Merge,
    RetryPush,
    UndoMerge,
    Issue(Vec<String>),
}

#[derive(Default)]
pub(super) struct Recording {
    pub(super) dispatched: Vec<Operation>,
    registry: Arc<MemRegistry>,
    vault: Arc<FakeVault>,
    runner: Arc<ScriptedRunner>,
    calls_seen: usize,
    merges: Arc<Mutex<Vec<Operation>>>,
}

impl Recording {
    pub(super) fn take_operations(&mut self) -> Vec<Operation> {
        let saves = std::mem::take(&mut *lock(&self.registry.saves));
        let mut ops = vec![Save; saves];
        ops.append(&mut self.dispatched);
        ops.extend(
            lock(&self.vault.renames)
                .drain(..)
                .map(|(from, to)| Rename(from, to)),
        );
        ops.extend(lock(&self.vault.renewed).drain(..).map(Renew));
        ops.append(&mut lock(&self.merges));
        let calls = self.runner.calls();
        for call in &calls[self.calls_seen..] {
            if call.argv.get(1).is_some_and(|s| s == "issue") {
                ops.push(Issue(call.argv[2..].to_vec()));
            }
        }
        self.calls_seen = calls.len();
        ops
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fixture {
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
    Checked,
    Authorized,
    SendNote,
    AnswerNote,
    Joining,
    Secrets,
    Fix,
    Editing,
}

fn fixture(which: Fixture, cx: &mut gpui::Context<MachinesView>) -> MachinesView {
    use Fixture::*;
    let m1 = with_job(mac("m1"));
    let machines = match which {
        Empty | Unreadable => vec![],
        NoJob => vec![mac("m2")],
        _ => vec![m1.clone()],
    };
    let world = off_world(machines);
    let records = Recording {
        registry: world.registry,
        vault: world.vault,
        ..Default::default()
    };
    let mut data = match which {
        Adding => model(Shown::Add),
        Fix | Authorized => model(Shown::Fix),
        Off => model(Shown::Machines),
        _ => world.model,
    };
    if which == Authorized {
        data.password_field().unwrap().push('x');
    }
    if which == Editing {
        let mut draft = JobDraft::of(&m1);
        draft.health_url = "https://m1.test/health".into();
        data.open_sheet(Sheet::Job(JobForm::new(draft)));
    }
    if which == Joining {
        data.parts.off = None;
        data.engine()
            .show("m1", StepId::NODE_BINARY, CheckResult::fail("fixture"));
    }
    if which == Unreadable {
        data.registry = RegistryState::Unreadable("fixture".into());
    }
    if matches!(which, Empty | Unreadable | Draft | Checked) {
        data.parts.off = None;
    }
    if matches!(which, Draft | Checked) {
        let mut form = AddForm {
            name: "m3".into(),
            host: "m3.test".into(),
            user: "agent".into(),
            ..AddForm::new()
        };
        if which == Checked {
            form.checked(DraftCheck {
                reachable: true,
                inputs: form.inputs(),
                ..Default::default()
            });
        }
        data.open_sheet(Sheet::Add(Box::new(form)));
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
        Ready | Idle | Sending | SendNote | Diff => {
            Some((MorningKind::Ready, MorningEntry::Ready(Default::default())))
        }
        NeedsYou | AnswerNote => Some((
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
        records.runner.on(|_| true, CommandResult::ok(""));
        let merged = records.merges.clone();
        let pushed = records.merges.clone();
        let undone = records.merges.clone();
        let actions = MorningActions::new(
            records.runner.clone(),
            move || vec![m1.clone()],
            std::env::temp_dir(),
        )
        .with_merge(Arc::new(move |_, _, _, _| {
            lock(&merged).push(Merge);
            MergeOutcome {
                merged: true,
                checked: true,
                ..Default::default()
            }
        }))
        .with_retry_push(Arc::new(move |_, _, _, _| {
            lock(&pushed).push(RetryPush);
            MergeOutcome::default()
        }))
        .with_undo_merge(Arc::new(move |_, _, _, _| {
            lock(&undone).push(UndoMerge);
            MergeOutcome::default()
        }));
        if which == Ready {
            assert!(actions.merge(&item));
            lock(&records.merges).clear();
        }
        data.parts.actions = Arc::new(actions);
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
    *lock(&records.registry.saves) = 0;
    *lock(&records.vault.entries) = data.vault_entries.clone();
    let mut view = MachinesView::fixed(data, cx);
    view.recording = Some(records);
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
    if matches!(which, Sending | SendNote) {
        view.sending_back.insert("item".into());
    }
    if which == HowToOpen {
        view.how_to.insert("m1".into(), StepId::REACHABLE);
    }
    if matches!(which, SendNote | AnswerNote) {
        view.notes.insert(
            "item".into(),
            if which == SendNote {
                " revise "
            } else {
                " proceed "
            }
            .into(),
        );
    }
    view.fixed = which == Joining;
    view
}

pub(super) fn open(
    which: Fixture,
    cx: &mut TestAppContext,
) -> (Entity<MachinesView>, &mut VisualTestContext) {
    open_at(which, 960., cx)
}

pub(super) fn open_at(
    which: Fixture,
    width: f32,
    cx: &mut TestAppContext,
) -> (Entity<MachinesView>, &mut VisualTestContext) {
    let bounds = gpui::Bounds::new(gpui::Point::default(), size(px(width), px(780.)));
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
