use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    div, prelude::*, px, relative, size, AvailableSpace, Context, Div, Render, ScrollHandle,
    SharedString, Stateful, Window,
};
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_kit::labels::Corner;
use notchling_kit::metric::RADIUS_MD;
use notchling_kit::scrollbar::GUTTER;
use notchling_kit::ui::{hsla, scrollable, status_pill, KitPart, KitStyled};
use notchling_kit::{Color, Ink, TypeRole};
use notchling_locale as t;
use objc2::rc::Retained;
use objc2_app_kit::NSWindow;

use super::agy_card::agy_permission_height;
use super::answer::QuestionDraft;
use super::answer_editor::AnswerEditor;
use super::answering::{permission_height, question_height};
use super::cards::{bubble, needs_box, tag, text, A};
use super::layout::{Canvas, Geometry, NotchState, FLARE, MAX_CARD, TAB_BAR};
use super::model::{
    ago, empty_text, last_paragraph, one_line, short_host, status, tab_id, tab_title, Card,
    NotchModel, TABS,
};
use super::panel::CanvasWindow;
use super::perch::{AxFrame, Perch, PetMode};
use super::pet::Walk;
use super::prefs::NotchPrefs;
use super::source::{DataRoot, Source};
use crate::acting::{Acting, Control};
use crate::actions::Actions;
use crate::chat::prompt_flow::Sending;
use crate::session_source::SessionSource;

const CARD_SIDE_PADDING: f32 = 12.0;

pub struct NotchView {
    pub model: NotchModel,
    backdrop: bool,
    pub(super) ns_window: Option<Retained<NSWindow>>,
    pub(super) geometry: Option<Geometry>,
    pub(super) canvas: Canvas,
    pub(super) canvas_window: Option<Rc<dyn CanvasWindow>>,
    pub(super) source: Option<Source>,
    pub(super) root: Option<DataRoot>,
    pub(super) opening: Option<String>,
    pub(super) sessions: Option<Arc<SessionSource>>,
    scroll: ScrollHandle,
    scrolled_for: Option<(String, usize)>,
    pub(super) actions: Arc<Actions>,
    pub(super) draft: QuestionDraft,
    pub(super) sending: Option<Sending>,
    pub(super) send_error: Option<String>,
    pub(super) answer: AnswerEditor,
    pub(super) note: AnswerEditor,
    pub(super) note_at: Option<String>,
    pub(super) note_for: Option<(String, String)>,
    pub(super) note_focused: bool,
    pub(super) focused: bool,
    pub(super) prefs: NotchPrefs,
    pub(super) walk: Walk,
    pub(super) forced_pet: Option<PetMode>,
    pub(super) perch: Option<Perch>,
    pub(super) scene_window: Option<AxFrame>,
    pub(super) reload_menu: bool,
}

impl NotchView {
    pub fn new(
        model: NotchModel,
        backdrop: bool,
        actions: Arc<Actions>,
        cx: &mut Context<Self>,
    ) -> NotchView {
        NotchView {
            model,
            backdrop,
            ns_window: None,
            geometry: None,
            canvas: Canvas::default(),
            canvas_window: None,
            source: None,
            root: None,
            opening: None,
            sessions: None,
            scroll: ScrollHandle::new(),
            scrolled_for: None,
            actions,
            draft: QuestionDraft::default(),
            sending: None,
            send_error: None,
            answer: AnswerEditor::new(t::notch::type_else(), cx, NotchView::answer_event),
            note: AnswerEditor::new(t::consent::change_placeholder(), cx, NotchView::note_event),
            note_at: None,
            note_for: None,
            note_focused: false,
            focused: false,
            prefs: NotchPrefs::default(),
            walk: Walk::default(),
            forced_pet: None,
            perch: None,
            scene_window: None,
            reload_menu: false,
        }
    }

    pub fn acting(&self) -> Acting {
        let link = self.sessions.as_ref().map(|s| s.view().link);
        self.actions.acting_over(link)
    }

    pub(super) fn gate(&self) -> Control {
        self.prefs.answer_gate(self.acting().control())
    }

    pub(super) fn apply_prefs(&mut self, prefs: NotchPrefs) -> bool {
        let changed = self.model.apply(&prefs) | (self.prefs != prefs);
        self.prefs = prefs;
        if let Some(w) = &self.ns_window {
            if prefs.shown && !w.isVisible() {
                w.orderFrontRegardless();
            } else if !prefs.shown && w.isVisible() {
                w.orderOut(None);
            }
        }
        changed
    }

