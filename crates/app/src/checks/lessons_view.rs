use gpui::{
    div, prelude::*, px, App, Context, Div, Entity, EventEmitter, Render, Subscription, Window,
};
use notchling_engine::pages::clock::local_offset_secs;
use notchling_kit::metric::{RADIUS_CARD, RADIUS_MD, SPACE};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, hsla, icon, label, window_appearance, KitStyled, TextEditor, TextEditorEvent,
};
use notchling_kit::{Appearance, Icon, IconSize, Ink, TypeRole};
use notchling_locale as t;

use super::ChecksView;
use crate::checks::lessons::{LessonRow, Lessons, State, Today};
use crate::checks::model::Load;
use crate::checks::{renders, wire};
use crate::sheets::header::{card_title, close_button, dismiss};
use crate::sheets::view::Dismiss;

const SHEET_WIDTH: f32 = 440.0;

#[derive(Default)]
pub struct LessonsPane {
    pub model: Lessons,
    sheet: Option<(String, Entity<LessonSheet>)>,
}

pub struct Said(String);

pub struct LessonSheet {
    title: String,
    reason: Entity<TextEditor>,
    busy: bool,
    error: Option<String>,
    _events: Subscription,
}

impl EventEmitter<Dismiss> for LessonSheet {}
impl EventEmitter<Said> for LessonSheet {}

fn today() -> Today {
    let now = crate::machines::data::now_secs();
    Today {
        now,
        offset: local_offset_secs(now),
    }
}

impl LessonSheet {
    pub fn new(title: &str, error: Option<String>, cx: &mut Context<Self>) -> LessonSheet {
        let hint = t::settings::checks_lessons_reason();
        let reason = cx.new(|cx| TextEditor::new(hint, 1, cx));
        let events = cx.subscribe(&reason, |this, _, event: &TextEditorEvent, cx| {
            if matches!(event, TextEditorEvent::Submit) {
                this.say(cx);
            }
        });
        LessonSheet {
            title: title.to_owned(),
            reason,
            busy: false,
            error,
            _events: events,
        }
    }

    fn say(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let reason = self.reason.read(cx).text().trim().to_owned();
        self.error = reason
            .is_empty()
            .then(|| t::settings::checks_lessons_needs_reason().to_owned());
        if self.error.is_none() {
            self.busy = true;
            cx.emit(Said(reason));
        }
        cx.notify();
    }

    fn refused(&mut self, why: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(why);
        cx.notify();
    }
}

impl Render for LessonSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let focused = self.reason.read(cx).is_focused(window);
        let border = if focused { Ink::Accent } else { Ink::Hairline };
        let field = div()
            .id("checks-lesson-reason")
            .p(px(8.0))
            .rounded(px(RADIUS_MD))
            .fill(Ink::Raised, a)
            .border(px(1.0))
            .border_color(hsla(border.color(a)))
            .child(
                div()
                    .kit_type(TypeRole::Body)
                    .ink(Ink::Text, a)
                    .child(self.reason.clone()),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.reason.read(cx).focus(window);
            }));
        let state = match self.busy {
            true => PartState::Disabled,
            false => PartState::Rest,
        };
        let text = t::settings::checks_gate_turn_off();
        let mut save = button("checks-lesson-say", text, ButtonKind::Primary, state, a)
            .debug_selector(|| "checks-lesson-say".into());
        if state == PartState::Rest {
            save = save.on_click(cx.listener(|this, _, _, cx| this.say(cx)));
        }
        let title = t::settings::checks_lessons_sheet_title(&self.title);
        let close = close_button("checks-lesson-close", a, cx, dismiss)
            .debug_selector(|| "checks-lesson-close".into());
        let error = self.error.as_deref();
        let body = card(a)
            .debug_selector(|| "checks-lesson-sheet".into())
            .w(px(SHEET_WIDTH))
            .max_w_full()
            .rounded(px(RADIUS_CARD))
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(card_title(
                label(&title, TypeRole::Heading, Ink::Text, a),
                close,
            ))
            .child(label(
                t::settings::checks_lessons_sheet_hint(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ))
            .child(field)
            .children(error.map(|why| label(why, TypeRole::Meta, Ink::Needs, a)))
            .child(div().flex().justify_end().child(save));
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(hsla(Ink::Shadow.color(a)))
            .child(body)
    }
}

