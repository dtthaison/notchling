use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, Entity, EventEmitter, PathPromptOptions, Render,
    SharedString, Stateful, Subscription, Window,
};
use notchling_kit::metric::{RADIUS_CARD, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, label, scrollable, window_appearance, KitPart, KitStyled, TextEditor,
    TextEditorEvent,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::assistant::{
    fetch_with, install_request, journal, journal_request, new_chat_request, pause_request,
    remove_broken_request, say_request, skill_confirm_request, skill_preview,
    skill_preview_request, soul_save_request, stop_request, JournalPick, Page, Personal,
    SkillPreview,
};
use super::assistant_page::{
    can_save_soul, can_say, change_of, journal_day, journal_days, status_ink, Tab,
};
use super::model::POLL_MS;
use super::renders_assistant::Shown;
use crate::accounts::view_rows::{segmented_full, Handler};
use crate::acting::Request;
use crate::actions::Actions;
use crate::mac::gate;
use crate::phone::bridge::now_ms;
use crate::sheets::header::sheet_header_closing;

const SAY_LINES: usize = 4;
const SOUL_LINES: usize = 14;

pub struct Back;

pub struct AssistantView {
    pub(super) actions: Option<Arc<Actions>>,
    fixed_now: Option<i64>,
    pub(super) personal: Option<Personal>,
    pub(super) page: Option<Page>,
    error: Option<String>,
    pub(super) note: Option<String>,
    busy: bool,
    pub(super) tab: Tab,
    pub(super) change: Option<String>,
    pub(super) say: Entity<TextEditor>,
    pub(super) soul: Entity<TextEditor>,
    pub(super) soul_saved: String,
    pub(super) expanded: HashSet<String>,
    pub(super) day: Option<String>,
    pub(super) days: Vec<String>,
    pub(super) day_steps: Option<Vec<String>>,
    journal_pick: JournalPick,
    pub(super) pending_skill: Option<SkillPreview>,
    pub(super) skill_all: bool,
    pub(super) editing: Option<String>,
    pub(super) action_text: Entity<TextEditor>,
    pub(super) action_draft: String,
    pub(super) secrets: Option<super::assistant_secrets::Secrets>,
    _events: Vec<Subscription>,
}

impl EventEmitter<Back> for AssistantView {}

impl AssistantView {
    fn new(actions: Option<Arc<Actions>>, cx: &mut Context<Self>) -> AssistantView {
        let say = cx.new(|cx| TextEditor::new(t::bots::assistant_say_placeholder(), SAY_LINES, cx));
        let soul = cx.new(|cx| TextEditor::new("", SOUL_LINES, cx));
        let action_text = cx.new(|cx| TextEditor::new("", SOUL_LINES, cx));
        let events = vec![
            cx.subscribe(&say, |this, _, event: &TextEditorEvent, cx| match event {
                TextEditorEvent::Submit => this.send_say(cx),
                TextEditorEvent::Changed => cx.notify(),
            }),
            cx.subscribe(&soul, |_, _, _: &TextEditorEvent, cx| cx.notify()),
            cx.subscribe(&action_text, |this, editor, _: &TextEditorEvent, cx| {
                this.action_draft = editor.read(cx).text().to_owned();
                cx.notify();
            }),
        ];
        AssistantView {
            actions,
            fixed_now: None,
            personal: None,
            page: None,
            error: None,
            note: None,
            busy: false,
            tab: Tab::default(),
            change: None,
            say,
            soul,
            soul_saved: String::new(),
            expanded: HashSet::new(),
            day: None,
            days: Vec::new(),
            day_steps: None,
            journal_pick: JournalPick::default(),
            pending_skill: None,
            skill_all: false,
            editing: None,
            action_text,
            action_draft: String::new(),
            secrets: None,
            _events: events,
        }
    }

    pub fn live(actions: Arc<Actions>, cx: &mut Context<Self>) -> AssistantView {
        let mut view = AssistantView::new(Some(actions), cx);
        view.refresh(cx);
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(POLL_MS))
                .await;
            if this.update(cx, |view, cx| view.refresh(cx)).is_err() {
                break;
            }
        })
        .detach();
        view
    }

    pub fn fixed(shown: Shown, now: i64, cx: &mut Context<Self>) -> AssistantView {
        let mut view = AssistantView::new(None, cx);
        view.fixed_now = Some(now);
        view.tab = shown.tab;
        view.change = shown.change;
        view.expanded = shown.expanded;
        view.day = shown.day;
        view.days = shown.days;
        view.pending_skill = shown.pending_skill;
        view.loaded(shown.personal, shown.page, cx);
        view
    }

    pub(super) fn now(&self) -> i64 {
        self.fixed_now.unwrap_or_else(now_ms)
    }

    fn loaded(&mut self, personal: Personal, page: Option<Page>, cx: &mut Context<Self>) {
        if let Some(p) = &page {
            let untouched = self.soul.read(cx).text() == self.soul_saved;
            if untouched && p.soul_text != self.soul_saved {
                let text = p.soul_text.clone();
                self.soul.update(cx, |e, cx| e.set_text(&text, cx));
            }
            self.soul_saved = p.soul_text.clone();
        }
        self.personal = Some(personal);
        self.page = page;
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        let had = self
            .page
            .as_ref()
            .map(|p| p.thumbs.clone())
            .unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { fetch_with(&|request| actions.read(request), &had) })
                .await;
            this.update(cx, |view, cx| {
                view.busy = false;
                match reply {
                    Ok((personal, page)) => {
                        view.loaded(personal, page, cx);
                        view.error = None;
                        view.load_journal(cx);
                        view.load_secrets(cx);
                    }
                    Err(reason) => view.error = Some(reason),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn act(&mut self, request: Request, cx: &mut Context<Self>) {
        let Some(actions) = self.actions.clone() else {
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
                        if let Some(change) = change_of(&reply) {
                            view.change = Some(change);
                        }
                    }
                    Err(reason) => view.note = Some(reason),
                }
                view.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn send_say(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.page else {
            return;
        };
        let text = self.say.read(cx).text().to_owned();
        if self.actions.is_none() || !can_say(&text) {
            return;
        }
        let request = say_request(&page.bot, &text);
        self.say.update(cx, |e, cx| e.set_text("", cx));
        self.act(request, cx);
    }

    pub(super) fn save_soul(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &self.page else {
            return;
        };
        let text = self.soul.read(cx).text().to_owned();
        if !can_save_soul(&text, &self.soul_saved) {
            return;
        }
        let request = soul_save_request(&page.bot, &text);
        self.act(request, cx);
    }

    pub(super) fn load_journal(&mut self, cx: &mut Context<Self>) {
        let (Some(actions), Some(page)) = (self.actions.clone(), self.page.as_ref()) else {
            return;
        };
        let (seq, day) = self.journal_pick.ask();
        let request = journal_request(&page.bot, day.as_deref());
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read(&request) })
                .await;
            this.update(cx, |view, cx| {
                match reply {
                    Ok(v) => {
                        if let Some(day) = view.journal_pick.answer(seq, journal_day(&v)) {
                            view.days = journal_days(&v);
                            view.day = day;
                            view.day_steps = Some(journal(&v));
                        }
                    }
                    Err(reason) => view.note = Some(reason),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn show_day(&mut self, day: String, cx: &mut Context<Self>) {
        self.journal_pick.pick(day.clone());
        self.day = Some(day);
        self.day_steps = None;
        self.load_journal(cx);
        cx.notify();
    }

    pub(super) fn toggle_fold(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
        cx.notify();
    }

    pub(super) fn add_skill(&mut self, cx: &mut Context<Self>) {
        if self.actions.is_none() || self.page.is_none() {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t::bots::assistant_skill_pick().into()),
            directory: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(path) = paths.first() {
                    let from = path.to_string_lossy().into_owned();
                    this.update(cx, |view, cx| view.preview_skill(from, cx))
                        .ok();
                }
            }
        })
        .detach();
    }

    fn preview_skill(&mut self, from: String, cx: &mut Context<Self>) {
        let (Some(actions), Some(page)) = (self.actions.clone(), self.page.as_ref()) else {
            return;
        };
        let request = skill_preview_request(&page.bot, &from);
        self.note = None;
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read(&request) })
                .await;
            this.update(cx, |view, cx| {
                match reply {
                    Ok(v) => {
                        view.skill_all = false;
                        view.pending_skill = skill_preview(&from, &v);
                        if view.pending_skill.is_none() {
                            view.note = Some(t::bots::assistant_skill_preview_failed().to_owned());
                        }
                    }
                    Err(reason) => view.note = Some(reason),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn confirm_skill(&mut self, cx: &mut Context<Self>) {
        let (Some(p), Some(page)) = (self.pending_skill.take(), self.page.as_ref()) else {
            return;
        };
        let request = skill_confirm_request(&page.bot, &p);
        self.act(request, cx);
    }

    pub(super) fn show_all_skill(&mut self, cx: &mut Context<Self>) {
        self.skill_all = true;
        cx.notify();
    }

    pub(super) fn journal_picked(&self) -> bool {
        self.journal_pick.picked()
    }

    pub(super) fn cancel_skill(&mut self, cx: &mut Context<Self>) {
        self.pending_skill = None;
        cx.notify();
    }

    pub(super) fn reset_soul(&mut self, cx: &mut Context<Self>) {
        let saved = self.soul_saved.clone();
        self.soul.update(cx, |e, cx| e.set_text(&saved, cx));
    }

    pub(super) fn state(&self, ready: bool) -> PartState {
        if ready {
            PartState::Rest
        } else {
            PartState::Disabled
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn action_button(
        &self,
        id: impl Into<SharedString>,
        title: &str,
        kind: ButtonKind,
        ready: bool,
        a: Appearance,
        cx: &mut Context<Self>,
        request: impl Fn(&AssistantView) -> Option<Request> + 'static,
    ) -> AnyElement {
        self.action_stateful(id, title, kind, ready, a, cx, request)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn action_stateful(
        &self,
        id: impl Into<SharedString>,
        title: &str,
        kind: ButtonKind,
        ready: bool,
        a: Appearance,
        cx: &mut Context<Self>,
        request: impl Fn(&AssistantView) -> Option<Request> + 'static,
    ) -> Stateful<Div> {
        let live = self.actions.is_some() && ready;
        button(id.into(), title, kind, self.state(ready), a).when(live, |b| {
            b.on_click(cx.listener(move |this, _, _, cx| {
                if let Some(r) = request(this) {
                    this.act(r, cx);
                }
            }))
        })
    }

    pub(super) fn dot(ink: Ink, a: Appearance) -> Div {
        div()
            .flex_shrink_0()
            .size(px(8.0))
            .rounded_full()
            .fill(ink, a)
    }

    fn problems(&self, personal: &Personal, a: Appearance, cx: &mut Context<Self>) -> Vec<Div> {
        let mut out = Vec::new();
        if !personal.problems.is_empty() {
            let mut c = card(a)
                .px(px(12.0))
                .py(px(10.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(label(
                    t::bots::assistant_problems(),
                    TypeRole::Section,
                    Ink::TextFaint,
                    a,
                ));
            for p in &personal.problems {
                c = c.child(label(p, TypeRole::Body, Ink::Needs, a));
            }
            out.push(c);
        }
        if !personal.broken.is_empty() {
            let mut c = card(a)
                .px(px(12.0))
                .py(px(10.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label(
                    t::bots::assistant_broken(),
                    TypeRole::Section,
                    Ink::TextFaint,
                    a,
                ));
            for (i, b) in personal.broken.iter().enumerate() {
                let row = b.clone();
                let remove = self.action_button(
                    format!("bots-assistant-remove-{i}"),
                    t::bots::assistant_remove(),
                    ButtonKind::Secondary,
                    true,
                    a,
                    cx,
                    move |_| Some(remove_broken_request(&row)),
                );
                c = c.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(Self::dot(Ink::Expired, a))
                        .child(div().flex_1().min_w(px(0.0)).child(label(
                            &t::bots::assistant_broken_line(&b.bot, &b.reason),
                            TypeRole::Body,
                            Ink::Text,
                            a,
                        )))
                        .child(remove),
                );
            }
            out.push(c);
        }
        out
    }

    fn none_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let install = self.action_button(
            "bots-assistant-install",
            t::bots::assistant_install(),
            ButtonKind::Primary,
            true,
            a,
            cx,
            |_| Some(install_request(false)),
        );
        card(a)
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(label(
                t::bots::assistant_none(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ))
            .child(div().flex().child(install))
    }

    fn head(&self, page: &Page, a: Appearance, cx: &mut Context<Self>) -> Div {
        let bot = &page.bot;
        let (pause_word, status_word) = if bot.paused {
            (
                t::bots::assistant_resume(),
                t::bots::assistant_status_paused(),
            )
        } else {
            (t::bots::assistant_pause(), t::bots::assistant_status_on())
        };
        let pause = self.action_button(
            "bots-assistant-pause",
            pause_word,
            ButtonKind::Secondary,
            true,
            a,
            cx,
            |this| this.page.as_ref().map(|p| pause_request(&p.bot)),
        );
        let running = page.turns.iter().any(|t| t.state == "running");
        let stop = self.action_stateful(
            "bots-assistant-stop",
            t::bots::assistant_stop(),
            ButtonKind::Secondary,
            running,
            a,
            cx,
            |this| this.page.as_ref().map(|p| stop_request(&p.bot)),
        );
        let stop = gate::tip_text(stop, SharedString::from(t::bots::assistant_stop_tip()), a);
        let fresh = page.current_from.is_some() && !running;
        let new_chat = self.action_stateful(
            "bots-assistant-new-chat",
            t::bots::assistant_new_chat(),
            ButtonKind::Secondary,
            fresh,
            a,
            cx,
            |this| this.page.as_ref().map(|p| new_chat_request(&p.bot)),
        );
        let new_chat = gate::tip_text(
            new_chat,
            SharedString::from(t::bots::assistant_new_chat_tip()),
            a,
        );
        let mut meta = t::bots::assistant_soul_version(&bot.soul_version.to_string());
        if !bot.role.is_empty() {
            meta = format!("{} · {meta}", bot.role);
        }
        card(a)
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Self::dot(status_ink(bot.paused, &page.turns), a))
                            .child(label(&bot.name, TypeRole::Heading, Ink::Text, a))
                            .child(label(status_word, TypeRole::Meta, Ink::TextMuted, a)),
                    )
                    .child(label(&meta, TypeRole::Meta, Ink::TextFaint, a)),
            )
            .child(
                div()
                    .id("bots-assistant-controls")
                    .debug_selector(|| "bots-assistant-controls".to_owned())
                    .flex()
                    .gap(px(8.0))
                    .child(new_chat)
                    .child(pause)
                    .child(stop),
            )
    }

    pub(super) fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    fn tabs(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let on: Handler<AssistantView, String> = Rc::new(|this, key, cx| {
            this.tab = Tab::from_key(&key);
            cx.notify();
        });
        div()
            .debug_selector(|| "bots-assistant-tabs".to_owned())
            .child(segmented_full(
                "bots-assistant-tab",
                &Tab::options(),
                self.tab.key(),
                a,
                cx,
                on,
            ))
    }

    fn body(&self, window: &Window, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut body = div().flex().flex_col().gap(px(12.0));
        if let Some(reason) = &self.error {
            body = body.child(label(
                &t::bots::assistant_error(reason),
                TypeRole::Body,
                Ink::Expired,
                a,
            ));
        }
        if let Some(note) = &self.note {
            body = body.child(label(note, TypeRole::Body, Ink::Expired, a));
        }
        let Some(personal) = self.personal.clone() else {
            return body.child(label(
                t::bots::assistant_loading(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        };
        body = body.children(self.problems(&personal, a, cx));
        let Some(page) = self.page.clone() else {
            return body.child(self.none_card(a, cx));
        };
        body.child(self.head(&page, a, cx))
            .child(self.tabs(a, cx))
            .child(self.tab_body(&page, window, a, cx))
    }
}

impl Render for AssistantView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let header = sheet_header_closing(
            Icon::Cpu,
            t::bots::assistant_title(),
            Vec::new(),
            a,
            cx,
            |_: &mut AssistantView, _, cx| cx.emit(Back),
        );
        let body = self.body(window, a, cx);
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(RADIUS_CARD))
            .overflow_hidden()
            .fill(Ink::Window, a)
            .part("Assistant Page", a, cx)
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .child(scrollable(
                        div()
                            .id("bots-assistant-body")
                            .debug_selector(|| "bots-assistant-body".to_owned())
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .p(px(SIDE_PADDING))
                            .child(body),
                    )),
            )
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<gpui::AnyView> {
    let shown = super::renders_assistant::shown(name)?;
    Some(
        cx.new(|cx| AssistantView::fixed(shown, super::renders::NOW_MS, cx))
            .into(),
    )
}
