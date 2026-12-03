use std::path::Path;

use gpui::{px, size, Bounds, Pixels, TestAppContext, VisualTestContext};

use super::{ChatView, Preview};
use crate::chat::data::DataRoot;
use crate::chat::loader::Loader;

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

#[gpui::test]
fn every_option_has_a_full_row_inside_the_chat_card(cx: &mut TestAppContext) {
    for preview in [Preview::QuestionLong, Preview::QuestionLongMulti] {
        let (chat, view) = cx.add_window_view(move |window, cx| {
            let root =
                DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
            let mut loader = Loader::new(root.clone());
            let loaded = loader.load(None, super::now_ms());
            let mut view = ChatView::new(root, window, cx);
            view.apply(None, loader, loaded, cx);
            view.prompt.apply_preview(preview);
            notchling_kit::ui::set_parts(cx, true);
            view
        });
        for width in [1240.0, 880.0] {
            view.simulate_resize(size(px(width), px(780.0)));
            view.update(|window, cx| window.draw(cx).clear());
            let frame = bounds(view, "chat-prompt-frame");
            let answer = bounds(view, "chat-question-answer");
            let mut last = frame.top();
            for selector in [
                "chat-question-option-0",
                "chat-question-option-1",
                "chat-question-option-2",
                "chat-question-option-3",
            ] {
                let row = bounds(view, selector);
                assert_eq!(row.left(), answer.left(), "{selector}: {row:?}");
                assert_eq!(row.right(), answer.right(), "{selector}: {row:?}");
                assert!(
                    row.top() >= last && row.bottom() <= answer.top(),
                    "{selector}: {row:?}, answer {answer:?}"
                );
                assert!(
                    (px(42.0)..px(100.0)).contains(&row.size.height),
                    "{selector}: {row:?}"
                );
                last = row.bottom();
            }
            assert!(frame.bottom() <= px(780.0), "{frame:?}");
        }
        let last = bounds(view, "chat-question-option-3");
        view.simulate_mouse_move(last.center(), None, Default::default());
        view.update(|window, cx| window.draw(cx).clear());
        assert_eq!(bounds(view, "chat-question-option-3"), last);
        if preview == Preview::QuestionLongMulti {
            view.simulate_click(last.center(), Default::default());
            view.update(|_, cx| assert!(chat.read(cx).prompt.draft.is_picked(0, 4)));
        }
    }
}
