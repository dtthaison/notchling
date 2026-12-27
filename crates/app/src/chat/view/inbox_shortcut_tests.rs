use std::path::Path;

use gpui::{AppContext as _, TestAppContext};

use crate::chat::data::DataRoot;
use crate::chat::view::ChatView;

#[gpui::test]
fn closing_by_the_shortcut_names_the_app_to_go_back_to(cx: &mut TestAppContext) {
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            ChatView::new(DataRoot::fixture(&fixture), window, cx)
        })
    });
    chat.update(window, |view, cx| {
        view.show_inbox_first(Some(42), cx);
        assert!(view.inbox_shown());
        assert_eq!(view.dismiss_inbox(cx), Some(42));
        assert!(!view.inbox_shown());
        view.show_inbox_first(Some(7), cx);
        view.toggle_inbox(cx);
        view.toggle_inbox(cx);
        assert_eq!(view.dismiss_inbox(cx), None, "opened by the bell since");
    });
}
