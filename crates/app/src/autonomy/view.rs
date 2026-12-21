use std::rc::Rc;
use std::sync::Arc;

use gpui::{div, prelude::*, px, Context, Div, Render, SharedString, Window};
use notchling_engine::delivery::autonomy_level::Level;
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label, window_appearance, KitPart};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::model::{description, effective_line, sources_line, title, AutonomyModel, Load};
use super::wire;
use crate::accounts::view_rows::segmented_full;
use crate::acting::Request;
use crate::actions::{Actions, SendFailure};

pub struct AutonomyView {
    pub(super) model: AutonomyModel,
    actions: Option<Arc<Actions>>,
}

fn section(a: Appearance) -> Div {
    card(a).p(px(SPACE[2])).flex().flex_col().gap(px(8.0))
}

impl AutonomyView {
    pub fn live(actions: Arc<Actions>, cx: &mut Context<Self>) -> AutonomyView {
        let mut view = AutonomyView {
            model: AutonomyModel::default(),
            actions: Some(actions),
        };
        view.refresh(cx);
        view
    }

    pub fn fixed(model: AutonomyModel) -> AutonomyView {
        AutonomyView {
            model,
            actions: None,
        }
    }

    pub(super) fn ask(
        &self,
        request: Request,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut AutonomyView, Result<Value, SendFailure>, &mut Context<Self>) + 'static,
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
        self.reload_merge(cx);
        self.ask(wire::projects(), cx, |view, reply, cx| match reply {
            Ok(reply) => {
                view.model.set_projects(&reply);
                view.reload(cx);
                view.reload_permissions(cx);
            }
            Err(failure) => view.model.load = Load::Failed(failure.message),
        });
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.begin() else {
            return;
        };
        self.ask(wire::read(&project), cx, move |view, reply, _| {
            view.model.finish(&project, reply.map_err(|f| f.message));
        });
    }

    fn choose(&mut self, repo: &str, cx: &mut Context<Self>) {
        if self.model.choose(repo) {
            self.reload(cx);
            self.reload_permissions(cx);
            cx.notify();
        }
    }

    fn pick(&mut self, level: Level, cx: &mut Context<Self>) {
        let Some((project, level, was)) = self.model.pick(level) else {
            return;
        };
        cx.notify();
        self.ask(
            wire::set(&project, level, was),
            cx,
            move |view, reply, cx| {
                let failed = reply.is_err();
                view.model.picked(&project, reply.map_err(|f| f.message));
                if failed {
                    view.reload(cx);
                }
            },
        );
    }

    fn picker(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let chosen = self.model.project.as_deref();
        let chips = self.model.projects.iter().map(|(name, repo)| {
            let kind = if chosen == Some(repo.as_str()) {
                ButtonKind::Secondary
            } else {
                ButtonKind::Ghost
            };
            let target = repo.clone();
            button(
                SharedString::from(format!("autonomy-project-{repo}")),
                name,
                kind,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.choose(&target, cx)))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(label(
                t::settings::autonomy_project(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .child(div().flex().flex_wrap().gap(px(4.0)).children(chips))
    }

    fn levels(&self, local: Level, a: Appearance, cx: &mut Context<Self>) -> Div {
        let options: Vec<(String, String)> = Level::ALL
            .iter()
            .map(|l| (l.as_str().to_string(), title(*l).to_string()))
            .collect();
        let choose = segmented_full(
            "autonomy-level",
            &options,
            local.as_str(),
            a,
            cx,
            Rc::new(|this: &mut AutonomyView, key: String, cx| {
                if let Some(level) = Level::parse(&key) {
                    this.pick(level, cx);
                }
            }),
        );
        let mut block = section(a).child(choose).child(label(
            t::settings::autonomy_raise_note(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ));
        for level in Level::ALL {
            let ink = if level == local {
                Ink::Text
            } else {
                Ink::TextMuted
            };
            block = block.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(label(title(level), TypeRole::Label, ink, a))
                    .child(label(description(level), TypeRole::Meta, Ink::TextFaint, a)),
            );
        }
        block
    }

    fn body(&self, page: Div, a: Appearance, cx: &mut Context<Self>) -> Div {
        let Some(read) = self.model.read().cloned() else {
            let text = match &self.model.load {
                Load::Failed(why) => t::settings::autonomy_failed(why),
                _ => t::settings::autonomy_loading().to_owned(),
            };
            return page.child(label(&text, TypeRole::Label, Ink::TextMuted, a));
        };
        let mut state = section(a)
            .child(label(
                &effective_line(&read),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                &sources_line(&read),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ))
            .child(label(
                t::settings::autonomy_shadow(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        if let Some(why) = &self.model.error {
            state = state.child(label(
                &t::settings::autonomy_failed(why),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        let always = section(a)
            .child(label(
                t::settings::autonomy_always_wait(),
                TypeRole::Label,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::about_autonomy_always_wait(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        page.child(state)
            .child(self.levels(read.local, a, cx))
            .child(always)
    }
}

impl Render for AutonomyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let page = div().flex().flex_col().gap(px(10.0)).child(label(
            t::settings::autonomy_intro(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ));
        let page = page.child(self.merge_card(a, cx));
        if self.model.projects.is_empty() {
            let text = match &self.model.load {
                Load::Failed(why) => t::settings::autonomy_failed(why),
                _ => t::settings::autonomy_no_projects().to_owned(),
            };
            return page
                .child(label(&text, TypeRole::Label, Ink::TextMuted, a))
                .part("Autonomy Page", a, cx);
        }
        let page = page.child(self.picker(a, cx));
        let page = page.child(self.permissions_card(a, cx));
        self.body(page, a, cx).part("Autonomy Page", a, cx)
    }
}
