use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, label};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::merge::{
    disagreement_line, length_line, maintainer_line, numbers_line, state_line, MergeRead,
};
use super::view::AutonomyView;
use super::wire;

impl AutonomyView {
    pub(super) fn reload_merge(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.project.clone() else {
            return;
        };
        self.ask(wire::merge_status(&project), cx, |view, reply, _| {
            view.model.merge.loaded(reply.map_err(|f| f.message));
        });
    }

    fn ask_merge(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.project.clone() else {
            return;
        };
        if !self.model.merge.begin_ask() {
            return;
        }
        cx.notify();
        self.ask(wire::merge_ask(&project), cx, |view, reply, cx| {
            view.model.merge.asked(reply.map_err(|f| f.message));
            view.reload_merge(cx);
        });
    }

    fn turn_merge_off(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.model.project.clone() else {
            return;
        };
        if !self.model.merge.begin_off() {
            return;
        }
        cx.notify();
        self.ask(wire::merge_off(&project), cx, |view, reply, cx| {
            view.model.merge.turned_off(reply.map_err(|f| f.message));
            view.reload_merge(cx);
        });
    }

    fn merge_buttons(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let state = |on: bool| {
            if on {
                PartState::Rest
            } else {
                PartState::Disabled
            }
        };
        let can_ask = self.model.merge.can_ask();
        let can_off = self.model.merge.can_turn_off();
        let ask = button(
            "autonomy-merge-ask",
            t::settings::autonomy_merge_ask(),
            ButtonKind::Primary,
            state(can_ask),
            a,
        )
        .when(can_ask, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.ask_merge(cx)))
        });
        let off = button(
            "autonomy-merge-off",
            t::settings::autonomy_merge_turn_off(),
            ButtonKind::Secondary,
            state(can_off),
            a,
        )
        .when(can_off, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.turn_merge_off(cx)))
        });
        div().flex().gap(px(8.0)).child(ask).child(off)
    }

    fn merge_missing(&self, read: &MergeRead, a: Appearance) -> Div {
        let mut block = div().flex().flex_col().gap(px(2.0));
        if read.missing.is_empty() {
            return block.child(label(
                t::settings::autonomy_merge_ready(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        block = block.child(label(
            t::settings::autonomy_merge_missing(),
            TypeRole::Label,
            Ink::Text,
            a,
        ));
        for text in &read.missing {
            block = block.child(label(text, TypeRole::Meta, Ink::TextMuted, a));
        }
        block
    }

    fn merge_shadow(&self, read: &MergeRead, a: Appearance) -> Div {
        let mut block = div().flex().flex_col().gap(px(8.0)).child(label(
            t::settings::autonomy_shadow_title(),
            TypeRole::Label,
            Ink::Text,
            a,
        ));
        block = block.child(self.shadow_level(t::settings::autonomy_tiered(), read, a));
        if let Some(full) = &read.full {
            block = block.child(self.shadow_level(t::settings::autonomy_full(), full, a));
        }
        block
    }

    fn shadow_level(&self, name: &str, read: &MergeRead, a: Appearance) -> Div {
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(label(name, TypeRole::Label, Ink::Text, a))
            .child(label(
                &numbers_line(read),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ))
            .child(label(
                &maintainer_line(read),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ))
            .child(label(&length_line(read), TypeRole::Meta, Ink::TextFaint, a))
            .child(label(
                t::settings::autonomy_shadow_disagreements(),
                TypeRole::Label,
                Ink::Text,
                a,
            ));
        if read.disagreements.is_empty() {
            return block.child(label(
                t::settings::autonomy_shadow_none(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        }
        for row in &read.disagreements {
            block = block.child(label(
                &disagreement_line(row),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        block
    }

    pub(super) fn merge_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut block = card(a)
            .p(px(SPACE[2]))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(label(
                t::settings::autonomy_merge_title(),
                TypeRole::Heading,
                Ink::Text,
                a,
            ));
        let Some(read) = self.model.merge.read.clone() else {
            let text = match &self.model.merge.error {
                Some(why) => t::settings::autonomy_failed(why),
                None => t::settings::autonomy_loading().to_owned(),
            };
            return block.child(label(&text, TypeRole::Label, Ink::TextMuted, a));
        };
        block = block
            .child(label(state_line(&read), TypeRole::Label, Ink::Text, a))
            .child(self.merge_buttons(a, cx));
        if let Some(note) = &self.model.merge.note {
            block = block.child(label(note, TypeRole::Meta, Ink::TextMuted, a));
        }
        if let Some(why) = &self.model.merge.error {
            block = block.child(label(
                &t::settings::autonomy_failed(why),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        block
            .child(self.merge_missing(&read, a))
            .child(self.merge_shadow(&read, a))
    }
}
