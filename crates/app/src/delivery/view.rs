use std::sync::Arc;

use gpui::{div, prelude::*, px, AnyView, Context, Entity, Render, Subscription, Window};
use notchling_kit::ui::{label, window_appearance, KitPart, TextEditor, TextEditorEvent};
use notchling_kit::{Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::model::{
    DeliveryModel, Load, Saved, BATCH, MAX_JOBS, REVIEWER, SIZE_KEYS, T0, T0_NEW_ONLY, T2,
};
use super::renders::{model as fixture, shown};
use super::wire;
use crate::acting::{Acting, Request};
use crate::actions::{Actions, SendFailure};
use crate::sheets::agents::Page;
use crate::sheets::settings_view::SettingsView;
use crate::sheets::view::Acts;

pub const PATH_LISTS: [&str; 3] = [T0, T0_NEW_ONLY, T2];
pub const NUMBER_KEYS: [&str; 6] = [
    SIZE_KEYS[0],
    SIZE_KEYS[1],
    SIZE_KEYS[2],
    SIZE_KEYS[3],
    BATCH,
    MAX_JOBS,
];

pub struct DeliveryView {
    pub(super) model: DeliveryModel,
    actions: Option<Arc<Actions>>,
    pub(super) adds: Vec<Entity<TextEditor>>,
    pub(super) numbers: Vec<Entity<TextEditor>>,
    pub(super) reviewer: Entity<TextEditor>,
    syncing: bool,
    _events: Vec<Subscription>,
}

impl DeliveryView {
    pub fn live(actions: Arc<Actions>, cx: &mut Context<Self>) -> DeliveryView {
        let mut view = DeliveryView::build(DeliveryModel::default(), Some(actions), cx);
        view.refresh(cx);
        view
    }

    pub fn fixed(model: DeliveryModel, cx: &mut Context<Self>) -> DeliveryView {
        let mut view = DeliveryView::build(model, None, cx);
        view.sync(cx);
        view
    }

    fn build(
        model: DeliveryModel,
        actions: Option<Arc<Actions>>,
        cx: &mut Context<Self>,
    ) -> DeliveryView {
        let mut events = Vec::new();
        let mut adds = Vec::new();
        for key in PATH_LISTS {
            let editor = cx.new(|cx| {
                TextEditor::new(t::settings::delivery_path_placeholder(), 1, cx).single_line()
            });
            events.push(
                cx.subscribe(&editor, move |this, _, event: &TextEditorEvent, cx| {
                    if *event == TextEditorEvent::Submit {
                        this.add_typed(key, cx);
                    }
                }),
            );
            adds.push(editor);
        }
        let mut numbers = Vec::new();
        for key in NUMBER_KEYS {
            let editor = cx.new(|cx| TextEditor::new("", 1, cx).single_line());
            events.push(
                cx.subscribe(&editor, move |this, editor, event: &TextEditorEvent, cx| {
                    if *event == TextEditorEvent::Changed && !this.syncing {
                        let text = editor.read(cx).text().to_owned();
                        this.model.set_number(key, &text);
                        this.changed(cx);
                    }
                }),
            );
            numbers.push(editor);
        }
        let reviewer = cx.new(|cx| {
            TextEditor::new(t::settings::delivery_reviewer_placeholder(), 1, cx).single_line()
        });
        events.push(
            cx.subscribe(&reviewer, |this, editor, event: &TextEditorEvent, cx| {
                if *event == TextEditorEvent::Changed && !this.syncing {
                    let text = editor.read(cx).text().to_owned();
                    this.model.set_reviewer(&text);
                    this.changed(cx);
                }
            }),
        );
        DeliveryView {
            model,
            actions,
            adds,
            numbers,
            reviewer,
            syncing: false,
            _events: events,
        }
    }

    pub(super) fn detached(&self) -> bool {
        matches!(&self.model.load, Load::Failed(why) if Some(why.as_str()) == Acting::Detached.message())
    }

    fn ask(
        &self,
        request: Request,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut DeliveryView, Result<Value, SendFailure>, &mut Context<Self>) + 'static,
    ) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                done(view, reply, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.ask(wire::projects(), cx, |view, reply, cx| {
            if let Ok(reply) = reply {
                view.model.set_projects(&reply);
            }
            let first = view.model.projects.first().map(|p| p.1.clone());
            match (view.model.project.clone(), first) {
                (Some(repo), _) => view.reload(&repo, cx),
                (None, Some(repo)) => view.choose(&repo, cx),
                _ => {}
            }
        });
    }

    pub(super) fn choose(&mut self, repo: &str, cx: &mut Context<Self>) {
        if self.model.project.as_deref() == Some(repo) {
            return;
        }
        self.model.choose(repo);
        self.sync(cx);
        self.reload(repo, cx);
        cx.notify();
    }

    fn reload(&mut self, repo: &str, cx: &mut Context<Self>) {
        let repo = repo.to_owned();
        self.ask(wire::config(&repo), cx, move |view, reply, cx| {
            if view.model.project.as_deref() != Some(repo.as_str()) {
                return;
            }
            view.model.finish(reply.map_err(|f| f.message));
            view.sync(cx);
            view.read_status(cx);
            view.read_train(cx);
        });
    }

    fn read_status(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.begin_health() else {
            return;
        };
        self.ask(wire::status(&project), cx, move |view, reply, _| {
            let reply = reply.map_err(|f| f.message);
            view.model.finish_health(&project, reply, false);
        });
    }

    pub(super) fn measure(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.begin_health() else {
            return;
        };
        cx.notify();
        self.ask(wire::metrics(&project), cx, move |view, reply, _| {
            let reply = reply.map_err(|f| f.message);
            view.model.finish_health(&project, reply, true);
        });
    }

    fn read_train(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.project.clone() else {
            return;
        };
        self.ask(wire::train_status(&project), cx, move |view, reply, _| {
            let reply = reply.map_err(|f| f.message);
            view.model.finish_train(&project, reply);
        });
    }

    pub(super) fn toggle_train(&mut self, cx: &mut Context<Self>) {
        let (Some(project), Some(train)) = (self.model.project.clone(), self.model.train.clone())
        else {
            return;
        };
        self.ask(wire::train_run(&project, train.on), cx, |view, _, cx| {
            view.read_train(cx)
        });
    }

    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        self.syncing = true;
        for (editor, key) in self.numbers.iter().zip(NUMBER_KEYS) {
            let text = self.model.text(key);
            editor.update(cx, |e, cx| e.set_text(&text, cx));
        }
        let reviewer = self.model.text(REVIEWER);
        self.reviewer.update(cx, |e, cx| e.set_text(&reviewer, cx));
        self.syncing = false;
    }

    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.model.begin_preview() {
            self.ask(
                wire::preview(&job.project, &job.changes),
                cx,
                move |view, reply, _| {
                    view.model
                        .finish_preview(job.id, reply.map_err(|f| f.message));
                },
            );
        }
        cx.notify();
    }

    fn add_typed(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let Some(at) = PATH_LISTS.iter().position(|k| *k == key) else {
            return;
        };
        let typed = self.adds[at].read(cx).text().to_owned();
        if self.model.add_path(key, &typed) {
            self.adds[at].update(cx, |e, cx| e.set_text("", cx));
            self.changed(cx);
        }
    }

    pub(super) fn add_path(&mut self, key: &'static str, cx: &mut Context<Self>) {
        self.add_typed(key, cx);
    }

    pub(super) fn remove_path(&mut self, key: &str, path: &str, cx: &mut Context<Self>) {
        self.model.remove_path(key, path);
        self.changed(cx);
    }

    pub(super) fn set_hosted(&mut self, os: &str, hosted: bool, cx: &mut Context<Self>) {
        self.model.set_hosted(os, hosted, &[]);
        self.changed(cx);
    }

    pub(super) fn discard(&mut self, cx: &mut Context<Self>) {
        self.model.discard();
        self.sync(cx);
        cx.notify();
    }

    pub(super) fn propose(&mut self, adopt: bool, cx: &mut Context<Self>) {
        let Some(project) = self.model.project.clone() else {
            return;
        };
        let changes = if adopt {
            if !self.model.can_adopt() {
                return;
            }
            self.model.adopt_changes()
        } else {
            if !self.model.can_save() {
                return;
            }
            self.model.changes()
        };
        self.ask(wire::propose(&project, &changes), cx, |view, reply, cx| {
            match reply {
                Ok(reply) => view.model.landed(Ok(reply)),
                Err(failure) => view
                    .model
                    .landed_failure(&failure.message, failure.data.as_ref()),
            }
            view.sync(cx);
        });
    }

    pub(super) fn open_pull(&self, cx: &mut Context<Self>) {
        if let Saved::Opened { url, .. } = &self.model.saved {
            cx.open_url(url);
        }
    }
}

