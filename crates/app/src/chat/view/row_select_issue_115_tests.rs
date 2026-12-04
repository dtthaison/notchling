use std::cell::Cell;

use gpui::{div, px, Context, ParentElement, Render, TestAppContext};

use super::*;
use crate::chat::blocks::markdown_blocks;
use crate::chat::markdown_cache::{Cache, Message};
use crate::chat::view::markdown::{self, Sel};

struct TableReply {
    row: SharedString,
    message: Message,
    state: SelState,
}

impl Render for TableReply {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let next = Cell::new(0);
        let sel = Sel::Row {
            row: &self.row,
            next: &next,
            state: &self.state,
            run: false,
        };
        div()
            .relative()
            .w(px(400.0))
            .child(listener(self.state.clone(), WeakEntity::new_invalid()))
            .child(markdown::render(
                &self.row,
                &sel,
                &self.message,
                Appearance::Dark,
                cx,
            ))
    }
}

#[gpui::test]
fn row_select_issue_115_drag_copies_text_from_the_second_table_column(cx: &mut TestAppContext) {
    let row = SharedString::from("reply");
    let state = SelState::default();
    state.borrow_mut().rows.insert(row.clone(), 0);
    let message = Cache::default().message(
        &row,
        include_str!("../../../tests/fixtures/chat-table-select.md"),
        "",
    );
    let blocks = markdown_blocks(&message);
    let (_, view) = cx.add_window_view(|_, _| TableReply {
        row: row.clone(),
        message,
        state: state.clone(),
    });
    view.update(|window, cx| window.draw(cx).clear());

    let block = 4;
    let (start, end, padding) = {
        let frame = state.borrow();
        let cell = frame.note(&row, block).expect("the second body cell");
        assert_eq!(cell.text, blocks[usize::from(block)]);
        let inside = |index| {
            let mut p = cell.layout.position_for_index(index).expect("byte in cell");
            p.x += px(0.5);
            p.y += cell.layout.line_height() / 2.0;
            p
        };
        let end = inside(10);
        let mut padding = end;
        padding.x = cell.layout.bounds().right() + px(1.0);
        (inside(2), end, padding)
    };
    let model = [(row, blocks)];

    view.simulate_mouse_down(start, MouseButton::Left, Default::default());
    view.simulate_mouse_move(end, MouseButton::Left, Default::default());
    assert_eq!(
        copied(&state.borrow().selection, &model).as_deref(),
        Some("copyable")
    );

    view.simulate_mouse_move(padding, MouseButton::Left, Default::default());
    view.simulate_mouse_up(padding, MouseButton::Left, Default::default());
    assert_eq!(
        copied(&state.borrow().selection, &model).as_deref(),
        Some("copyable cell")
    );
}
