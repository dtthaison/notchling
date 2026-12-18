use gpui::{AppContext, Context};
use notchling_engine::sessions::AgentTarget;
use notchling_locale as t;

use super::outbox_rows::send_request;
use super::ChatView;
use crate::acting::Request;
use crate::chat::data::{Session, Tool};
use crate::chat::rename::native_command;
use crate::sheets::rename_view::{RenameView, Renamed, WIDTH};

impl ChatView {
    pub(super) fn rename_open(&mut self, session: &Session, cx: &mut Context<Self>) {
        self.row_menu = None;
        let id = session.agent.id.clone();
        let entity = cx.new(|cx| RenameView::new(&id, &session.agent.name, cx));
        cx.subscribe(&entity, |this, _, renamed: &Renamed, cx| {
            this.rename_send(&renamed.id, &renamed.name, cx)
        })
        .detach();
        self.show_fitted(entity, WIDTH, cx);
    }

    fn rename_send(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        let native = self
            .sessions
            .iter()
            .find(|s| s.agent.id == id)
            .filter(|s| {
                s.tool == Tool::Claude
                    && matches!(s.agent.target, AgentTarget::Job(_))
                    && !s.agent.turn_running()
            })
            .and_then(|_| native_command(name));
        let row = id.to_owned();
        self.spawn_send(
            Request::rename(id, name),
            move |view, result, cx| match result {
                Ok(_) => {
                    if let Some(command) = native {
                        view.spawn_send(
                            send_request(&row, &command, None),
                            |view, _, cx| view.reload_now(cx),
                            cx,
                        );
                    }
                    view.reload_now(cx);
                }
                Err(message) => view.tools.error = Some(t::chat::rename_failed(&message)),
            },
            cx,
        );
    }
}