impl Render for DeliveryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let mut page = div().flex().flex_col().gap(px(10.0)).child(label(
            t::settings::delivery_intro(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ));
        if self.model.projects.is_empty() {
            let text = if self.detached() {
                t::settings::delivery_detached()
            } else {
                t::settings::delivery_no_projects()
            };
            return page
                .child(label(text, TypeRole::Label, Ink::TextMuted, a))
                .part("Delivery Page", a, cx);
        }
        page = page.child(self.picker(a, cx));
        page = match &self.model.load {
            Load::Failed(why) => page.child(label(
                &t::settings::delivery_read_failed(why),
                TypeRole::Label,
                Ink::Needs,
                a,
            )),
            Load::Loading | Load::Idle => page.child(label(
                t::settings::delivery_loading(),
                TypeRole::Label,
                Ink::TextMuted,
                a,
            )),
            Load::Ready => self.body(page, a, cx),
        };
        page.part("Delivery Page", a, cx)
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<AnyView> {
    let which = shown(name)?;
    let acts = Acts {
        actions: Arc::new(Actions::fixed(Acting::Off)),
        sessions: None,
    };
    let delivery = cx.new(|cx| DeliveryView::fixed(fixture(which), cx));
    Some(
        cx.new(|_| {
            SettingsView::new(None, acts)
                .with_page(Page::Delivery)
                .with_delivery(delivery)
        })
        .into(),
    )
}
