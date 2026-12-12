use gpui::{div, prelude::*, px, Context, Div, SharedString};
use notchling_kit::metric::RADIUS_MD;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{hsla, icon, label, KitPart, KitStyled};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};

use super::browse::Filter;
use super::browse_view::button;
use super::forms::AddForm;
use super::model::Sheet;
use super::view::{marked, MachinesView};
use crate::sheets::header::sheet_header_closing;
use notchling_kit::metric::SPACE;
use notchling_locale::{cluster, machine as t};

use crate::mac::gate;

impl MachinesView {
    pub(super) fn top_bar(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let can_act = self.model.can_act();
        let refresh = button(
            "refresh",
            t::browser_refresh(),
            ButtonKind::Secondary,
            if can_act {
                PartState::Rest
            } else {
                PartState::Disabled
            },
            a,
        );
        let refresh = match self.model.off_reason() {
            Some(off) => gate::tip_text(refresh, SharedString::from(off), a),
            None => refresh.on_click(cx.listener(|this, _, _, cx| this.refresh_all(cx))),
        };
        let add_block = self.model.add_block();
        let add = button(
            "add-machine",
            t::browser_add(),
            ButtonKind::Primary,
            gate::state(crate::acting::Control {
                enabled: add_block.is_none(),
                tooltip: None,
            }),
            a,
        );
        let add = match add_block {
            Some(why) => gate::tip_text(add, SharedString::from(why), a),
            None => add.on_click(cx.listener(|this, _, window, cx| {
                this.open_sheet(Sheet::Add(Box::new(AddForm::new())), window, cx)
            })),
        };
        sheet_header_closing(
            Icon::Server,
            cluster::title(),
            vec![refresh.into_any_element(), add.into_any_element()],
            a,
            cx,
            |_, window, _| window.remove_window(),
        )
    }

    pub(super) fn banner(
        mark: Icon,
        message: &str,
        tint: Ink,
        trailing: Option<gpui::Stateful<Div>>,
        a: Appearance,
    ) -> Div {
        div()
            .w_full()
            .p(px(12.0))
            .flex()
            .items_start()
            .gap(px(10.0))
            .rounded(px(RADIUS_MD))
            .fill(Ink::AccentWash, a)
            .border(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .child(icon(mark, TypeRole::Body.spec().size, tint, a))
            .child(
                label(message, TypeRole::Body, Ink::Text, a)
                    .flex_1()
                    .min_w(px(0.0)),
            )
            .children(trailing)
    }

    pub(super) fn banners(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut column = div().flex().flex_col().px(px(SPACE[2])).gap(px(SPACE[1]));
        if let Some(note) = self.model.unreadable_note() {
            let again = button(
                "check-again",
                t::browser_check_again(),
                ButtonKind::Secondary,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(|this, _, _, cx| this.refresh_all(cx)));
            column = column
                .child(Self::banner(
                    Icon::Warning,
                    &note,
                    Ink::Expired,
                    Some(again),
                    a,
                ))
                .child(label(
                    &self.model.registry_path(),
                    TypeRole::Mono,
                    Ink::TextMuted,
                    a,
                ));
        }
        if let Some(note) = &self.model.migration_note {
            let dismiss = button(
                "dismiss-migration",
                t::browser_dismiss(),
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.model.dismiss_migration_note();
                cx.notify();
            }));
            column = column.child(Self::banner(
                Icon::Resume,
                note,
                Ink::AccentText,
                Some(dismiss),
                a,
            ));
        }
        if let Some(rename) = self.model.rename_banner() {
            let go = button(
                "rename-secrets",
                t::browser_rename(),
                ButtonKind::Primary,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.rename_secrets(cx);
                cx.notify();
            }));
            column = column.child(Self::banner(
                Icon::Permission,
                &rename,
                Ink::AccentText,
                Some(go),
                a,
            ));
            if let Some(note) = &self.model.rename_note {
                column = column.child(label(note, TypeRole::Meta, Ink::Expired, a));
            }
        }
        if let Some(text) = self.model.versions_banner() {
            column = column.child(
                Self::banner(Icon::Info, text, Ink::AccentText, None, a).part(
                    "Versions Banner",
                    a,
                    cx,
                ),
            );
        }
        if let Some(text) = self.model.update_banner() {
            column = column.child(
                Self::banner(
                    Icon::Info,
                    text,
                    Ink::AccentText,
                    Some(
                        button(
                            "open-updates",
                            t::browser_updates(),
                            ButtonKind::Secondary,
                            PartState::Rest,
                            a,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.browser.clear(cx);
                            this.organization = None;
                            this.choose(Filter::Updates, cx)
                        })),
                    ),
                    a,
                )
                .part("Update Machines Banner", a, cx),
            );
        }
        let busy = self
            .model
            .machines
            .iter()
            .any(|m| self.model.engine().running(&m.name).is_some());
        for offer in self.model.update_offers() {
            let secret = offer.secret.clone();
            let state = if busy {
                PartState::Disabled
            } else {
                PartState::Rest
            };
            let update = button(
                SharedString::from(format!("update-{}", offer.secret)),
                &offer.title(),
                ButtonKind::Primary,
                state,
                a,
            )
            .debug_selector(|| "update-offer".into())
            .when(!busy, |b| {
                b.on_click(cx.listener(move |this, _, window, cx| {
                    this.model.request_update(&secret);
                    window.focus(&this.focus);
                    cx.notify();
                }))
            });
            column = column.child(Self::banner(
                Icon::Send,
                &format!("{} has a new value.", offer.secret),
                Ink::AccentText,
                Some(update),
                a,
            ));
            if let Some(note) = self.model.update_notes.get(&offer.secret) {
                column = column.child(label(note, TypeRole::Meta, Ink::Expired, a));
            }
        }
        if let Some(problem) = &self.model.registry_problem {
            column = column.child(marked(
                Icon::Warning,
                problem,
                TypeRole::Label,
                Ink::Expired,
                a,
            ));
        }
        if self.model.engine().save_refused() {
            column = column.child(marked(
                Icon::Warning,
                t::browser_not_saved(),
                TypeRole::Label,
                Ink::TextMuted,
                a,
            ));
        }
        if let Some(off) = self.model.parts.off {
            column = column.child(label(off, TypeRole::Meta, Ink::TextFaint, a));
        }
        if let Some(notice) = &self.model.notice {
            column = column.child(label(notice, TypeRole::Meta, Ink::Expired, a));
        }
        if matches!(self.filter, Filter::Jobs | Filter::Morning(_)) {
            column = self.job_warnings(column, a);
        }
        column
    }

    pub(super) fn empty(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let add_block = self.model.add_block();
        let add = button(
            "add-first-machine",
            t::browser_add(),
            ButtonKind::Primary,
            if add_block.is_none() {
                PartState::Rest
            } else {
                PartState::Disabled
            },
            a,
        );
        let add = match add_block {
            Some(why) => gate::tip_text(add, SharedString::from(why), a),
            None => add.on_click(cx.listener(|this, _, window, cx| {
                this.open_sheet(Sheet::Add(Box::new(AddForm::new())), window, cx)
            })),
        };
        div()
            .max_w(px(560.0))
            .py(px(12.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(label(
                t::browser_empty_title(),
                TypeRole::Title,
                Ink::Text,
                a,
            ))
            .child(label(
                t::browser_empty_body(),
                TypeRole::Body,
                Ink::TextMuted,
                a,
            ))
            .child(label(
                &self.model.registry_path(),
                TypeRole::Mono,
                Ink::TextFaint,
                a,
            ))
            .child(div().flex().child(add))
    }
}
