use gpui::{div, prelude::*, px, ClickEvent, Context, Div, SharedString};
use notchling_engine::contract::SessionAction;
use notchling_kit::labels::Corner;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, icon, label, KitPart};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::row_menu::RowMenu;
use super::vault_cards::card_frame;
use super::ChatView;
use crate::chat::data::Session;
use crate::chat::folder_gone::is_gone;

pub(super) fn gone_folder<'a>(view: &'a ChatView) -> Option<&'a Session> {
    if view.loading {
        return None;
    }
    view.selected_session()
        .filter(|s| is_gone(&view.folders_gone, &s.agent))
}

pub(super) fn strip(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> Option<Div> {
    let session = gone_folder(view)?;
    let id = session.agent.id.clone();
    let remove = button(
        SharedString::from("folder-gone-remove"),
        t::chat::remove_session(),
        ButtonKind::Secondary,
        PartState::Rest,
        a,
    )
    .flex_shrink_0()
    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
        this.row_menu = Some(RowMenu {
            row_id: id.clone(),
            at: event.position(),
            confirm_remove: false,
        });
        this.run_session_action(&id, SessionAction::Remove, cx);
    }));
    let start = button(
        SharedString::from("folder-gone-new"),
        t::chat::new_session(),
        ButtonKind::Secondary,
        PartState::Rest,
        a,
    )
    .flex_shrink_0()
    .on_click(cx.listener(|this, _, _, cx| this.open_new_session(cx)));
    Some(
        card_frame(a)
            .flex()
            .items_start()
            .gap(px(8.0))
            .p(px(8.0))
            .child(icon(
                Icon::Warning,
                TypeRole::Label.spec().size,
                Ink::TextMuted,
                a,
            ))
            .child(div().flex_1().min_w(px(0.0)).child(label(
                &t::chat::folder_gone(&session.agent.cwd),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            )))
            .child(remove)
            .child(start)
            .debug_selector(|| "chat-folder-gone".to_owned())
            .part_at("Folder Gone Strip", Corner::TopTrailing, a, cx),
    )
}

pub(super) fn gone_note(cwd: &str) -> Option<String> {
    notchling_engine::tools::folder::is_gone(cwd)
        .then(|| format!("\x1b[2m{}\x1b[0m\r\n", t::chat::terminal_folder_gone(cwd)))
}
