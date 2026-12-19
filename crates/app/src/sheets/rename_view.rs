use gpui::{div, prelude::*, px, Context, Entity, EventEmitter, Render, Subscription, Window};
use notchling_kit::metric::{RADIUS_CARD, RADIUS_MD, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, hsla, label, window_appearance, KitStyled, TextEditor, TextEditorEvent,
};
use notchling_kit::{Icon, Ink, TypeRole};
use notchling_locale as t;

use super::header::sheet_header;
use super::view::Dismiss;

pub const WIDTH: f32 = 440.0;

pub struct Renamed {
    pub id: String,
    pub name: String,
}

pub struct RenameView {
    id: String,
    name: Entity<TextEditor>,
    _events: Subscription,
}

impl EventEmitter<Dismiss> for RenameView {}
impl EventEmitter<Renamed> for RenameView {}

impl RenameView {
    pub fn new(id: &str, current: &str, cx: &mut Context<Self>) -> RenameView {
        let name = cx.new(|cx| TextEditor::new(t::chat::rename_placeholder(), 1, cx));
        name.update(cx, |editor, cx| editor.set_text(current, cx));
        let events = cx.subscribe(&name, |this, _, event: &TextEditorEvent, cx| {
            if matches!(event, TextEditorEvent::Submit) {
                this.save(cx);
            }
        });
        RenameView {
            id: id.to_owned(),
            name,
            _events: events,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text().to_owned();
        cx.emit(Renamed {
            id: self.id.clone(),
            name,
        });
        cx.emit(Dismiss);
    }
}

impl Render for RenameView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let focused = self.name.read(cx).is_focused(window);
        let field = div()
            .id("rename-field")
            .p(px(8.0))
            .rounded(px(RADIUS_MD))
            .fill(Ink::Raised, a)
            .border(px(1.0))
            .border_color(hsla(
                if focused { Ink::Accent } else { Ink::Hairline }.color(a),
            ))
            .child(
                div()
                    .kit_type(TypeRole::Body)
                    .ink(Ink::Text, a)
                    .child(self.name.clone()),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.name.read(cx).focus(window);
            }));
        let save = button(
            "rename-save",
            t::chat::rename_save(),
            ButtonKind::Primary,
            PartState::Rest,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .child(sheet_header(
                Icon::Check,
                t::chat::rename_sheet_title(),
                Vec::new(),
                a,
                cx,
            ))
            .child(
                div()
                    .p(px(SIDE_PADDING))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(field)
                    .child(label(
                        t::chat::rename_sheet_hint(),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    )),
            )
            .child(
                div()
                    .px(px(SIDE_PADDING))
                    .py(px(12.0))
                    .flex()
                    .justify_end()
                    .border_t(px(1.0))
                    .border_color(hsla(Ink::Hairline.color(a)))
                    .child(save),
            )
    }
}
