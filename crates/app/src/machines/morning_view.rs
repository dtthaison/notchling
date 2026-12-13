use super::browse_view::button;
use gpui::{div, prelude::*, px, Context, Div, SharedString, Stateful};
use notchling_engine::machines::merge::MergeOutcome;
use notchling_engine::machines::morning::{MorningItem, MorningKind};
use notchling_engine::machines::status::{NeedsYouEntry, ReadyEntry, StuckEntry};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{card, editor_field, icon, label};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale::machine as t;

use super::editors::Key;
use super::view::{busy_line, mono_box, text_line, Confirming, MachinesView, CARD_PADDING};

fn state(busy: bool) -> PartState {
    if busy {
        PartState::Disabled
    } else {
        PartState::Rest
    }
}

impl MachinesView {
    fn item_title(item: &MorningItem, branch: Option<&str>, a: Appearance) -> Div {
        let line: Vec<&str> = [Some(item.machine.as_str()), branch]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(label(
                &format!("{} #{}", item.repo, item.issue),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ))
            .child(text_line(&item.title, TypeRole::Heading, Ink::Text, a))
            .child(label(&line.join(" · "), TypeRole::Meta, Ink::TextFaint, a))
    }

    fn action_status(&self, item: &MorningItem, a: Appearance) -> Div {
        let actions = &self.model.parts.actions;
        let mut column = div().flex().flex_col().gap(px(4.0));
        if actions.is_running(&item.id) {
            column = column.child(busy_line(
                SharedString::from(format!("working-{}", item.id)),
                t::browser_working(),
                TypeRole::Label,
                Ink::TextMuted,
                a,
            ));
        }
        let error = actions.last_error(&item.id);
        if let Some(error) = &error {
            column = column.child(text_line(error, TypeRole::Meta, Ink::Expired, a));
        }
        let note = self
            .model
            .done
            .get(&item.id)
            .cloned()
            .or_else(|| actions.note(&item.id));
        if let (Some(note), None) = (note, error) {
            column = column.child(label(&format!("✓ {note}"), TypeRole::Label, Ink::Done, a));
        }
        column
    }

    fn note_field(
        &self,
        item_id: &str,
        placeholder: &str,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let text = self.notes.get(item_id).cloned().unwrap_or_default();
        let key = Key::Note(item_id.to_owned());
        let editor = self.editor(key.clone(), placeholder, false, &text, cx);
        div()
            .id(SharedString::from(format!("note-{item_id}")))
            .debug_selector(|| format!("note-{item_id}"))
            .flex_1()
            .min_w(px(0.0))
            .child(editor_field(&editor, self.editors.is_focus(&key), a).w_full())
    }

