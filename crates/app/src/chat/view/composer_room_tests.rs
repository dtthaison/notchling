use std::path::Path;

use gpui::{px, size, Bounds, Pixels, TestAppContext, VisualTestContext};

use super::super::ChatView;
use crate::chat::data::DataRoot;
use crate::chat::loader::Loader;
use crate::chat::prompts::Preview;

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

#[gpui::test]
fn the_reply_box_stays_inside_the_window_under_each_prompt(cx: &mut TestAppContext) {
    for preview in [
        Preview::Question,
        Preview::QuestionLong,
        Preview::QuestionLongMulti,
        Preview::Permission,
        Preview::PermissionExpanded,
        Preview::PermissionFile,
        Preview::PermissionFailed,
        Preview::Dialog,
    ] {
        let (_chat, view) = cx.add_window_view(move |window, cx| {
            let root =
                DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
            let mut loader = Loader::new(root.clone());
            let loaded = loader.load(None, super::super::now_ms());
            let mut view = ChatView::new(root, window, cx);
            view.apply(None, loader, loaded, cx);
            view.prompt.apply_preview(preview);
            notchling_kit::ui::set_parts(cx, true);
            view
        });
        for height in [780.0, 560.0, 420.0] {
            view.simulate_resize(size(px(1000.0), px(height)));
            view.update(|window, cx| window.draw(cx).clear());
            let card = bounds(view, "chat-reply-card");
            let area = bounds(view, "chat-composer");
            assert!(
                card.top() >= px(0.0) && area.bottom() <= px(height) + px(0.5),
                "{preview:?} at {height}: card {card:?}, area {area:?}"
            );
        }
    }
}
