use gpui::{div, prelude::*, px, Div};
use notchling_kit::ui::label;
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::build::{step_ink, step_word, Checks};
use super::items_view::dot;
use super::room::Room;
use super::room_view::section;
use super::view::BotsView;

fn check_counts(checks: &Checks, a: Appearance) -> Div {
    let mut out = div().flex().flex_wrap().items_center().gap(px(12.0));
    let parts = [
        (
            checks.passed,
            Ink::Done,
            t::bots::room_checks_passed(&checks.passed.to_string()),
        ),
        (
            checks.failed,
            Ink::Expired,
            t::bots::room_checks_failed(&checks.failed.to_string()),
        ),
        (
            checks.running,
            Ink::Working,
            t::bots::room_checks_running(&checks.running.to_string()),
        ),
    ];
    for (count, ink, text) in parts {
        if count > 0 {
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(dot(ink, a))
                    .child(label(&text, TypeRole::Body, Ink::Text, a)),
            );
        }
    }
    out
}

impl BotsView {
    pub(super) fn room_progress(&self, room: &Room, a: Appearance) -> Option<Div> {
        if !room.shows_progress() {
            return None;
        }
        let mut out = section(t::bots::room_progress(), a);
        if let Some(step) = room.step {
            out = out.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot(step_ink(step), a))
                    .child(label(step_word(step), TypeRole::Body, Ink::Text, a)),
            );
        }
        if let Some(progress) = &room.progress {
            if progress.checks.any() {
                out = out.child(check_counts(&progress.checks, a));
            }
        }
        for fact in room.progress_facts() {
            out = out.child(label(&fact, TypeRole::Meta, Ink::TextMuted, a));
        }
        Some(out)
    }

    pub(super) fn room_proof(&self, room: &Room, a: Appearance) -> Option<Div> {
        let proof = room.proof.as_ref()?;
        let mut out = section(t::bots::room_proof(), a);
        for line in &proof.lines {
            out = out.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(dot(line.ink, a))
                    .child(div().flex_1().min_w(px(0.0)).child(label(
                        &line.text,
                        TypeRole::Body,
                        Ink::Text,
                        a,
                    ))),
            );
        }
        Some(out)
    }
}
