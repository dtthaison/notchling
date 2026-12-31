use gpui::{div, prelude::*, px, relative, Context, Div, SharedString, Window};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, editor_field, hsla, label, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::assistant::{
    approve_request, clear_foreign_request, drop_request, forget_request, journal_steps, kind_word,
    media_pin_request, media_remove_request, media_tiles, preview_shown, size_words,
    skill_remove_request, skill_toggle_request, soul_revert_request, undo_request, Fact, Page,
};
use super::assistant_page::{
    can_revert, can_save_soul, can_say, core_title, current_version, fill_line, gauge_ink,
    needs_fold, newer, older, reason_words, skill_ink, skill_toggle_word, starts_conversation,
    turn_ink, turn_lines, turn_word, turns_newest_first, Tab, CORES, FOLD_LINES,
};
use super::assistant_view::AssistantView;

pub(super) fn section(title: &str, a: Appearance) -> Div {
    label(title, TypeRole::Section, Ink::TextFaint, a)
}

pub(super) fn boxed(a: Appearance) -> Div {
    card(a)
        .px(px(12.0))
        .py(px(10.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
}

pub(super) fn wrap(text: &str, role: TypeRole, ink: Ink, a: Appearance) -> Div {
    div()
        .flex_1()
        .min_w(px(0.0))
        .child(label(text, role, ink, a))
}

impl AssistantView {
    pub(super) fn tab_body(
        &self,
        page: &Page,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        match self.tab {
            Tab::Conversation => self.conversation(page, window, a, cx),
            Tab::Soul => self.soul_tab(page, window, a, cx),
            Tab::Memory => self.memory_tab(page, a, cx),
            Tab::Skills => self
                .skills_tab(page, a, cx)
                .children(self.secrets_section(a, cx)),
            Tab::Journal => self.journal_tab(page, a, cx),
            Tab::Media => self.media_tab(page, a, cx),
            Tab::Actions => self.actions_tab(page, window, a, cx),
        }
    }

    fn media_tab(&self, page: &Page, a: Appearance, cx: &mut Context<Self>) -> Div {
        let shelf = &page.media;
        let mut out = div().flex().flex_col().gap(px(8.0)).child(
            boxed(a)
                .child(section(t::bots::assistant_tab_media(), a))
                .child(label(
                    &t::bots::assistant_media_storage(
                        &size_words(shelf.used),
                        &size_words(shelf.max),
                    ),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                )),
        );
        if shelf.items.is_empty() {
            return out.child(boxed(a).child(label(
                t::bots::assistant_media_empty(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            )));
        }
        for item in &shelf.items {
            let (pin_row, gone_id) = (item.clone(), item.id.clone());
            let pin = self.action_button(
                format!("bots-assistant-media-pin-{}", item.id),
                if item.pinned {
                    t::bots::assistant_media_unpin()
                } else {
                    t::bots::assistant_media_pin()
                },
                ButtonKind::Secondary,
                true,
                a,
                cx,
                move |this| {
                    this.page
                        .as_ref()
                        .map(|p| media_pin_request(&p.bot, &pin_row))
                },
            );
            let remove = self.action_button(
                format!("bots-assistant-media-remove-{}", item.id),
                t::bots::assistant_media_remove(),
                ButtonKind::Ghost,
                true,
                a,
                cx,
                move |this| {
                    this.page
                        .as_ref()
                        .map(|p| media_remove_request(&p.bot, &gone_id))
                },
            );
            let mut meta = vec![kind_word(&item.kind).to_string(), size_words(item.size)];
            if item.ai_generated {
                meta.push(t::bots::assistant_media_ai_generated().to_string());
            }
            if item.private {
                meta.push(t::bots::assistant_media_private_label().to_string());
            }
            let name = if item.name.is_empty() {
                item.id.as_str()
            } else {
                item.name.as_str()
            };
            let text = div()
                .flex_1()
                .min_w(px(160.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(label(name, TypeRole::Label, Ink::Text, a))
                .child(label(&meta.join(" · "), TypeRole::Meta, Ink::TextFaint, a));
            out = out.child(
                boxed(a).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap(px(8.0))
                        .children(page.thumbs.get(&item.id).map(|b| thumb(&item.id, b, 40.0)))
                        .child(text)
                        .child(div().flex().gap(px(6.0)).child(pin).child(remove)),
                ),
            );
        }
        out
    }

    fn conversation(
        &self,
        page: &Page,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = self.say.read(cx).is_focused(window);
        let text = self.say.read(cx).text().to_owned();
        let send = button(
            "bots-assistant-say",
            t::bots::assistant_say(),
            ButtonKind::Primary,
            self.state(can_say(&text)),
            a,
        )
        .when(self.actions.is_some() && can_say(&text), |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.send_say(cx)))
        });
        let mut out = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(editor_field(&self.say, focused, a).w_full())
            .child(div().flex().justify_end().child(send));
        let rows = turns_newest_first(page);
        if page.current_from.is_none() && !rows.is_empty() {
            out = out.child(Self::conversation_start(a));
        }
        if rows.is_empty() {
            return out.child(label(
                t::bots::assistant_turns_empty(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        }
        for turn in rows {
            let ink = turn_ink(&turn.state);
            let mut meta = vec![
                turn_word(&turn.state).to_owned(),
                crate::chat::format::age(self.now(), turn.started),
            ];
            if turn.by_agent {
                meta.push(t::bots::assistant_by_agent().to_owned());
            }
            let mut c = boxed(a).gap(px(4.0)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(Self::dot(ink, a))
                    .child(wrap(&meta.join(" · "), TypeRole::Meta, Ink::TextMuted, a)),
            );
            c = c.child(label(&turn.text, TypeRole::Body, Ink::Text, a));
            let tiles = media_tiles(turn, &page.media, t::bots::assistant_media_ai_generated());
            if !tiles.is_empty() {
                c = c.child(div().flex().flex_wrap().gap(px(6.0)).children(
                    turn.media.iter().zip(tiles.iter()).map(|(id, tile)| {
                        card(a)
                            .px(px(8.0))
                            .py(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(page.thumbs.get(id).map(|b| thumb(id, b, 32.0)))
                            .child(label(tile, TypeRole::Meta, Ink::TextMuted, a))
                    }),
                ));
            }
            if !turn.reply.is_empty() {
                c = c.child(label(&turn.reply, TypeRole::Body, Ink::TextMuted, a));
            }
            if !turn.reason.is_empty() {
                c = c.child(label(
                    reason_words(&turn.reason),
                    TypeRole::Meta,
                    Ink::Expired,
                    a,
                ));
            }
            let offset =
                notchling_engine::pages::clock::local_offset_secs(self.now() as f64 / 1000.0);
            for line in turn_lines(turn, &|at| {
                crate::sheets::client_check::clock_text(at, offset)
            }) {
                c = c.child(wrap(&line, TypeRole::Meta, Ink::TextFaint, a));
            }
            out = out.child(c);
            if starts_conversation(page, turn) {
                out = out.child(Self::conversation_start(a));
            }
        }
        out
    }

    fn conversation_start(a: Appearance) -> Div {
        div().flex().justify_center().py(px(2.0)).child(label(
            t::bots::assistant_new_conversation(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ))
    }

    fn soul_tab(&self, page: &Page, window: &Window, a: Appearance, cx: &mut Context<Self>) -> Div {
        let focused = self.soul.read(cx).is_focused(window);
        let edited = self.soul.read(cx).text().to_owned();
        let dirty = can_save_soul(&edited, &self.soul_saved);
        let save = button(
            "bots-assistant-soul-save",
            t::bots::assistant_soul_save(),
            ButtonKind::Primary,
            self.state(dirty),
            a,
        )
        .when(self.actions.is_some() && dirty, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.save_soul(cx)))
        });
        let reset = button(
            "bots-assistant-soul-reset",
            t::bots::assistant_soul_reset(),
            ButtonKind::Secondary,
            self.state(edited != self.soul_saved),
            a,
        )
        .when(edited != self.soul_saved, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.reset_soul(cx)))
        });
        let editor = boxed(a)
            .child(section(t::bots::assistant_soul(), a))
            .child(editor_field(&self.soul, focused, a).w_full())
            .child(label(
                t::bots::assistant_soul_note(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ))
            .child(div().flex().gap(px(8.0)).child(save).child(reset));
        let mut history = boxed(a).child(section(t::bots::assistant_history(), a));
        if page.soul_versions.is_empty() {
            history = history.child(label(
                t::bots::assistant_history_empty(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        }
        let current = current_version(&page.soul_versions);
        for v in &page.soul_versions {
            let line = t::bots::assistant_history_line(
                &v.version.to_string(),
                &v.by,
                &crate::chat::format::age(self.now(), v.at),
            );
            let trailing = if Some(v.version) == current {
                label(
                    t::bots::assistant_history_current(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                )
                .into_any_element()
            } else {
                let to = v.version;
                self.action_button(
                    format!("bots-assistant-revert-{to}"),
                    t::bots::assistant_revert(),
                    ButtonKind::Secondary,
                    can_revert(&page.soul_versions, to),
                    a,
                    cx,
                    move |this| this.page.as_ref().map(|p| soul_revert_request(&p.bot, to)),
                )
            };
            history = history.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(wrap(&line, TypeRole::Body, Ink::Text, a))
                    .child(trailing),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(editor)
            .child(history)
    }

    fn fact_row(&self, fact: &Fact, staged: bool, a: Appearance, cx: &mut Context<Self>) -> Div {
        let id = fact.id.clone();
        let mut buttons = div().flex().flex_shrink_0().gap(px(6.0));
        if staged {
            let (i1, i2) = (id.clone(), id.clone());
            buttons = buttons
                .child(self.action_button(
                    format!("bots-assistant-approve-{id}"),
                    t::bots::assistant_approve(),
                    ButtonKind::Primary,
                    true,
                    a,
                    cx,
                    move |this| this.page.as_ref().map(|p| approve_request(&p.bot, &i1)),
                ))
                .child(self.action_button(
                    format!("bots-assistant-drop-{id}"),
                    t::bots::assistant_drop(),
                    ButtonKind::Secondary,
                    true,
                    a,
                    cx,
                    move |this| this.page.as_ref().map(|p| drop_request(&p.bot, &i2)),
                ));
        } else {
            buttons = buttons.child(self.action_button(
                format!("bots-assistant-forget-{id}"),
                t::bots::assistant_forget(),
                ButtonKind::Ghost,
                true,
                a,
                cx,
                move |this| this.page.as_ref().map(|p| forget_request(&p.bot, &id)),
            ));
        }
        let folds = needs_fold(&fact.text);
        let open = self.expanded.contains(&fact.id);
        let mut text = label(&fact.text, TypeRole::Body, Ink::Text, a);
        if folds && !open {
            text = text
                .overflow_hidden()
                .text_ellipsis()
                .line_clamp(FOLD_LINES);
        }
        let selector = format!("bots-assistant-fact-{}", fact.id);
        let mut column = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(text.debug_selector(move || selector.clone()));
        if folds {
            let word = if open {
                t::bots::assistant_less()
            } else {
                t::bots::assistant_more()
            };
            let fid = fact.id.clone();
            column = column.child(
                div()
                    .id(SharedString::from(format!(
                        "bots-assistant-fold-{}",
                        fact.id
                    )))
                    .cursor_pointer()
                    .child(label(word, TypeRole::Meta, Ink::AccentText, a))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(&fid, cx))),
            );
        }
        div()
            .flex()
            .items_start()
            .gap(px(8.0))
            .child(column)
            .child(buttons)
    }

    fn gauge(&self, page: &Page, core: &str, cap: usize, a: Appearance) -> Div {
        let (f, line) = fill_line(&page.memory, core, cap);
        let ink = gauge_ink(f);
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px(8.0))
                    .child(section(core_title(core), a))
                    .child(label(&line, TypeRole::Meta, ink, a)),
            )
            .child(
                div()
                    .h(px(4.0))
                    .w_full()
                    .rounded_full()
                    .fill(Ink::Raised, a)
                    .child(div().h_full().w(relative(f)).rounded_full().fill(ink, a)),
            )
    }

    fn memory_tab(&self, page: &Page, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut out = div().flex().flex_col().gap(px(12.0));
        if let Some(change) = self.change.clone() {
            let undo = self.action_button(
                "bots-assistant-undo",
                t::bots::assistant_undo(),
                ButtonKind::Secondary,
                true,
                a,
                cx,
                move |this| this.page.as_ref().map(|p| undo_request(&p.bot, &change)),
            );
            out = out.child(
                boxed(a).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(wrap(
                            t::bots::assistant_changed(),
                            TypeRole::Body,
                            Ink::Text,
                            a,
                        ))
                        .child(undo),
                ),
            );
        }
        if !page.memory.staged.is_empty() {
            let mut staged = boxed(a).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(Self::dot(Ink::Needs, a))
                    .child(section(t::bots::assistant_staged(), a)),
            );
            for fact in &page.memory.staged {
                staged = staged.child(self.fact_row(fact, true, a, cx));
            }
            out = out.child(staged);
        }
        for (core, cap) in CORES {
            let mut c = boxed(a).child(self.gauge(page, core, cap, a));
            let facts: Vec<&Fact> = page
                .memory
                .entries
                .iter()
                .filter(|f| f.core == core)
                .collect();
            if facts.is_empty() {
                c = c.child(label(
                    t::bots::assistant_memory_empty(),
                    TypeRole::Body,
                    Ink::TextMuted,
                    a,
                ));
            }
            for fact in facts {
                c = c.child(self.fact_row(fact, false, a, cx));
            }
            out = out.child(c);
        }
        if !page.memory.foreign.is_empty() {
            let clear = self.action_button(
                "bots-assistant-clear",
                t::bots::assistant_clear(),
                ButtonKind::Secondary,
                true,
                a,
                cx,
                |this| this.page.as_ref().map(|p| clear_foreign_request(&p.bot)),
            );
            let mut c = boxed(a).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(Self::dot(Ink::Needs, a))
                    .child(
                        div()
                            .flex_1()
                            .child(section(t::bots::assistant_foreign(), a)),
                    )
                    .child(clear),
            );
            for line in &page.memory.foreign {
                c = c.child(label(line, TypeRole::Mono, Ink::TextMuted, a));
            }
            out = out.child(c);
        }
        out
    }

    fn add_skill_button(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let live = self.actions.is_some();
        let add = button(
            "bots-assistant-skill-add",
            t::bots::assistant_skill_add(),
            ButtonKind::Secondary,
            PartState::Rest,
            a,
        )
        .when(live, |b| {
            b.on_click(cx.listener(|this, _, _, cx| this.add_skill(cx)))
        });
        div().flex().justify_end().child(add)
    }

    fn pending_skill_card(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let p = self.pending_skill.as_ref()?;
        let heading = if p.replaces {
            t::bots::assistant_skill_confirm_replace(&p.name)
        } else {
            t::bots::assistant_skill_confirm_add().to_owned()
        };
        let add = button(
            "bots-assistant-skill-confirm",
            t::bots::assistant_skill_install(),
            ButtonKind::Primary,
            PartState::Rest,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| this.confirm_skill(cx)));
        let cancel = button(
            "bots-assistant-skill-cancel",
            t::bots::assistant_skill_cancel(),
            ButtonKind::Secondary,
            PartState::Rest,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| this.cancel_skill(cx)));
        let (parts, hidden) = preview_shown(p, self.skill_all);
        let mut c = boxed(a).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(wrap(&heading, TypeRole::Section, Ink::TextFaint, a))
                .when(hidden > 0, |row| {
                    row.child(label(
                        &t::bots::assistant_skill_hidden(hidden),
                        TypeRole::Meta,
                        Ink::Needs,
                        a,
                    ))
                })
                .child(cancel)
                .child(add),
        );
        for w in &p.warnings {
            c = c.child(label(
                &t::bots::assistant_skill_warning(w),
                TypeRole::Body,
                Ink::Needs,
                a,
            ));
        }
        for part in parts {
            c = c.child(if part.quote {
                div()
                    .border_l_2()
                    .border_color(hsla(Ink::Hairline.color(a)))
                    .pl(px(10.0))
                    .min_w(px(0.0))
                    .child(label(&part.text, TypeRole::Mono, Ink::TextMuted, a))
            } else {
                wrap(&part.text, TypeRole::Body, Ink::Text, a)
            });
        }
        if hidden > 0 {
            c = c.child(
                div().flex().child(
                    button(
                        "bots-assistant-skill-show-all",
                        t::bots::assistant_skill_show_all(),
                        ButtonKind::Secondary,
                        PartState::Rest,
                        a,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.show_all_skill(cx))),
                ),
            );
        }
        Some(c)
    }

    fn skills_tab(&self, page: &Page, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut out = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.add_skill_button(a, cx))
            .children(self.pending_skill_card(a, cx));
        if page.skills.is_empty() {
            return out.child(boxed(a).child(label(
                t::bots::assistant_skills_empty(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            )));
        }
        for skill in &page.skills {
            let (s1, n2) = (skill.clone(), skill.name.clone());
            let toggle = self.action_button(
                format!("bots-assistant-skill-toggle-{}", skill.name),
                skill_toggle_word(skill),
                ButtonKind::Secondary,
                true,
                a,
                cx,
                move |this| {
                    this.page
                        .as_ref()
                        .map(|p| skill_toggle_request(&p.bot, &s1))
                },
            );
            let remove = self.action_button(
                format!("bots-assistant-skill-remove-{}", skill.name),
                t::bots::assistant_skill_remove(),
                ButtonKind::Ghost,
                true,
                a,
                cx,
                move |this| {
                    this.page
                        .as_ref()
                        .map(|p| skill_remove_request(&p.bot, &n2))
                },
            );
            let mut text = div()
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
                        .child(Self::dot(skill_ink(skill), a))
                        .child(label(&skill.name, TypeRole::Label, Ink::Text, a)),
                )
                .child(label(&skill.description, TypeRole::Body, Ink::TextMuted, a))
                .child(label(
                    &t::bots::assistant_skill_source(&skill.source),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
            if skill.origin_changed {
                text = text.child(label(
                    t::bots::assistant_skill_changed(),
                    TypeRole::Meta,
                    Ink::Needs,
                    a,
                ));
            }
            out = out.child(
                boxed(a).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap(px(8.0))
                        .child(text)
                        .child(div().flex().gap(px(6.0)).child(toggle).child(remove)),
                ),
            );
        }
        out
    }

    fn day_picker(&self, day: &str, a: Appearance, cx: &mut Context<Self>) -> Div {
        let step = |id: &'static str,
                    word: &'static str,
                    to: Option<String>,
                    cx: &mut Context<Self>| {
            let ready = to.is_some();
            button(id, word, ButtonKind::Secondary, self.state(ready), a).when_some(to, |b, to| {
                b.on_click(cx.listener(move |this, _, _, cx| this.show_day(to.clone(), cx)))
            })
        };
        let older_button = step(
            "bots-assistant-journal-older",
            t::bots::assistant_journal_older(),
            older(&self.days, day),
            cx,
        );
        let newer_button = step(
            "bots-assistant-journal-newer",
            t::bots::assistant_journal_newer(),
            newer(&self.days, day),
            cx,
        );
        div()
            .debug_selector(|| "bots-assistant-days".to_owned())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(older_button)
            .child(wrap(
                &t::bots::assistant_journal_days(self.days.len() as i64, day),
                TypeRole::Label,
                Ink::Text,
                a,
            ))
            .child(newer_button)
    }

    fn journal_tab(&self, page: &Page, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut c = match self.day.clone() {
            Some(day) if !self.days.is_empty() => boxed(a).child(self.day_picker(&day, a, cx)),
            _ => boxed(a).child(section(t::bots::assistant_journal_today(), a)),
        };
        let Some(steps) = journal_steps(
            self.day_steps.as_deref(),
            &page.journal,
            self.journal_picked(),
        ) else {
            return c.child(label(
                t::bots::assistant_journal_loading(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        };
        if steps.is_empty() {
            return c.child(label(
                t::bots::assistant_journal_empty(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ));
        }
        for step in steps {
            c = c.child(label(step, TypeRole::Mono, Ink::Text, a));
        }
        c
    }
}

thread_local! {
    static THUMBS: std::cell::RefCell<std::collections::HashMap<(String, usize), std::sync::Arc<gpui::Image>>> =
        Default::default();
}

fn thumb(id: &str, bytes: &[u8], side: f32) -> gpui::Img {
    let key = (id.to_owned(), bytes.len());
    let image = THUMBS.with(|t| {
        let mut t = t.borrow_mut();
        if t.len() > 4 * super::assistant::THUMBS_SHOWN {
            t.clear();
        }
        t.entry(key)
            .or_insert_with(|| {
                std::sync::Arc::new(gpui::Image::from_bytes(
                    gpui::ImageFormat::Webp,
                    bytes.to_vec(),
                ))
            })
            .clone()
    });
    crate::mac::images::memory(&image, None, side, side, crate::chat::image_fit::Fit::Cover)
        .size(px(side))
        .flex_none()
        .rounded(px(4.0))
}
