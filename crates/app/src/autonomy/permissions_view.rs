use gpui::{div, prelude::*, px, Context, Div, SharedString};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::permissions::{state_line, Switch};
use super::view::AutonomyView;
use super::wire;

impl AutonomyView {
    pub(super) fn reload_permissions(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.project.clone() else {
            return;
        };
        self.ask(wire::permissions(&project), cx, |view, reply, _| {
            view.model.permissions.loaded(reply.map_err(|f| f.message));
        });
    }

    fn flip_permission(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(project) = self.model.project.clone() else {
            return;
        };
        let Some(on) = self.model.permissions.begin(name) else {
            return;
        };
        cx.notify();
        if on {
            self.ask(
                wire::permission_off(&project, name),
                cx,
                |view, reply, cx| {
                    view.model
                        .permissions
                        .turned_off(reply.map_err(|f| f.message));
                    view.reload_permissions(cx);
                },
            );
        } else {
            self.ask(
                wire::permission_ask(&project, name),
                cx,
                |view, reply, cx| {
                    view.model.permissions.asked(reply.map_err(|f| f.message));
                    view.reload_permissions(cx);
                },
            );
        }
    }

    fn switch_row(&self, switch: &Switch, a: Appearance, cx: &mut Context<Self>) -> Div {
        let name = switch.name.clone();
        let busy = self.model.permissions.busy;
        let words = if switch.on {
            t::settings::github_switch_turn_off()
        } else {
            t::settings::github_switch_ask()
        };
        let state = if busy {
            PartState::Disabled
        } else {
            PartState::Rest
        };
        let kind = if switch.on {
            ButtonKind::Secondary
        } else {
            ButtonKind::Primary
        };
        let id = SharedString::from(format!("github-switch-{}", switch.name));
        let press = button(id, words, kind, state, a).when(!busy, |b| {
            b.on_click(cx.listener(move |this, _, _, cx| this.flip_permission(&name, cx)))
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(label(&state_line(switch), TypeRole::Label, Ink::Text, a))
                    .child(label(&switch.detail, TypeRole::Meta, Ink::TextFaint, a)),
            )
            .child(press)
    }

    pub(super) fn permissions_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut block = card(a)
            .p(px(SPACE[2]))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(label(
                t::settings::github_switches_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ))
            .child(label(
                t::settings::github_switches_intro(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        if self.model.permissions.switches.is_empty() {
            let text = match &self.model.permissions.error {
                Some(why) => t::settings::autonomy_failed(why),
                None => t::settings::autonomy_loading().to_owned(),
            };
            return block.child(label(&text, TypeRole::Label, Ink::TextMuted, a));
        }
        for switch in self.model.permissions.switches.clone() {
            block = block.child(self.switch_row(&switch, a, cx));
        }
        if let Some(note) = &self.model.permissions.note {
            block = block.child(label(note, TypeRole::Meta, Ink::TextMuted, a));
        }
        if let Some(why) = &self.model.permissions.error {
            block = block.child(label(
                &t::settings::autonomy_failed(why),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        block
    }
}
