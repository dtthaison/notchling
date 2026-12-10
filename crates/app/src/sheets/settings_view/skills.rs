use super::super::models_refresh;
use super::super::settings::skills_auto_update_row;
use super::super::settings_pages::about;
use super::super::settings_skills_view::{skills_page, SkillsHandlers, SkillsPageState};
use super::super::skills_models;
use super::super::skills_rows::{reinstall_result, SkillLine, SkillTool};
use super::SettingsView;
use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::metric::RADIUS_MD;
use notchling_kit::ui::{card, label, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;
use std::rc::Rc;

impl SettingsView {
    pub fn ask_skills(&mut self, cx: &mut Context<Self>) {
        let actions = self.acts.actions.clone();
        let home = std::env::var("HOME").unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let (skills, models) = cx
                .background_executor()
                .spawn(async move { skills_models::load(&actions, &home) })
                .await;
            this.update(cx, |view, cx| {
                view.skills = skills;
                view.models = models;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn reinstall_skills(&mut self, cx: &mut Context<Self>) {
        let names = self.skills.names();
        if self.skills_busy || names.is_empty() {
            return;
        }
        self.skills_busy = true;
        self.skills_result = None;
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { skills_models::reinstall(&actions, &names) })
                .await;
            this.update(cx, |view, cx| {
                view.skills_busy = false;
                view.skills_result = Some(match reinstall_result(reply) {
                    Ok(done) => (done.to_owned(), false),
                    Err(e) => (e, true),
                });
                view.ask_skills(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn preview_skill(&mut self, tool: SkillTool, line: SkillLine, cx: &mut Context<Self>) {
        let id = line.id(tool);
        if self
            .skill_preview
            .as_ref()
            .is_some_and(|(open, _)| *open == id)
        {
            self.skill_preview = None;
            cx.notify();
            return;
        }
        self.skill_preview = Some((id.clone(), t::settings::skill_loading_changes().into()));
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let text = cx
                .background_executor()
                .spawn(async move { skills_models::preview(&actions, tool, &line) })
                .await
                .unwrap_or_else(|error| error);
            this.update(cx, |view, cx| {
                if let Some((open, preview)) = &mut view.skill_preview {
                    if *open == id {
                        *preview = text;
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn update_skill(&mut self, tool: SkillTool, line: SkillLine, cx: &mut Context<Self>) {
        if self.skills_busy {
            return;
        }
        self.skills_busy = true;
        self.skills_result = None;
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { skills_models::update(&actions, tool, &line) })
                .await;
            this.update(cx, |view, cx| {
                view.skills_busy = false;
                view.skill_preview = None;
                view.skills_result = Some(match reply {
                    Ok(done) => (done.to_owned(), false),
                    Err(error) => (error, true),
                });
                view.ask_skills(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn refresh_models(&mut self, cx: &mut Context<Self>) {
        if self.models_refreshing {
            return;
        }
        self.models_refreshing = true;
        self.models_result = None;
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { skills_models::refresh_models(&actions) })
                .await;
            this.update(cx, |view, cx| {
                view.models_refreshing = false;
                view.models_result = Some(models_refresh::summary(reply));
                view.ask_skills(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn open_override(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.models.file().and_then(|f| f.path.clone()) else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        match notchling_engine::catalog::override_file::ensure(&path) {
            Ok(made) => {
                self.skills_result = None;
                cx.open_with_system(&path);
                if made {
                    self.ask_skills(cx);
                }
            }
            Err(why) => {
                self.skills_result = Some((t::settings::override_failed(&why), true));
            }
        }
        cx.notify();
    }

    fn preference_card(
        &self,
        row: &crate::sheets::settings::Row,
        n: usize,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let marked = self.marks(row.key);
        card(a).child(
            div()
                .relative()
                .when(marked, |r| {
                    r.rounded(px(RADIUS_MD))
                        .fill(Ink::AccentWash, a)
                        .child(self.reveal_probe())
                })
                .px(px(14.0))
                .py(px(8.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .min_h(px(24.0))
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            label(row.title, TypeRole::Body, Ink::Text, a)
                                .flex_1()
                                .min_w(px(0.0)),
                        )
                        .child(self.field(row, n, a, cx)),
                )
                .children(about(row).map(|text| label(text, TypeRole::Meta, Ink::TextFaint, a))),
        )
    }

    fn skills_handlers(&self, cx: &mut Context<Self>) -> SkillsHandlers {
        let preview = cx.entity().downgrade();
        let update = preview.clone();
        SkillsHandlers {
            preview: Rc::new(move |tool, line, cx| {
                preview
                    .update(cx, |this, cx| this.preview_skill(tool, line, cx))
                    .ok();
            }),
            update: Rc::new(move |tool, line, cx| {
                update
                    .update(cx, |this, cx| this.update_skill(tool, line, cx))
                    .ok();
            }),
            reinstall: Rc::new(cx.listener(|this, _, _, cx| this.reinstall_skills(cx))),
            refresh_models: Rc::new(cx.listener(|this, _, _, cx| this.refresh_models(cx))),
            open_override: Rc::new(cx.listener(|this, _, _, cx| this.open_override(cx))),
            reload: Rc::new(cx.listener(|this, _, _, cx| {
                this.skills_result = None;
                this.ask_skills(cx);
            })),
        }
    }

    pub(super) fn render_skills(
        &self,
        read: &dyn Fn(&str) -> Option<Value>,
        n: usize,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let handlers = self.skills_handlers(cx);
        let state = SkillsPageState {
            skills: &self.skills,
            models: &self.models,
            busy: self.skills_busy,
            result: self.skills_result.as_ref(),
            refreshing: self.models_refreshing,
            refresh_result: self.models_result.as_ref(),
            preview: self.skill_preview.as_ref(),
        };
        let preference = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.preference_card(&skills_auto_update_row(read), n, a, cx));
        skills_page(&state, &handlers, preference, a, cx)
    }
}