    pub(super) fn note_block(&self, item: &MorningItem) -> Option<&'static str> {
        if !self.model.may_act(item) {
            Some(t::browser_item_unavailable())
        } else if self
            .notes
            .get(&item.id)
            .is_none_or(|text| text.trim().is_empty())
        {
            Some(if item.kind == MorningKind::Ready {
                t::browser_enter_note()
            } else {
                t::browser_enter_answer()
            })
        } else {
            None
        }
    }

    pub(super) fn send_note(&mut self, item_id: &str, cx: &mut Context<Self>) {
        let text = self
            .notes
            .get(item_id)
            .map(|t| t.trim().to_owned())
            .unwrap_or_default();
        let Some(item) = self.model.items.iter().find(|i| i.id == item_id).cloned() else {
            return;
        };
        if text.is_empty() || !self.model.may_act(&item) {
            return;
        }
        self.notes.remove(item_id);
        self.editors.forget_note(item_id);
        self.sending_back.remove(item_id);
        self.typing = None;
        let i = item.clone();
        match item.kind {
            MorningKind::Ready => self.perform(
                &item,
                Some(t::browser_sent_back()),
                move |acts| acts.send_back(&i, &text),
                cx,
            ),
            MorningKind::NeedsYou => self.perform(
                &item,
                Some(t::browser_answered()),
                move |acts| acts.answer(&i, &text),
                cx,
            ),
            MorningKind::Stuck => {}
        }
    }

    pub(super) fn ready_card(
        &self,
        item: &MorningItem,
        entry: &ReadyEntry,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let busy = !self.model.may_act(item);
        let outcome: Option<MergeOutcome> = self.model.parts.actions.outcome(item);
        let bid = |part: &str| SharedString::from(format!("{part}-{}", item.id));
        let (i1, i2, i3, i4, i5, i6) = (
            item.clone(),
            item.clone(),
            item.clone(),
            item.clone(),
            item.clone(),
            item.clone(),
        );
        let mut buttons = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(
                button(
                    bid("merge"),
                    t::browser_merge(),
                    ButtonKind::Primary,
                    state(busy),
                    a,
                )
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        let i = i1.clone();
                        this.perform(
                            &i1,
                            Some(t::browser_merged()),
                            move |acts| acts.merge(&i),
                            cx,
                        )
                    }))
                }),
            )
            .child(
                button(
                    bid("diff"),
                    t::browser_diff(),
                    ButtonKind::Secondary,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.show_diff(&i2, cx))),
            )
            .child(
                button(
                    bid("send-back"),
                    t::browser_send_back(),
                    ButtonKind::Secondary,
                    state(busy),
                    a,
                )
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        if !this.sending_back.remove(&i3.id) {
                            this.sending_back.insert(i3.id.clone());
                            this.typing = Some(i3.id.clone());
                            this.editors.want(Key::Note(i3.id.clone()));
                        }
                        cx.notify();
                    }))
                }),
            )
            .child(
                button(
                    bid("close"),
                    t::browser_close(),
                    ButtonKind::Ghost,
                    state(busy),
                    a,
                )
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        this.confirming = Some(Confirming::Close(i4.clone()));
                        cx.notify();
                    }))
                }),
            );
        if outcome.as_ref().is_some_and(MergeOutcome::can_retry_push) {
            buttons = buttons.child(
                button(
                    bid("retry-push"),
                    t::browser_retry_push(),
                    ButtonKind::Primary,
                    state(busy),
                    a,
                )
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        let i = i5.clone();
                        this.perform(
                            &i5,
                            Some(t::browser_pushed()),
                            move |acts| acts.retry_push(&i),
                            cx,
                        )
                    }))
                }),
            );
        }
        if outcome.as_ref().is_some_and(MergeOutcome::can_undo) {
            buttons = buttons.child(
                button(
                    bid("undo-merge"),
                    t::browser_undo_merge(),
                    ButtonKind::Secondary,
                    state(busy),
                    a,
                )
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        let i = i6.clone();
                        this.perform(&i6, None, move |acts| acts.undo_merge(&i), cx)
                    }))
                }),
            );
        }
        let mut body = card(a)
            .w_full()
            .p(px(CARD_PADDING))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(Self::item_title(item, Some(&entry.branch), a));
        if let Some(comment) = &item.comment {
            body = body.child(text_line(comment, TypeRole::Body, Ink::Text, a));
        }
        body = body.child(buttons);
        if self.sending_back.contains(&item.id) {
            let id = item.id.clone();
            let blocked = self.note_block(item);
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.note_field(&item.id, t::browser_worker_question(), a, cx))
                    .child(
                        button(
                            bid("send"),
                            t::browser_send(),
                            ButtonKind::Primary,
                            state(blocked.is_some()),
                            a,
                        )
                        .when_some(blocked, |b, why| {
                            crate::mac::gate::tip_text(b, why.into(), a)
                        })
                        .when(blocked.is_none(), |b| {
                            b.on_click(cx.listener(move |this, _, _, cx| this.send_note(&id, cx)))
                        }),
                    ),
            );
        }
        if let Some(outcome) = &outcome {
            body = body.child(checklist(outcome, a));
        }
        body.child(self.action_status(item, a))
    }

    pub(super) fn needs_you_card(
        &self,
        item: &MorningItem,
        entry: &NeedsYouEntry,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let busy = !self.model.may_act(item);
        let bid = |part: &str| SharedString::from(format!("{part}-{}", item.id));
        let recommend = entry.recommend.as_deref().filter(|r| !r.is_empty());
        let mut body = card(a)
            .w_full()
            .p(px(CARD_PADDING))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(Self::item_title(item, entry.branch.as_deref(), a));
        match entry.question.as_deref().filter(|q| !q.is_empty()) {
            Some(question) => {
                body = body.child(text_line(question, TypeRole::Body, Ink::Text, a));
                if !entry.reason.is_empty() {
                    body = body.child(text_line(&entry.reason, TypeRole::Meta, Ink::TextMuted, a));
                }
            }
            None if !entry.reason.is_empty() => {
                body = body.child(text_line(&entry.reason, TypeRole::Body, Ink::Text, a));
            }
            None => {}
        }
        if let Some(r) = recommend {
            body = body.child(label(
                &t::browser_recommended(r),
                TypeRole::Label,
                Ink::AccentText,
                a,
            ));
        }
        if !entry.options.is_empty() {
            let mut options = div().flex().flex_wrap().gap(px(8.0));
            for (k, option) in entry.options.iter().enumerate() {
                let (i, text) = (item.clone(), option.clone());
                options = options.child(
                    button(
                        bid(&format!("option-{k}")),
                        option,
                        ButtonKind::Secondary,
                        state(busy),
                        a,
                    )
                    .when(!busy, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            let (i2, t) = (i.clone(), text.clone());
                            this.perform(
                                &i,
                                Some(t::browser_answered()),
                                move |acts| acts.answer(&i2, &t),
                                cx,
                            )
                        }))
                    }),
                );
            }
            body = body.child(options);
        }
        let id = item.id.clone();
        let blocked = self.note_block(item);
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(self.note_field(&item.id, t::browser_answer_prompt(), a, cx))
                .child(
                    button(
                        bid("answer"),
                        t::browser_answer(),
                        ButtonKind::Primary,
                        state(blocked.is_some()),
                        a,
                    )
                    .when_some(blocked, |b, why| {
                        crate::mac::gate::tip_text(b, why.into(), a)
                    })
                    .when(blocked.is_none(), |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| this.send_note(&id, cx)))
                    }),
                ),
        );
        let (i1, i2) = (item.clone(), item.clone());
        let mut row = div().flex().flex_wrap().gap(px(8.0));
        if recommend.is_some() {
            row = row.child(
                button(
                    bid("use-recommended"),
                    t::browser_use_recommended(),
                    ButtonKind::Secondary,
                    state(busy),
                    a,
                )
                .when(!busy, |b| {
                    b.on_click(cx.listener(move |this, _, _, cx| {
                        let i = i1.clone();
                        this.perform(
                            &i1,
                            Some(t::browser_used_recommended()),
                            move |acts| acts.use_recommended(&i),
                            cx,
                        )
                    }))
                }),
            );
        }
        row = row.child(
            button(
                bid("close"),
                t::browser_close(),
                ButtonKind::Ghost,
                state(busy),
                a,
            )
            .when(!busy, |b| {
                b.on_click(cx.listener(move |this, _, _, cx| {
                    this.confirming = Some(Confirming::Close(i2.clone()));
                    cx.notify();
                }))
            }),
        );
        body.child(row).child(self.action_status(item, a))
    }

    pub(super) fn stuck_card(
        &self,
        item: &MorningItem,
        entry: &StuckEntry,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let busy = !self.model.may_act(item);
        let bid = |part: &str| SharedString::from(format!("{part}-{}", item.id));
        let mut body = card(a)
            .w_full()
            .p(px(CARD_PADDING))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(Self::item_title(item, entry.branch.as_deref(), a));
        if !entry.reason.is_empty() {
            body = body.child(text_line(&entry.reason, TypeRole::Body, Ink::Text, a));
        }
        if !entry.report_tail.is_empty() {
            body = body
                .child(label(
                    t::browser_report_tail(),
                    TypeRole::Label,
                    Ink::TextMuted,
                    a,
                ))
                .child(mono_box(
                    format!("report-{}", item.id),
                    &entry.report_tail,
                    180.0,
                    a,
                ));
        }
        let (i1, i2) = (item.clone(), item.clone());
        body = body.child(
            div()
                .flex()
                .gap(px(8.0))
                .child(
                    button(
                        bid("retry"),
                        t::browser_retry(),
                        ButtonKind::Primary,
                        state(busy),
                        a,
                    )
                    .when(!busy, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            let i = i1.clone();
                            this.perform(
                                &i1,
                                Some(t::browser_queued()),
                                move |acts| acts.retry(&i),
                                cx,
                            )
                        }))
                    }),
                )
                .child(
                    button(
                        bid("drop"),
                        t::browser_drop(),
                        ButtonKind::Ghost,
                        state(busy),
                        a,
                    )
                    .when(!busy, |b| {
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            this.confirming = Some(Confirming::Drop(i2.clone()));
                            cx.notify();
                        }))
                    }),
                ),
        );
        body.child(self.action_status(item, a))
    }
}

fn checklist(outcome: &MergeOutcome, a: Appearance) -> Div {
    let steps = [
        ("fetched", outcome.fetched),
        ("merged", outcome.merged),
        ("checked", outcome.checked),
        ("pushed", outcome.pushed),
        ("closed", outcome.closed),
    ];
    let mut row = div().flex().flex_wrap().gap(px(14.0));
    for (name, ok) in steps {
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(icon(
                    if ok { Icon::Check } else { Icon::Circle },
                    TypeRole::Meta.spec().size,
                    if ok { Ink::Done } else { Ink::TextFaint },
                    a,
                ))
                .child(label(
                    name,
                    TypeRole::Meta,
                    if ok { Ink::Text } else { Ink::TextMuted },
                    a,
                )),
        );
    }
    row
}
