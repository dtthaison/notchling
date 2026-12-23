use std::path::{Path, PathBuf};

use gpui::{Entity, TestAppContext, VisualTestContext};
use notchling_engine::tools::agy::ConfigOption;
use notchling_kit::Appearance;
use notchling_locale as t;

use super::super::ChatView;
use super::{note, row as note_row};
use crate::chat::data::{DataRoot, Tool};
use crate::chat::loader::Loader;
use crate::testutil::Scratch;
use crate::tools::agent_state::HostState;

#[test]
fn only_a_picture_in_the_box_of_a_model_that_gets_none_shows_the_line() {
    assert_eq!(note(Some(false), true), Some(t::chat::pictures_not_sent()));
    assert_eq!(
        t::chat::pictures_not_sent(),
        "Pictures aren't sent to this model."
    );
    assert_eq!(note(Some(false), false), None);
    assert_eq!(note(Some(true), true), None);
    assert_eq!(note(None, true), None);
}

fn open(cx: &mut TestAppContext) -> (Entity<ChatView>, &mut VisualTestContext, String) {
    let (chat, window) = cx.add_window_view(|window, cx| {
        let root = DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
        let mut loader = Loader::new(root.clone());
        let loaded = loader.load(None, crate::chat::view::now_ms());
        let mut view = ChatView::new(root, window, cx);
        view.apply(None, loader, loaded, cx);
        view.loading = false;
        notchling_kit::ui::set_parts(cx, true);
        view
    });
    window.run_until_parked();
    let row = window.update(|_, cx| chat.read(cx).selected.clone().unwrap());
    (chat, window, row)
}

fn pick(
    chat: &Entity<ChatView>,
    window: &mut VisualTestContext,
    row: &str,
    tool: Tool,
    (model, terminal): (&str, bool),
) {
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            for session in view.sessions.iter_mut().filter(|s| s.agent.id == row) {
                session.tool = tool;
            }
            let state = HostState {
                open: true,
                terminal,
                options: vec![ConfigOption {
                    id: "model".into(),
                    name: "Model".into(),
                    current: model.into(),
                    values: Vec::new(),
                }],
                ..Default::default()
            };
            view.tools.notchling = Some((row.to_owned(), state));
            cx.notify();
        })
    });
}

fn shown(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> bool {
    window.run_until_parked();
    window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            note_row(view, Appearance::Dark, cx).is_some()
        })
    })
}

fn attach(chat: &Entity<ChatView>, window: &mut VisualTestContext, row: &str, files: &[PathBuf]) {
    window.update(|_, cx| chat.update(cx, |view, cx| view.set_attached(row, files, cx)));
}

#[gpui::test]
fn the_row_follows_the_picture_and_the_model_and_leaves_both_alone(cx: &mut TestAppContext) {
    let scratch = Scratch::new("picture-note");
    let picture = scratch.path().join("shot.png");
    let text = scratch.path().join("notes.txt");
    std::fs::write(&picture, b"png").unwrap();
    std::fs::write(&text, b"words").unwrap();
    let (chat, window, row) = open(cx);

    pick(&chat, window, &row, Tool::Notchling, ("o1-mini", false));
    assert!(!shown(&chat, window));
    attach(&chat, window, &row, std::slice::from_ref(&text));
    assert!(!shown(&chat, window));
    attach(&chat, window, &row, std::slice::from_ref(&picture));
    assert!(shown(&chat, window));
    window.update(|window, cx| window.draw(cx).clear());
    assert!(window.debug_bounds("chat-picture-note").is_some());
    window.update(|_, cx| {
        let view = chat.read(cx);
        assert_eq!(view.reply_files(&row), std::slice::from_ref(&picture));
    });

    for (model, line) in [
        ("gpt-5.6", false),
        ("local", true),
        ("Qwen/Qwen4-35B-A3B", false),
    ] {
        pick(&chat, window, &row, Tool::Notchling, (model, false));
        assert_eq!(shown(&chat, window), line, "{model}");
    }
    for tool in [Tool::Claude, Tool::Codex, Tool::Antigravity] {
        pick(&chat, window, &row, tool, ("o1-mini", false));
        assert!(!shown(&chat, window));
    }

    pick(&chat, window, &row, Tool::Notchling, ("o1-mini", false));
    assert!(shown(&chat, window));
    pick(&chat, window, &row, Tool::Notchling, ("o1-mini", true));
    assert!(
        !shown(&chat, window),
        "a terminal may have its own --images"
    );
    pick(&chat, window, &row, Tool::Notchling, ("o1-mini", false));
    attach(&chat, window, &row, &[]);
    assert!(!shown(&chat, window));
}
