use std::path::Path;

use gpui::TestAppContext;
use notchling_engine::sessions::AgentGroup;

use super::super::ChatView;
use crate::chat::composer::{action, Action};
use crate::chat::data::{DataRoot, Tool};
use crate::chat::loader::Loader;

const HELD: &str = "codex:held-1";

#[gpui::test]
fn a_turn_the_daemon_holds_shows_stop(cx: &mut TestAppContext) {
    let root = DataRoot::fixture(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat"));
    let opened = root.clone();
    let (chat, _window) = cx.add_window_view(move |window, cx| {
        notchling_kit::ui::set_parts(cx, true);
        ChatView::new(opened, window, cx)
    });
    chat.update(cx, |view, cx| {
        let mut loader = Loader::new(root);
        let mut loaded = loader.load(None, super::super::now_ms());
        let id = loaded.selected.clone().expect("a selected session");
        for session in loaded.sessions.iter_mut().filter(|s| s.agent.id == id) {
            session.agent.id = HELD.to_owned();
            session.agent.group = AgentGroup::Completed;
            session.tool = Tool::Codex;
        }
        view.selected = Some(HELD.to_owned());
        loaded.selected = Some(HELD.to_owned());
        loaded.held.insert(HELD.to_owned());
        view.apply(None, loader, loaded, cx);
        assert_eq!(view.selected.as_deref(), Some(HELD));
        let working = view.selected_working();
        let shown = action(true, working, view.stopping(), false);
        assert_eq!(shown, Action::Stop { dim: false });
        view.tools.held.clear();
        assert!(!view.selected_working());
    });
}
