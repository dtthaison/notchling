use std::sync::Arc;

use gpui::{div, prelude::*, px, size, Context, Entity, TestAppContext, VisualTestContext, Window};
use serde_json::Map;

use super::SettingsView;
use crate::accounts::renders::{snapshot, Shown};
use crate::accounts::store::Accounts;
use crate::acting::Acting;
use crate::actions::Actions;
use crate::mac::shell::AppAccounts;
use crate::sheets::agents::{Page, Tool};
use crate::sheets::view::Acts;
use crate::sheets::{delegate_pool_rows, delegate_rows};

struct Host(Entity<SettingsView>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

fn drawn<'a>(
    cx: &'a mut TestAppContext,
    page: Page,
    mark: &str,
    (width, height): (f32, f32),
) -> (Entity<SettingsView>, &'a mut VisualTestContext) {
    let mark = mark.to_owned();
    let (host, cx) = cx.add_window_view(move |_, cx| {
        let acts = Acts {
            actions: Arc::new(Actions::fixed(Acting::Off)),
            sessions: None,
        };
        let view = cx.new(|_| {
            let view = SettingsView::new(None, acts)
                .with_page(page)
                .with_values(Map::new());
            if mark.is_empty() {
                view
            } else {
                view.with_mark(&mark)
            }
        });
        Host(view)
    });
    let settings = host.read_with(cx, |host, _| host.0.clone());
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    (settings, cx)
}

#[gpui::test]
fn the_chrome_row_is_marked_on_the_claude_code_page(cx: &mut TestAppContext) {
    let (_, cx) = drawn(
        cx,
        Page::Agent(Tool::ClaudeCode),
        "claudeUseChrome",
        (1240.0, 900.0),
    );
    assert!(cx.debug_bounds("settings-marked").is_some());
}

#[gpui::test]
fn the_skills_update_row_is_marked_on_models_and_costs(cx: &mut TestAppContext) {
    let (_, cx) = drawn(cx, Page::Costs, "skillsAutoUpdate", (1240.0, 900.0));
    assert!(cx.debug_bounds("settings-marked").is_some());
}

#[gpui::test]
fn a_marked_row_far_down_is_scrolled_into_view(cx: &mut TestAppContext) {
    let (view, cx) = drawn(cx, Page::Notch, "", (1240.0, 360.0));
    view.update(cx, |v, cx| {
        v.mark(Some("attentionLevel".to_owned()));
        cx.notify();
    });
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.draw(cx).clear();
        });
    }
    let row = cx.debug_bounds("settings-marked").expect("the marked row");
    assert!(
        f32::from(row.top()) >= 0.0 && f32::from(row.bottom()) <= 360.0,
        "{row:?}"
    );
}

#[gpui::test]
fn opening_a_key_without_a_row_leaves_nothing_to_reveal(cx: &mut TestAppContext) {
    let (view, cx) = drawn(cx, Page::General, "", (1240.0, 900.0));
    for key in ["semanticPaused", "costPreset"] {
        view.update(cx, |v, cx| {
            v.open_at(key, cx);
            assert!(v.highlight.is_none() && !v.reveal.get(), "{key}");
        });
    }
    view.update(cx, |v, cx| {
        v.open_at("limitMode", cx);
        assert!(v.marks("limitMode") && v.reveal.get());
    });
}

#[gpui::test]
fn opening_a_delegate_account_list_marks_its_row(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(AppAccounts(Arc::new(Accounts::fixed(snapshot(
            Shown::Claude,
        )))));
    });
    let (view, cx) = drawn(cx, Page::General, "", (1240.0, 900.0));
    for key in [delegate_rows::KEY, delegate_pool_rows::CODEX] {
        view.update(cx, |v, cx| {
            v.open_at(key, cx);
            assert!(v.marks(key) && v.reveal.get(), "{key}");
        });
    }
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    assert!(cx.debug_bounds("settings-marked").is_some());
}

fn title_keeps_its_width(cx: &mut VisualTestContext, name: &'static str) {
    let title = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} was not laid out"));
    assert!(
        title.size.width >= px(120.0),
        "{name} is {:?} wide",
        title.size.width
    );
}

#[gpui::test]
fn the_limit_modes_keep_their_titles_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_, cx) = drawn(cx, Page::Limits, "", (380.0, 900.0));
    title_keeps_its_width(cx, "setting-title-limitMode");
}

#[gpui::test]
fn a_narrow_window_keeps_every_page_reachable(cx: &mut TestAppContext) {
    let (view, cx) = drawn(cx, Page::General, "", (420.0, 900.0));
    assert!(cx.debug_bounds("settings-pages-button").is_some());
    view.update(cx, |v, cx| {
        v.pages_open = true;
        cx.notify();
    });
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    assert!(cx.debug_bounds("settings-page-limits").is_some());
}
