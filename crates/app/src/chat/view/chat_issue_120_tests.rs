use std::path::Path;
use std::sync::Arc;

use gpui::{AppContext, TestAppContext};
use notchling_locale as t;

use super::super::{inspector, tool, ChatView};
use crate::accounts::model::CODEX;
use crate::accounts::renders::{snapshot, Shown};
use crate::accounts::store::Accounts;
use crate::chat::data::{DataRoot, Tool};
use crate::tools::requests::is_draft;

#[gpui::test]
fn codex_draft_keeps_its_own_chat_state_after_reload(cx: &mut TestAppContext) {
    let window = cx.add_empty_window();
    let chat = window.update(|window, cx| {
        cx.new(|cx| {
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/chat");
            let mut view = ChatView::new(DataRoot::fixture(&fixture), window, cx);
            let mut accounts = snapshot(Shown::Claude);
            let codex = accounts
                .providers
                .providers
                .iter_mut()
                .find(|provider| provider.id == CODEX)
                .unwrap();
            codex.active_id = Some("u2:o2".into());
            view.accounts = Arc::new(Accounts::fixed(accounts));
            view
        })
    });
    window.run_until_parked();
    let folder = "/work/codex-draft";
    let draft_id = window.update(|_, cx| {
        chat.update(cx, |view, cx| {
            let session = view.selected_session().unwrap();
            assert_eq!(session.tool, Tool::Claude);
            assert_eq!(view.claude_model(), Some("claude-opus-5-5"));
            assert!(!view.conversation_input(cx).shown.items.is_empty());
            assert!(!inspector::model(view, cx).i.subagents.is_empty());
            let account = tool::adapter(session).account(view, session).unwrap();
            assert_eq!(account.text, "me@example.com");

            view.reload_now(cx);
            view.open_draft(CODEX, folder, None, cx);
            let session = view.selected_session().unwrap();
            assert!(is_draft(&session.agent.id));
            session.agent.id.clone()
        })
    });
    window.run_until_parked();
    window.update(|_, cx| {
        let view = chat.read(cx);
        let session = view.selected_session().unwrap();
        assert_eq!(session.agent.id, draft_id);
        assert_eq!(session.tool, Tool::Codex);
        let conversation = view.conversation_input(cx);
        assert!(!conversation.loading);
        assert!(
            conversation.shown.items.is_empty(),
            "Codex draft loaded a transcript with model {:?}",
            conversation.shown.facts.model
        );
        let details = inspector::model(view, cx);
        assert_eq!(details.folder.as_ref().unwrap().1, folder);
        assert!(details.i.facts.is_empty());
        assert!(details.i.subagents.is_empty());
        assert!(details.i.shells.is_empty());
        assert!(details.git.is_none());
        assert_eq!(view.menus(cx)[0].label, t::chat::default_model());
        let account = tool::adapter(session).account(view, session).unwrap();
        assert_eq!(account.text, "work@example.com");
    });
}
