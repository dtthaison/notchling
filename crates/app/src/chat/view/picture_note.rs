use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::labels::Corner;
use notchling_kit::metric::SIDE_PADDING;
use notchling_kit::ui::{label, KitPart};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::composer::reply_box_files;
use super::tool::adapter;
use super::ChatView;

fn note(sends_pictures: Option<bool>, picture_in_box: bool) -> Option<&'static str> {
    (picture_in_box && sends_pictures == Some(false)).then(t::chat::pictures_not_sent)
}

pub(super) fn row(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> Option<Div> {
    let session = view.selected_session()?;
    let sends = adapter(session).sends_pictures(view, session);
    if sends != Some(false) {
        return None;
    }
    let picture = reply_box_files(view, &session.agent.id, cx)
        .iter()
        .any(|(path, _)| crate::chat::drops::is_image(path));
    let words = note(sends, picture)?;
    Some(
        div()
            .mx(px(SIDE_PADDING))
            .pb(px(6.0))
            .child(label(words, TypeRole::Meta, Ink::TextMuted, a))
            .debug_selector(|| "chat-picture-note".to_owned())
            .part_at("Picture Notice", Corner::Trailing, a, cx),
    )
}

#[cfg(test)]
#[path = "picture_note_tests.rs"]
mod tests;
