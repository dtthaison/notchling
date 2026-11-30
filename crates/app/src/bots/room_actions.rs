use gpui::{AppContext, Context, Entity};
use notchling_kit::ui::{TextEditor, TextEditorEvent};
use notchling_locale as t;

use super::items::RowAction;
use super::room::{
    can_send, form_url, outputs_request, proof_request, room_request, steer_key, steer_request,
    Room, RoomState, EVENTS_MAX, PAGE,
};
use super::view::BotsView;

const REPLY_LINES: usize = 4;

impl BotsView {
    pub(super) fn open_room(&mut self, id: &str, cx: &mut Context<Self>) {
        self.note = None;
        self.reply = None;
        self.reply_events.clear();
        self.room = Some(RoomState::open(id));
        self.refresh_room(cx);
        cx.notify();
    }

    pub(super) fn close_room(&mut self, cx: &mut Context<Self>) {
        self.room = None;
        self.reply = None;
        self.reply_events.clear();
        self.note = None;
        cx.notify();
    }

    pub(super) fn room_more(&mut self, cx: &mut Context<Self>) {
        if let Some(room) = self.room.as_mut() {
            room.limit = (room.limit + PAGE).min(EVENTS_MAX);
        }
        self.refresh_room(cx);
    }

    pub(super) fn set_room(&mut self, model: Room, cx: &mut Context<Self>) {
        let answer = model.answers_question();
        let id = model.id.clone();
        let state = self.room.get_or_insert_with(|| RoomState::open(&id));
        state.model = Some(model);
        state.error = None;
        let rebuild = state.answer != Some(answer) || self.reply.is_none();
        state.answer = Some(answer);
        if rebuild {
            self.make_reply(answer, cx);
        }
    }

    fn make_reply(&mut self, answer: bool, cx: &mut Context<Self>) {
        let placeholder = if answer {
            t::bots::room_answer_placeholder()
        } else {
            t::bots::room_steer_placeholder()
        };
        let editor: Entity<TextEditor> = cx.new(|cx| TextEditor::new(placeholder, REPLY_LINES, cx));
        let events = cx.subscribe(
            &editor,
            |this, _, event: &TextEditorEvent, cx| match event {
                TextEditorEvent::Submit => this.send_steer(cx),
                TextEditorEvent::Changed => cx.notify(),
            },
        );
        self.reply = Some(editor);
        self.reply_events = vec![events];
    }

    pub(super) fn refresh_room(&mut self, cx: &mut Context<Self>) {
        let (Some(actions), Some(room)) = (self.actions.clone(), self.room.as_ref()) else {
            return;
        };
        let (id, limit) = (room.id.clone(), room.limit);
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn({
                    let id = id.clone();
                    async move {
                        let got = actions.read(&room_request(&id, limit))?;
                        let outputs = actions.read(&outputs_request(&id)).ok();
                        let proof = got
                            .get("progress")
                            .is_some_and(|p| p.is_object())
                            .then(|| actions.read(&proof_request(&id)).ok())
                            .flatten();
                        Ok::<_, String>((got, outputs, proof))
                    }
                })
                .await;
            this.update(cx, |view, cx| {
                if view.room.as_ref().map(|r| r.id.as_str()) != Some(id.as_str()) {
                    return;
                }
                match reply {
                    Ok((got, outputs, proof)) => match Room::from_reply(&got, outputs.as_ref()) {
                        Some(model) => view.set_room(model.with_proof(proof.as_ref()), cx),
                        None => {
                            if let Some(room) = view.room.as_mut() {
                                room.error = Some(t::bots::board_loading().to_owned());
                            }
                        }
                    },
                    Err(reason) => {
                        if let Some(room) = view.room.as_mut() {
                            room.error = Some(reason);
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn work_act(&mut self, action: RowAction, id: &str, cx: &mut Context<Self>) {
        let (Some(actions), Some(request)) = (self.actions.clone(), action.request(id)) else {
            return;
        };
        self.note = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send(&request) })
                .await;
            this.update(cx, |view, cx| {
                match result {
                    Ok(reply) => {
                        if let Some(url) = form_url(&reply) {
                            cx.open_url(&url);
                        }
                    }
                    Err(reason) => view.note = Some(reason),
                }
                view.busy = false;
                view.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn send_steer(&mut self, cx: &mut Context<Self>) {
        let (Some(actions), Some(editor), Some(room)) =
            (self.actions.clone(), self.reply.clone(), self.room.as_ref())
        else {
            return;
        };
        let Some(model) = room.model.as_ref() else {
            return;
        };
        let text = editor.read(cx).text().to_owned();
        if !can_send(&text) {
            return;
        }
        self.sent += 1;
        let key = steer_key(&model.id, self.now(), self.sent);
        let request = steer_request(&model.id, &text, model.answers_question(), &key);
        editor.update(cx, |editor, cx| editor.set_text("", cx));
        self.note = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send(&request) })
                .await;
            this.update(cx, |view, cx| {
                view.note = result.err();
                view.refresh_room(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}