    fn peek_card_height(
        &self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<f64> {
        let card = self.model.card(id)?;
        let gate = self.gate();
        let status = self.status_text(gate);
        let height = match &card {
            Card::Question(q) => {
                let agent = self.model.agent(id);
                let width =
                    px((self.model.width.panel() - 2.0 * FLARE) as f32 - 2.0 * CARD_SIDE_PADDING);
                let mut measure = div()
                    .id("measure-notch-question")
                    .w(width)
                    .line_height(relative(super::cards::LINE))
                    .child(self.question_card(id, q, agent.map(|a| a.name.as_str()), cx))
                    .into_any_element();
                let natural = measure.layout_as_root(
                    size(AvailableSpace::Definite(width), AvailableSpace::MaxContent),
                    window,
                    cx,
                );
                f32::from(natural.height).max(question_height(q, self.draft.tab, status))
            }
            Card::Permission(r) => match &r.agy {
                Some(agy) => agy_permission_height(agy, status),
                None => permission_height(r, status),
            },
        };
        Some(f64::from(height))
    }

    pub(super) fn sync_draft(&mut self, cx: &mut Context<Self>) {
        let id = match &self.model.state {
            NotchState::Peek(id) | NotchState::Detail(id) => id.clone(),
            _ => return,
        };
        if let Some(Card::Question(q)) = self.model.card(&id) {
            if !self.draft.is_for(&q) {
                self.send_error = None;
            }
            self.draft.follow(&q);
        }
        let enabled = self.gate().enabled;
        self.answer.show(&self.draft, enabled, cx);
    }

    pub(super) fn fold_peek(&mut self) {
        if matches!(self.model.state, NotchState::Peek(_)) && !self.model.hovering() {
            self.model.go(NotchState::Collapsed);
        }
    }
}

fn black() -> gpui::Hsla {
    hsla(Color::BLACK)
}

fn flare(left: bool) -> Div {
    let f = FLARE as f32;
    let ring = div()
        .absolute()
        .size(px(4.0 * f))
        .top(px(-f))
        .rounded_full()
        .border(px(f))
        .border_color(black());
    let ring = if left {
        ring.left(px(-2.0 * f))
    } else {
        ring.left(px(-f))
    };
    div()
        .relative()
        .flex_shrink_0()
        .size(px(f))
        .overflow_hidden()
        .child(ring)
}

impl NotchView {
    fn shape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.sync_draft(cx);
        let state = self.model.state.clone();
        self.model.card_height = match &state {
            NotchState::Peek(id) => self.peek_card_height(id, window, cx),
            _ => None,
        };
        let size = self.model.size(&state);
        let collapsed = state == NotchState::Collapsed;
        let f = FLARE as f32;
        let (w, h) = (size.w as f32, size.h as f32);
        let radius = (if collapsed { 10.0 } else { 24.0_f32 })
            .min((h - f) / 2.0)
            .min((w - 2.0 * f) / 2.0)
            .max(0.0);
        let content = match &state {
            NotchState::Collapsed => None,
            NotchState::List => Some(self.list(cx)),
            NotchState::Peek(id) => self.peek(id, cx),
            NotchState::Detail(id) => self.detail(id, cx),
            NotchState::Blocking => Some(self.blocking_panel(cx)),
            NotchState::Glance => Some(self.blocking_glance()),
        };
        let body = div()
            .debug_selector(|| "notch-shape".to_owned())
            .w(px(w - 2.0 * f))
            .h(px(h))
            .bg(black())
            .rounded_bl(px(radius))
            .rounded_br(px(radius))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.top_bar(cx))
            .children(content.map(|c| c.flex_1().min_h(px(0.0))));
        let pet = self.pet_layer(size);
        div()
            .relative()
            .flex()
            .items_start()
            .child(flare(true))
            .child(body)
            .child(flare(false))
            .children(pet)
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> Div {
        let m = &self.model;
        let active = m.count(AgentGroup::NeedsInput) + m.count(AgentGroup::Working);
        let counted = matches!(m.state, NotchState::Peek(_) | NotchState::Detail(_)) && active > 0;
        let ink = if m.count(AgentGroup::NeedsInput) > 0 {
            Ink::Needs
        } else {
            Ink::Text
        };
        let ears = (m.state == NotchState::Collapsed)
            .then(|| self.blocking_ears(cx))
            .flatten();
        let (left_ear, right_ear) = match ears {
            Some((left, right)) => (Some(left), Some(right)),
            None => (None, None),
        };
        div()
            .h(px(m.notch.h as f32))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .px(px(14.0))
            .child(
                div()
                    .children(
                        m.daemon_note
                            .filter(|_| m.state == NotchState::List)
                            .map(|note| text(note, TypeRole::Meta, Ink::TextFaint)),
                    )
                    .children(left_ear),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .children(
                        self.inbox_badge(cx)
                            .filter(|_| m.state != NotchState::Collapsed),
                    )
                    .children(counted.then(|| text(active.to_string(), TypeRole::Label, ink)))
                    .children(right_ear),
            )
            .part_inside("Notch Bar", Corner::TopTrailing, A, cx)
    }

