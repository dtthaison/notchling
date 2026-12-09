use gpui::{
    div, prelude::*, px, size, AnyView, Bounds, Context, Pixels, Render, TestAppContext,
    VisualTestContext, Window,
};

use crate::sheets::renders::VIEWS;
use crate::sheets::view::build_render;

struct Host(AnyView);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone())
    }
}

fn drawn<'a>(cx: &'a mut TestAppContext, view: &str) -> &'a mut VisualTestContext {
    let spec = VIEWS
        .iter()
        .find(|v| v.name == view)
        .unwrap_or_else(|| panic!("{view}"));
    let name = view.to_owned();
    let (_, cx) = cx.add_window_view(move |_, cx| {
        Host(build_render(&name, cx).unwrap_or_else(|| panic!("{name} is not a render")))
    });
    cx.simulate_resize(size(px(spec.size.0), px(spec.size.1)));
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    cx
}

fn found(cx: &mut VisualTestContext, name: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} was not laid out"))
}

#[gpui::test]
fn the_show_changes_button_stays_inside_the_skills_card(cx: &mut TestAppContext) {
    let cx = drawn(cx, "settings-skills");
    let card = found(cx, "skills-tools-card");
    let button = found(cx, "skill-show-changes");
    assert!(
        button.right() <= card.right(),
        "the button ends at {:?}, the card at {:?}",
        button.right(),
        card.right()
    );
}

#[gpui::test]
fn the_update_button_stays_inside_the_skills_card(cx: &mut TestAppContext) {
    let cx = drawn(cx, "settings-skills");
    let card = found(cx, "skills-tools-card");
    let button = found(cx, "skill-update");
    assert!(
        button.right() <= card.right(),
        "the button ends at {:?}, the card at {:?}",
        button.right(),
        card.right()
    );
}

#[gpui::test]
fn an_out_of_date_skill_name_keeps_one_line(cx: &mut TestAppContext) {
    let cx = drawn(cx, "settings-skills");
    let name = found(cx, "skill-stale-name");
    assert!(
        name.size.height < px(30.0) && name.size.width > px(80.0),
        "the name is {:?}",
        name.size
    );
}

#[gpui::test]
fn the_client_path_stays_inside_its_card(cx: &mut TestAppContext) {
    let cx = drawn(cx, "settings-agents");
    let card = found(cx, "client-card");
    let line = found(cx, "client-found");
    assert!(
        line.right() <= card.right(),
        "the line ends at {:?}, the card at {:?}",
        line.right(),
        card.right()
    );
}
