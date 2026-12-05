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
        let mut natural = None;
        for height in [780.0, 560.0, 420.0] {
            view.simulate_resize(size(px(1000.0), px(height)));
            view.update(|window, cx| window.draw(cx).clear());
            let card = bounds(view, "chat-reply-card");
            let area = bounds(view, "chat-composer");
            assert!(
                card.top() >= px(0.0) && area.bottom() <= px(height) + px(0.5),
                "{preview:?} at {height}: card {card:?}, area {area:?}"
            );
            let frame = view
                .debug_bounds("chat-prompt-frame")
                .map(|b| b.size.height);
            assert_eq!(
                *natural.get_or_insert(frame),
                frame,
                "{preview:?} at {height}"
            );
        }
    }
}

#[gpui::test]
fn a_banner_above_the_reply_box_keeps_its_height_in_a_short_window(cx: &mut TestAppContext) {
    let (_chat, view) = cx.add_window_view(move |window, cx| {
        let root = DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
        let mut loader = Loader::new(root.clone());
        let loaded = loader.load(None, super::super::now_ms());
        let mut view = ChatView::new(root, window, cx);
        view.apply(None, loader, loaded, cx);
        view.prompt.apply_preview(Preview::QuestionLongMulti);
        let mut conversation = (*view.conversation).clone();
        conversation.login_needed = true;
        view.conversation = std::sync::Arc::new(conversation);
        view.loading = false;
        notchling_kit::ui::set_parts(cx, true);
        view
    });
    let mut heights = Vec::new();
    for height in [780.0, 420.0] {
        view.simulate_resize(size(px(1000.0), px(height)));
        view.update(|window, cx| window.draw(cx).clear());
        heights.push(bounds(view, "chat-login-banner").size.height);
    }
    assert!(heights[0] > px(20.0), "{heights:?}");
    assert_eq!(heights[0], heights[1]);
}
