use gpui::{div, prelude::*, px, ClipboardItem, Context, Div};
use notchling_kit::labels::Corner;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, KitPart};
use notchling_kit::Appearance;
use notchling_locale as t;

use super::outbox_rows::both;
use super::ChatView;
use crate::chat::drafts::unsure_key;

pub(super) fn with_copy(line: Div, a: Appearance, cx: &Context<ChatView>) -> Div {
    let copy = button(
        "unsure-copy",
        t::chat::copy(),
        ButtonKind::Secondary,
        PartState::Rest,
        a,
    )
    .flex_shrink_0()
    .on_click(cx.listener(|this, _, _, cx| this.copy_unsure(cx)))
    .debug_selector(|| "chat-unsure-copy".to_owned())
    .part_at("Copy Change Button", Corner::Top, a, cx);
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(div().flex_1().min_w(px(0.0)).child(line))
        .child(copy)
}

impl ChatView {
    pub(super) fn keep_unsure(&mut self, row: &str, words: Option<String>, cx: &mut Context<Self>) {
        let key = unsure_key(row);
        let kept = self.tools.draft(&key).to_owned();
        if let Some(words) = words.filter(|words| *words != kept) {
            self.put_draft(&key, both(&kept, &words), cx);
        }
    }

    pub(super) fn unsure_here(&self) -> Option<&str> {
        let row = self.selected.as_deref()?;
        Some(self.tools.draft(&unsure_key(row))).filter(|words| !words.is_empty())
    }

    pub(super) fn copy_unsure(&mut self, cx: &mut Context<Self>) {
        let words = self.unsure_here().map(str::to_owned);
        let Some((row, words)) = self.selected.clone().zip(words) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(words));
        self.put_draft(&unsure_key(&row), String::new(), cx);
        self.tools.agy_note = Some((row, t::chat::copy_done()));
        cx.notify();
    }
}