    fn list(&self, cx: &mut Context<Self>) -> Div {
        let m = &self.model;
        let rows = m.rows(m.tab);
        let body = if rows.is_empty() {
            div()
                .h(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .child(text(empty_text(m), TypeRole::Meta, Ink::TextMuted))
                .into_any_element()
        } else {
            scrollable(
                div()
                    .id("notch-rows")
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .pl(px(6.0))
                    .pr(px(GUTTER))
                    .pt(px(2.0))
                    .pb(px(6.0))
                    .children(rows.into_iter().map(|a| self.row(a, cx))),
            )
            .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .child(self.tabs(cx))
            .child(body)
            .part_inside("Notch List", Corner::BottomTrailing, A, cx)
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let m = &self.model;
        div()
            .h(px(TAB_BAR as f32))
            .flex_shrink_0()
            .px(px(4.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .children(TABS.map(|group| {
                let count = m.count(group);
                let selected = m.tab == group;
                let color = Ink::status(status(group));
                div()
                    .id(SharedString::from(format!("tab-{}", tab_id(group))))
                    .flex_1()
                    .h(px(26.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(4.0))
                    .cursor_pointer()
                    .when(selected, |t| t.fill(Ink::Raised, A))
                    .child(div().size(px(5.0)).rounded_full().fill(color, A))
                    .child(text(
                        tab_title(group),
                        TypeRole::Label,
                        if selected { Ink::Text } else { Ink::TextMuted },
                    ))
                    .child(text(
                        count.to_string(),
                        TypeRole::Label,
                        if count > 0 { color } else { Ink::TextFaint },
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.model.tab = group;
                        cx.notify();
                    }))
            }))
            .part_at("Notch Tabs", Corner::TopTrailing, A, cx)
    }

    fn row(&self, agent: &Agent, cx: &mut Context<Self>) -> Stateful<Div> {
        let m = &self.model;
        let snapshot = m.snapshot(&agent.id);
        let group_status = status(agent.group);
        let first = div()
            .h(px(20.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .when(m.gate_failed.contains(&agent.id), |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("gate-dot-{}", agent.id)))
                        .size(px(6.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(hsla(Ink::Needs.color(A)))
                        .part("Checks Failed Dot", A, cx),
                )
            })
            .child(
                text(agent.name.clone(), TypeRole::Heading, Ink::Text)
                    .flex_1()
                    .min_w(px(0.0))
                    .elide(),
            )
            .child(status_pill(group_status, group_status.word(), A).flex_shrink_0())
            .child(
                text(
                    t::notch::row_host(short_host(&agent.host), &ago(agent.since_ms, m.now_ms)),
                    TypeRole::Meta,
                    Ink::TextFaint,
                )
                .flex_shrink_0(),
            );
        let mut lines: Vec<Div> = Vec::new();
        if agent.group == AgentGroup::Completed {
            let reply = if m.message_needs_you(agent) {
                Some(m.status_line(agent))
            } else {
                snapshot
                    .and_then(|s| s.last_reply().map(str::to_owned))
                    .or_else(|| agent.detail.clone())
            };
            lines.extend(reply.map(|t| text(one_line(&t), TypeRole::Meta, Ink::TextMuted)));
        } else {
            if let Some(prompt) = snapshot.and_then(|s| s.last_prompt.as_deref()) {
                lines.push(text(
                    t::notch::you(&one_line(prompt)),
                    TypeRole::Meta,
                    Ink::TextMuted,
                ));
            }
            lines.push(text(
                one_line(&m.status_line(agent)),
                TypeRole::Meta,
                Ink::status(group_status),
            ));
        }
        let id = agent.id.clone();
        div()
            .id(SharedString::from(format!("row-{}", agent.id)))
            .h(px(m.row_height(agent) as f32))
            .flex_shrink_0()
            .px(px(8.0))
            .py(px(4.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .rounded(px(RADIUS_MD))
            .cursor_pointer()
            .hover(|s| s.bg(hsla(Ink::Raised.color(A))))
            .child(first)
            .children(lines.into_iter().map(|l| l.elide()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_row(&id, cx);
            }))
            .part_at("Notch Session Row", Corner::TopTrailing, A, cx)
    }

    fn peek(&self, id: &str, cx: &mut Context<Self>) -> Option<Div> {
        let agent = self.model.agent(id)?;
        if let Some(card) = self.model.card(id) {
            let element = match &card {
                Card::Question(q) => self
                    .question_card(id, q, Some(&agent.name), cx)
                    .max_h(px(MAX_CARD as f32)),
                Card::Permission(r) => self.permission_card(r, Some(&agent.name), cx),
            };
            return Some(
                div()
                    .px(px(CARD_SIDE_PADDING))
                    .pt(px(6.0))
                    .flex()
                    .flex_col()
                    .child(element),
            );
        }
        let group_status = status(agent.group);
        let open = agent.id.clone();
        let text_line = self.model.peek_text(agent).map(|t| last_paragraph(&t));
        Some(
            div().px(px(12.0)).pt(px(6.0)).flex().flex_col().child(
                div()
                    .id("peek")
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .child(
                        div()
                            .h(px(22.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(status_pill(group_status, group_status.word(), A))
                            .child(
                                text(agent.name.clone(), TypeRole::Heading, Ink::Text)
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .elide(),
                            )
                            .child(tag(&agent.host))
                            .child(text(t::notch::open(), TypeRole::Meta, Ink::TextMuted)),
                    )
                    .children(text_line.map(|t| text(t, TypeRole::Body, Ink::Text).line_clamp(3)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_row(&open, cx);
                    }))
                    .part_at("Peek", Corner::Trailing, A, cx),
            ),
        )
    }

    fn detail(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Div> {
        let count = self.model.snapshot(id).map_or(0, |s| s.lines.len());
        let seen = Some((id.to_owned(), count));
        if self.scrolled_for != seen {
            self.scroll.scroll_to_bottom();
            self.scrolled_for = seen;
        }
        let m = &self.model;
        let agent = m.agent(id)?;
        let lines = m.snapshot(id).map(|s| s.lines.as_slice()).unwrap_or(&[]);
        let card = self.model.card(id).map(|card| match card {
            Card::Question(q) => self.question_card(id, &q, None, cx),
            Card::Permission(r) => self.permission_card(&r, None, cx).flex_shrink_0(),
        });
        let needs = agent
            .detail
            .as_deref()
            .filter(|d| card.is_none() && agent.group == AgentGroup::NeedsInput && !d.is_empty())
            .map(needs_box);
        let conversation = scrollable(
            div()
                .id("notch-conversation")
                .overflow_y_scroll()
                .pr(px(GUTTER))
                .flex_1()
                .min_h(px(0.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .when(lines.is_empty(), |c| {
                    c.child(text(
                        t::notch::no_messages(),
                        TypeRole::Meta,
                        Ink::TextMuted,
                    ))
                })
                .children(lines.iter().map(bubble))
                .children(needs),
        )
        .tracking(&self.scroll);
        let footer = card.unwrap_or_else(|| {
            let note = if agent.label == "Exited" {
                t::notch::exited()
            } else {
                t::notch::read_only()
            };
            text(note, TypeRole::Meta, Ink::TextMuted).flex_shrink_0()
        });
        Some(
            div()
                .px(px(12.0))
                .pt(px(4.0))
                .pb(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(self.header(agent, cx))
                .children(self.reload_menu_panel(agent, cx))
                .child(conversation)
                .child(footer)
                .part_inside("Notch Detail", Corner::BottomTrailing, A, cx),
        )
    }
}

impl Render for NotchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focused = self.answer.editor().read(cx).is_focused(window);
        self.sync_note(window, cx);
        let opening = (self.canvas.small && self.model.state != NotchState::Collapsed)
            .then(|| std::mem::replace(&mut self.model.state, NotchState::Collapsed));
        let shape = self.shape(window, cx);
        if let Some(state) = opening {
            self.model.state = state;
        }
        div()
            .relative()
            .size_full()
            .line_height(relative(super::cards::LINE))
            .when(self.backdrop, |root| root.child(self.backdrop()))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(shape),
            )
    }
}
