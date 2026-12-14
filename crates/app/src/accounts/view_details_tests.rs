use std::sync::Arc;

use gpui::{px, size, TestAppContext, VisualTestContext};
use notchling_kit::metric::SIDE_PADDING;

use super::super::model::Tab;
use super::super::model::{CLAUDE_CODE, CODEX};
use super::super::renders::{self, Shown};
use super::super::store::Accounts;
use super::super::view::AccountsView;
use crate::switches::feed::SwitchFeed;

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, cx| w.draw(cx).clear());
}

fn open<'a>(cx: &'a mut TestAppContext, shown: Shown, provider: &str) -> &'a mut VisualTestContext {
    let store = Arc::new(Accounts::fixed(renders::snapshot(shown)));
    let feed = Arc::new(SwitchFeed::fixed(renders::switches(shown)));
    let (_, cx) = cx.add_window_view(|_, cx| {
        AccountsView::fixed(store, feed, provider, Tab::Accounts, renders::NOW, cx)
    });
    cx.simulate_resize(size(px(960.), px(640.)));
    draw(cx);
    draw(cx);
    cx
}

fn bars_fill_the_pane(cx: &mut VisualTestContext) -> usize {
    let pane = cx.debug_bounds("accounts-details").expect("details pane");
    let content = f32::from(pane.size.width) - 2.0 * SIDE_PADDING;
    let mut seen = 0;
    for label in [
        "5 hours",
        "Week",
        "Week (Opus)",
        "Sonnet",
        "Session",
        "Weekly",
    ] {
        let name: &'static str = Box::leak(format!("detail-bar-{label}").into_boxed_str());
        let Some(bar) = cx.debug_bounds(name) else {
            continue;
        };
        seen += 1;
        assert!(
            f32::from(bar.size.width) >= 0.9 * content,
            "{label}: bar {:?} in content {content}",
            bar.size.width
        );
    }
    seen
}

#[gpui::test]
fn claude_detail_bars_fill_the_pane(cx: &mut TestAppContext) {
    let cx = open(cx, Shown::Claude, CLAUDE_CODE);
    assert!(bars_fill_the_pane(cx) > 0);
}

#[gpui::test]
fn codex_detail_bars_fill_the_pane(cx: &mut TestAppContext) {
    let cx = open(cx, Shown::Codex, CODEX);
    assert!(bars_fill_the_pane(cx) > 0);
}
