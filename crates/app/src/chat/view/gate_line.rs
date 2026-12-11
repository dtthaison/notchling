use gpui::{div, prelude::*, px, Context, Div};
use notchling_engine::sessions::AgentGroup;
use notchling_kit::labels::Corner;
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::ui::{icon, label, KitPart};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};

use super::ChatView;
use crate::chat::gate_feed::{GateRow, Verdict};

pub const GATE_ENV: &str = "NOTCHLING_RENDER_GATE";

pub fn preview(kind: &str) -> Option<GateRow> {
    let (verdict, why, attempt) = match kind {
        "block" => (Verdict::Block, None, 2),
        "gave_up" => (Verdict::GaveUp, None, 3),
        "pass" => (Verdict::Pass, Some("green".to_owned()), 0),
        _ => return None,
    };
    Some(GateRow {
        verdict,
        why,
        reason: (verdict != Verdict::Pass).then(|| "Checks failed: test (exit 101)".to_owned()),
        attempt,
        project: "/work/app".to_owned(),
        at: "2026-12-10T19:00:00Z".to_owned(),
    })
}

pub fn shown(row: &GateRow, group: AgentGroup) -> bool {
    group != AgentGroup::Working && (row.failed() || row.why.as_deref() == Some("green"))
}

pub(super) fn line(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> Option<Div> {
    let session = view.selected_session()?;
    let row = view
        .gate_preview
        .clone()
        .or_else(|| view.source.gate(&session.agent))?;
    if !shown(&row, session.agent.group) {
        return None;
    }
    let (shape, ink) = if row.failed() {
        (Icon::Warning, Ink::Needs)
    } else {
        (Icon::Check, Ink::Done)
    };
    Some(
        div()
            .mx(px(SIDE_PADDING))
            .pb(px(6.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(icon(shape, TypeRole::Meta.spec().size, ink, a))
            .child(div().flex_1().min_w(px(0.0)).child(label(
                &row.line(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            )))
            .part_at("Gate Line", Corner::TopTrailing, a, cx),
    )
}

#[cfg(test)]
#[path = "gate_line_tests.rs"]
mod tests;
