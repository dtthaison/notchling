use gpui::{AppContext, Context};

use super::ChatView;
use crate::acting::Request;
use crate::chat::data::Tool;
use crate::chat::mcp_servers::{list_request, remove_request, Line};
use crate::chat::worktrees::session_folder;
use crate::sheets::mcp_add::Card;
use crate::sheets::mcp_add_view::{McpAddView, McpChanged, WIDTH};

fn folder_of(path: &str) -> Option<String> {
    let dir = std::path::Path::new(path);
    (dir.is_absolute() && dir.is_dir()).then(|| path.to_owned())
}

impl ChatView {
    fn mcp_folder(&self, id: Option<&str>) -> Option<String> {
        match id {
            Some(id) => self
                .sessions
                .iter()
                .find(|s| s.agent.id == id)
                .and_then(|s| folder_of(session_folder(&s.agent))),
            None => self.selected_folder().and_then(|f| folder_of(&f)),
        }
    }

    fn mcp_show(&mut self, card: Card, cx: &mut Context<Self>) {
        self.row_menu = None;
        let acts = self.acts(cx);
        let entity = cx.new(|cx| McpAddView::new(card, acts, cx));
        cx.subscribe(&entity, |this, _, _: &McpChanged, cx| this.mcp_stale(cx))
            .detach();
        self.show_fitted(entity, WIDTH, cx);
    }

    pub(super) fn mcp_add_open(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        let card = Card::open(self.mcp_folder(id), Vec::new());
        self.mcp_show(card, cx);
    }

    pub(super) fn mcp_sign_in_open(&mut self, line: &Line, cx: &mut Context<Self>) {
        let selected = self.selected_folder();
        let Some((line, folder)) =
            self.mcp
                .sign_in_target(selected.as_deref(), &line.name, line.scope.as_deref())
        else {
            return;
        };
        let card = Card::signing_in(Some(folder), &line.name);
        self.mcp_show(card, cx);
    }

    pub(super) fn mcp_stale(&mut self, cx: &mut Context<Self>) {
        self.mcp.stale = true;
        self.mcp_ask(cx);
    }

    pub(super) fn mcp_ask(&mut self, cx: &mut Context<Self>) {
        let claude = self
            .selected_session()
            .is_some_and(|s| s.tool == Tool::Claude);
        let folder = self
            .selected_folder()
            .filter(|_| claude && self.details_visible());
        if !self.mcp.wants(folder.as_deref()) {
            return;
        }
        let Some(folder) = folder else {
            return;
        };
        let generation = self.mcp.begin(&folder);
        let actions = self.acts(cx).actions;
        let request = list_request(&folder);
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.mcp.arrived(&folder, generation, reply);
                cx.notify();
                view.mcp_ask(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn mcp_remove(&mut self, line: &Line, cx: &mut Context<Self>) {
        let Some(folder) = self.selected_folder() else {
            return;
        };
        let Some(line) = self
            .mcp
            .owned(Some(&folder), &line.name, line.scope.as_deref())
        else {
            return;
        };
        let actions = self.acts(cx).actions;
        let request: Request = remove_request(&line, &folder);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send(&request) })
                .await;
            this.update(cx, |view, cx| {
                if let Err(message) = result {
                    view.tools.error = Some(message);
                }
                view.mcp_stale(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn mcp_section(&self) -> Option<crate::chat::mcp_servers::Section> {
        let shown = self
            .selected_session()
            .is_some_and(|s| s.tool == Tool::Claude)
            && self.mcp.folder.is_some()
            && self.selected_folder() == self.mcp.folder;
        shown.then(|| self.mcp.section())
    }
}