impl ChecksView {
    pub(super) fn load_lessons(&mut self, project: String, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        if !self.lessons.model.wants(&project) {
            return;
        }
        if !self.lessons.model.is_for(&project) {
            self.lessons.sheet = None;
        }
        self.lessons.model.begin(&project);
        cx.spawn(async move |this, cx| {
            let request = wire::lessons(&project);
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                let reply = reply.map_err(|f| f.message);
                view.lessons.model.loaded(&project, reply, today());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn lesson_sheet(&self) -> Option<Entity<LessonSheet>> {
        self.lessons.sheet.as_ref().map(|(_, sheet)| sheet.clone())
    }

    fn open_lesson_sheet(
        &mut self,
        (id, title): (String, &str),
        error: Option<String>,
        cx: &mut Context<Self>,
    ) -> Entity<LessonSheet> {
        let sheet = cx.new(|cx| LessonSheet::new(title, error, cx));
        cx.subscribe(&sheet, |this, _, _: &Dismiss, cx| {
            this.lessons.sheet = None;
            cx.notify();
        })
        .detach();
        let lesson = id.clone();
        cx.subscribe(&sheet, move |this, sheet, said: &Said, cx| {
            this.change_lesson(lesson.clone(), Some((said.0.clone(), sheet)), cx)
        })
        .detach();
        self.lessons.sheet = Some((id, sheet.clone()));
        cx.notify();
        sheet
    }

    fn change_lesson(
        &mut self,
        id: String,
        off: Option<(String, Entity<LessonSheet>)>,
        cx: &mut Context<Self>,
    ) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        let (reason, sheet) = off.unzip();
        let Some(project) = self.lessons.model.begin_change() else {
            if let Some(sheet) = sheet {
                let busy = t::settings::checks_lessons_busy().to_owned();
                sheet.update(cx, |sheet, cx| sheet.refused(busy, cx));
            }
            return;
        };
        cx.notify();
        let request = wire::lesson_set(&project, &id, reason.as_deref());
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                let reply = reply.map_err(|f| f.message);
                let shown = view.lessons.sheet.as_ref().map(|(_, sheet)| sheet.clone());
                let on_row = sheet.is_none() || sheet != shown;
                let done = view.lessons.model.changed(&project, &id, reply, on_row);
                if done.is_ok() {
                    view.model.upgrades_for = None;
                }
                match (done, sheet.filter(|_| !on_row)) {
                    (Ok(()), Some(_)) => view.lessons.sheet = None,
                    (Err(why), Some(sheet)) => {
                        sheet.update(cx, |sheet, cx| sheet.refused(why, cx));
                    }
                    _ => {}
                }
                view.load_sets(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_up_lesson(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        let Some(project) = self.lessons.model.begin_change() else {
            return;
        };
        cx.notify();
        let request = wire::setup(&project);
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            this.update(cx, |view, cx| {
                let reply = reply.map_err(|f| f.message);
                view.lessons.model.set_up(&project, &id, reply);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn lesson_buttons(
        &self,
        i: usize,
        row: &LessonRow,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = match self.lessons.model.busy || self.actions.is_none() {
            true => PartState::Disabled,
            false => PartState::Rest,
        };
        let live = state == PartState::Rest;
        let kind = ButtonKind::Secondary;
        let mut buttons = div().flex().flex_shrink_0().items_center().gap(px(6.0));
        if row.can_set_up() {
            let text = t::settings::checks_set_up();
            let id = row.id.clone();
            let part = button(("checks-lesson-set-up", i), text, kind, state, a);
            buttons = buttons.child(part.when(live, |part| {
                part.on_click(cx.listener(move |this, _, _, cx| this.set_up_lesson(id.clone(), cx)))
            }));
        }
        if row.can_turn_off() {
            let text = t::settings::checks_gate_turn_off();
            let (id, title) = (row.id.clone(), row.title.clone());
            let part = button(("checks-lesson-off", i), text, kind, state, a);
            buttons = buttons.child(part.when(live, |part| {
                part.on_click(cx.listener(move |this, _, window, cx| {
                    let sheet = this.open_lesson_sheet((id.clone(), &title), None, cx);
                    sheet.read(cx).reason.read(cx).focus(window);
                }))
            }));
        }
        if row.can_turn_on() {
            let text = t::settings::checks_gate_turn_on();
            let id = row.id.clone();
            let part = button(("checks-lesson-on", i), text, kind, state, a);
            buttons = buttons.child(part.when(live, |part| {
                part.on_click(
                    cx.listener(move |this, _, _, cx| this.change_lesson(id.clone(), None, cx)),
                )
            }));
        }
        buttons
    }

    fn lesson_row(&self, i: usize, row: &LessonRow, a: Appearance, cx: &mut Context<Self>) -> Div {
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(super::dot(row.state.dot(), a))
            .child(label(&row.title, TypeRole::Label, Ink::Text, a));
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(8.0))
            .child(title)
            .child(
                label(row.state.word(), TypeRole::Meta, Ink::TextMuted, a)
                    .debug_selector(|| format!("checks-lesson-word-{}", row.id)),
            )
            .children(
                row.at_work
                    .map(|word| label(word, TypeRole::Meta, Ink::TextMuted, a)),
            );
        let note = self.lessons.model.note_for(&row.id).map(|note| {
            let ink = match note.failed {
                true => Ink::Needs,
                false => Ink::TextMuted,
            };
            label(&note.text, TypeRole::Meta, ink, a)
        });
        let words = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(head)
            .child(label(&row.why, TypeRole::Meta, Ink::TextFaint, a))
            .children(
                row.notes
                    .iter()
                    .map(|note| label(note, TypeRole::Meta, Ink::TextFaint, a)),
            )
            .children(note);
        div()
            .debug_selector(|| format!("checks-lesson-{}", row.id))
            .flex()
            .items_start()
            .justify_between()
            .gap(px(8.0))
            .pt(px(6.0))
            .child(words)
            .child(
                self.lesson_buttons(i, row, a, cx)
                    .debug_selector(|| format!("checks-lesson-buttons-{}", row.id)),
            )
    }

    fn on_line(&self, count: usize, a: Appearance, cx: &mut Context<Self>) -> impl IntoElement {
        let glyph = match self.lessons.model.on_shown {
            true => Icon::ChevronDown,
            false => Icon::ChevronRight,
        };
        let text = t::settings::checks_lessons_on_count(count as u64);
        div()
            .id("checks-lessons-on")
            .debug_selector(|| "checks-lessons-on".into())
            .pt(px(6.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .child(icon(glyph, IconSize::Row.points(), Ink::TextMuted, a))
            .child(label(&text, TypeRole::Label, Ink::Text, a))
            .on_click(cx.listener(|this, _, _, cx| {
                this.lessons.model.on_shown = !this.lessons.model.on_shown;
                cx.notify();
            }))
    }

    pub(super) fn lessons_card(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let model = &self.lessons.model;
        let quiet = |text: &str| label(text, TypeRole::Meta, Ink::TextMuted, a);
        let needs = |text: &str| label(text, TypeRole::Meta, Ink::Needs, a);
        let title = t::settings::checks_lessons_title();
        let intro = t::settings::checks_lessons_intro();
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(label(title, TypeRole::Heading, Ink::Text, a))
            .child(label(intro, TypeRole::Meta, Ink::TextFaint, a));
        match &model.load {
            Load::Idle => return None,
            Load::Loading => body = body.child(quiet(t::settings::checks_lessons_loading())),
            Load::Failed(why) => {
                body = body.child(needs(&t::settings::checks_lessons_read_failed(why)));
            }
            Load::Ready => {}
        }
        if let Some(why) = &model.unread {
            body = body.child(needs(&t::settings::checks_lessons_unread(why)));
        }
        if model.is_empty() {
            body = body.child(quiet(t::settings::checks_lessons_none()));
        }
        for (i, row) in model.first().iter().enumerate() {
            body = body.child(self.lesson_row(i, row, a, cx));
        }
        let on = model.on();
        if !on.is_empty() {
            body = body.child(self.on_line(on.len(), a, cx));
        }
        if model.on_shown {
            for (i, row) in on.iter().enumerate() {
                body = body.child(self.lesson_row(model.first().len() + i, row, a, cx));
            }
        }
        Some(
            card(a)
                .debug_selector(|| "checks-lessons".into())
                .p(px(SPACE[2]))
                .child(body),
        )
    }

    pub(super) fn with_lessons(mut self, name: &str, cx: &mut Context<Self>) -> ChecksView {
        let Some(shown) = renders::lessons_of(name) else {
            return self;
        };
        let project = self.model.chosen.clone().unwrap_or_default();
        let model = &mut self.lessons.model;
        model.begin(&project);
        model.loaded(&project, Ok(renders::lessons(shown.states)), renders::TODAY);
        model.on_shown = shown.states == ["on"];
        let first = model.first().iter().find(|row| row.state == State::Offered);
        let first = first.map(|row| (row.id.clone(), row.title.clone()));
        if let Some((id, title)) = first.filter(|_| shown.sheet) {
            let refused = t::settings::checks_upgrades_busy().to_owned();
            self.open_lesson_sheet((id, &title), Some(refused), cx);
        }
        self
    }
}

pub fn overlay(view: &Entity<ChecksView>, cx: &App) -> Option<Div> {
    let sheet = view.read(cx).lesson_sheet()?;
    Some(div().absolute().size_full().occlude().child(sheet))
}
