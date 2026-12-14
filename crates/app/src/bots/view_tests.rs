use gpui::{
    div, prelude::*, px, size, Context, Entity, Render, TestAppContext, VisualTestContext, Window,
};

use super::assistant::PersonalKey;
use super::assistant_view::AssistantView;
use super::browse::{entries, Selection};
use super::items::WorkBoard;
use super::model::Raw;
use super::renders::{board, Shown, NOW_MS};
use super::view::BotsView;

struct Host(Entity<BotsView>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

fn open_bots(
    cx: &mut TestAppContext,
    setup: impl FnOnce(&mut BotsView, &mut Context<BotsView>) + 'static,
) -> (Entity<BotsView>, &mut VisualTestContext) {
    let (host, cx) = cx.add_window_view(move |_, cx| {
        Host(cx.new(|cx| {
            let mut view = BotsView::fixed(board(Shown::Busy), NOW_MS, false, cx);
            setup(&mut view, cx);
            view
        }))
    });
    let view = cx.update(|_, cx| host.read(cx).0.clone());
    draw(cx);
    (view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.simulate_resize(size(px(960.0), px(640.0)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
}

fn choose(view: &mut BotsView, target: Option<PersonalKey>, cx: &mut Context<BotsView>) {
    let mut shown =
        super::renders_assistant::shown("bots-assistant-conversation").expect("the sample");
    shown.page = None;
    view.selected = Selection::Personal(target.clone());
    let page = cx.new(|cx| {
        let mut page = AssistantView::fixed(shown, NOW_MS, cx);
        page.target = target;
        page
    });
    view.attach(page.clone(), cx);
    page.update(cx, |_, cx| cx.notify());
}

#[gpui::test]
fn a_removed_personal_bot_stays_chosen_and_is_not_offered_for_set_up(cx: &mut TestAppContext) {
    let key = PersonalKey {
        organization: "personal".into(),
        bot: "helper".into(),
    };
    let chosen = key.clone();
    let (view, cx) = open_bots(cx, move |view, cx| choose(view, Some(chosen), cx));
    cx.update(|_, cx| {
        assert_eq!(view.read(cx).selected, Selection::Personal(Some(key)));
    });
    assert!(cx.debug_bounds("bots-assistant-gone").is_some());
    assert!(cx.debug_bounds("bots-assistant-none-card").is_none());
}

#[gpui::test]
fn a_missing_assistant_still_offers_set_up(cx: &mut TestAppContext) {
    let (view, cx) = open_bots(cx, |view, cx| choose(view, None, cx));
    cx.update(|_, cx| {
        assert_eq!(view.read(cx).selected, Selection::Personal(None));
    });
    assert!(cx.debug_bounds("bots-assistant-none-card").is_some());
    assert!(cx.debug_bounds("bots-assistant-gone").is_none());
}

#[gpui::test]
fn a_poll_without_a_work_list_keeps_the_one_on_screen(cx: &mut TestAppContext) {
    let (view, cx) = open_bots(cx, |view, _| {
        view.work = Some(WorkBoard::from_reply(&super::renders_work::work_list()));
    });
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.apply(&Raw::default(), cx);
            assert_eq!(view.selected, Selection::Work);
            assert!(view.work.as_ref().is_some_and(|w| !w.is_empty()));
        });
    });
}

#[gpui::test]
fn the_chosen_bot_of_a_quiet_project_keeps_its_row_with_the_fold_closed(cx: &mut TestAppContext) {
    let quiet = Selection::Project {
        project: "website".into(),
        bot: "reviewer".into(),
    };
    let (view, cx) = open_bots(cx, |_, _| {});
    let index = cx.update(|_, cx| {
        let view = view.read(cx);
        entries(view.board.as_ref(), &view.personal, "")
            .iter()
            .position(|row| row.selection == quiet)
            .expect("a quiet row")
    });
    let row: &'static str = format!("bots-entry-{index}").leak();
    assert!(cx.debug_bounds(row).is_none());
    cx.update(|_, cx| {
        view.update(cx, |view, cx| view.select(quiet.clone(), cx));
    });
    draw(cx);
    assert!(cx.debug_bounds(row).is_some());
}
