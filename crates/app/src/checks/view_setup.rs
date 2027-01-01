use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::{wire, ChecksView};

impl ChecksView {
    pub(super) fn request_setup(&mut self, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        let Some(project) = self.sets.begin_setup() else {
            return;
        };
        cx.notify();
        let request = wire::setup(&project, None);
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.sets.setup_finished(reply.map_err(|f| f.message));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn empty_sets(
        &self,
        mut section: Div,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(label(
                t::settings::checks_sets_none(),
                TypeRole::Label,
                Ink::TextMuted,
                a,
            ));
        if self.sets.can_draft {
            let state = if self.sets.setup_busy || self.actions.is_none() {
                PartState::Disabled
            } else {
                PartState::Rest
            };
            let mut set_up = button(
                "checks-set-up",
                t::settings::checks_set_up(),
                ButtonKind::Primary,
                state,
                a,
            );
            if state == PartState::Rest {
                set_up = set_up.on_click(cx.listener(|this, _, _, cx| this.request_setup(cx)));
            }
            row = row.child(set_up.flex_shrink_0());
        }
        section = section.child(row);
        if let Some(note) = &self.sets.setup_note {
            section = section.child(label(note, TypeRole::Meta, Ink::TextMuted, a));
        }
        section
    }

    pub(super) fn picker(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut row = div().flex().flex_wrap().gap(px(6.0));
        let chosen = self.model.chosen.clone();
        for (i, project) in self.model.projects().into_iter().enumerate() {
            let kind = if chosen.as_deref() == Some(project.as_str()) {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let name = project.rsplit('/').next().unwrap_or(&project).to_owned();
            let target = project.clone();
            row = row.child(
                button(("checks-project", i), &name, kind, PartState::Rest, a).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.model.choose(&target);
                        this.load_sets(cx);
                        cx.notify();
                    }),
                ),
            );
        }
        row
    }
}
