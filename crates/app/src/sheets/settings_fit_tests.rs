use std::rc::Rc;

use gpui::{
    div, prelude::*, px, size, AnyView, Bounds, Context, Pixels, Render, TestAppContext,
    VisualTestContext, Window,
};
use notchling_kit::Appearance;

use crate::sheets::client_check::{CheckLine, UpdateButton};
use crate::sheets::client_model::ClientPart;
use crate::sheets::client_view::{client_section, Click, ClientHandlers};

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
    drawn_at(cx, view, spec.size.0)
}

fn drawn_at<'a>(cx: &'a mut TestAppContext, view: &str, width: f32) -> &'a mut VisualTestContext {
    let spec = VIEWS
        .iter()
        .find(|v| v.name == view)
        .unwrap_or_else(|| panic!("{view}"));
    let name = view.to_owned();
    let (_, cx) = cx.add_window_view(move |_, cx| {
        Host(build_render(&name, cx).unwrap_or_else(|| panic!("{name} is not a render")))
    });
    cx.simulate_resize(size(px(width), px(spec.size.1)));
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

const LONG: &str =
    "~/.local/share/claude/versions/2.1.324-native-arm64-a-very-long-build-name/bin/claude-code";

struct ClientHost(ClientPart);

impl Render for ClientHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let click: Click = Rc::new(|_, _, _| {});
        let handlers = ClientHandlers {
            check: click.clone(),
            update: click.clone(),
            ask_back: click.clone(),
            confirm_back: click.clone(),
            cancel_back: click,
            confirming: false,
        };
        div().size_full().child(client_section(
            Some(&self.0),
            &handlers,
            Appearance::Dark,
            cx,
        ))
    }
}

fn long_client(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let mut part = ClientPart::not_running();
    part.found = LONG.to_owned();
    part.latest = Some(LONG.to_owned());
    part.update = Some(UpdateButton {
        enabled: true,
        note: Some(LONG.to_owned()),
    });
    part.check = Some(CheckLine {
        text: LONG.to_owned(),
        failed: false,
        details: Some(LONG.to_owned()),
    });
    let (_, cx) = cx.add_window_view(move |_, _| ClientHost(part));
    cx.simulate_resize(size(px(420.0), px(600.0)));
    cx.update(|window, cx| {
        window.draw(cx).clear();
    });
    cx
}

fn inside(cx: &mut VisualTestContext, name: &'static str) {
    let card = found(cx, "client-card");
    let part = found(cx, name);
    assert!(
        part.right() <= card.right(),
        "{name} ends at {:?}, the card at {:?}",
        part.right(),
        card.right()
    );
}

#[gpui::test]
fn a_long_client_path_stays_inside_its_card(cx: &mut TestAppContext) {
    let cx = long_client(cx);
    inside(cx, "client-found");
}

#[gpui::test]
fn the_client_buttons_stay_inside_their_card_beside_long_notes(cx: &mut TestAppContext) {
    let cx = long_client(cx);
    inside(cx, "client-update");
    inside(cx, "client-check");
}

#[gpui::test]
fn the_mcp_buttons_stay_inside_their_card_at_every_width(cx: &mut TestAppContext) {
    for width in [620.0, 480.0, 360.0] {
        let vcx = drawn_at(cx, "settings-agents-notchling", width);
        let card = found(vcx, "mcp-card");
        assert!(
            card.right() <= px(width),
            "at {width}: the card ends at {:?}",
            card.right()
        );
        for part in ["mcp-add", "mcp-import", "mcp-claude-add"] {
            let bounds = found(vcx, part);
            assert!(
                bounds.right() <= card.right(),
                "at {width}: {part} ends at {:?}, the card at {:?}",
                bounds.right(),
                card.right()
            );
        }
    }
}
