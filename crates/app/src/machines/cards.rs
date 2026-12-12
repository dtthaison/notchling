use std::rc::Rc;

use super::browse_view::button;
use gpui::{deferred, div, prelude::*, px, relative, App, Context, Deferred, Div, SharedString};
use notchling_engine::machines::forms::abilities_line;
use notchling_engine::machines::names::short_host;
use notchling_engine::machines::registry::{AdminAccess, Machine};
use notchling_engine::machines::step::{CheckResult, SetupStep, StepFix, StepId};
use notchling_engine::machines::steps_repo::offers_replace;
use notchling_engine::versions::{Mark, Tool};
use notchling_kit::metric::RADIUS_SM;
use notchling_kit::metric::{MENU_GAP, SPACE};
use notchling_kit::part::{button_focus_look, ButtonKind, PartState};
use notchling_kit::ui::{icon, icon_button, label, menu_panel, BrowseSheet, KitPart, KitStyled};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale::{cluster, machine as t};

use super::checked::checked_line;
use super::data::now_secs;
use super::marks::Marks;
use super::pieces::{LogTail, Tone};
use super::versions_model::{
    place_rows, remove_note, replace_label, replace_tip, PlaceFlag, VersionRow,
};
use super::view::{
    busy_line, marked, mono_box, state_icon, state_mark, text_line, Confirming, MachinesView,
};
use crate::accounts::view_rows::Handler;
use crate::mac::gate;

fn ink_of(tone: Tone) -> Ink {
    match tone {
        Tone::Good => Ink::Done,
        Tone::Warn => Ink::Needs,
        Tone::Bad => Ink::Expired,
        Tone::Neutral => Ink::TextFaint,
    }
}

fn state(busy: bool) -> PartState {
    if busy {
        PartState::Disabled
    } else {
        PartState::Rest
    }
}

fn acting_state(busy: bool, off: Option<&str>) -> PartState {
    state(busy || off.is_some())
}

fn off_tip(
    element: gpui::Stateful<Div>,
    off: Option<&'static str>,
    a: Appearance,
) -> gpui::Stateful<Div> {
    match off {
        Some(why) => gate::tip_text(element, SharedString::from(why), a),
        None => element,
    }
}

impl MachinesView {
    pub(super) fn machine_card(
        &self,
        machine: &Machine,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let shown = self.model.engine().overlaid(machine);
        let busy = self.model.engine().running(&machine.name).is_some();
        let mut overview = div().flex().flex_col().gap(px(12.0));
        if shown.sd_worker().is_some() {
            overview = overview.child(self.chip_line(machine, a));
        }
        overview = overview.child(label(
            &abilities_line(shown.abilities.as_ref(), shown.os),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ));
        if let Some(line) = checked_line(shown.abilities.as_ref(), now_secs()) {
            overview = overview.child(label(&line, TypeRole::Meta, Ink::TextFaint, a));
        }
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(SPACE[3]))
            .child(self.card_header(machine, busy, a, cx))
            .child(BrowseSheet::section(t::browser_overview(), overview, a));
        if let Some(marks) = self.marks_line(machine, a) {
            body = body.child(BrowseSheet::section(t::browser_capabilities(), marks, a));
        }
        let results = self.model.engine().results(&machine.name);
        let mut steps = div().flex().flex_col().gap(px(SPACE[2]));
        let mut tools = div().flex().flex_col().gap(px(SPACE[2]));
        let mut have_tools = false;
        for step in self.model.engine().steps(machine) {
            let row = self.step_row(machine, &step, results.get(&step.id), busy, a, cx);
            if step.id == StepId::TOOL_VERSIONS || step.id.self_update_tool().is_some() {
                have_tools = true;
                tools = tools.child(row);
            } else {
                steps = steps.child(row);
            }
        }
        if have_tools {
            body = body.child(BrowseSheet::section(t::browser_tools(), tools, a));
        }
        body = body
            .child(BrowseSheet::section(
                cluster::section_cluster(),
                self.node_row(machine, busy, a, cx),
                a,
            ))
            .child(BrowseSheet::section(
                t::browser_administration(),
                self.administration(machine, a, cx),
                a,
            ));
        body = body.child(BrowseSheet::section(t::browser_setup(), steps, a));
        let rows = self.model.secret_rows(&shown);
        if !rows.is_empty() {
            body = body.child(BrowseSheet::section(
                t::browser_secrets(),
                self.secrets(machine, rows, busy, a, cx),
                a,
            ));
        }
        let mut activity = div().flex().flex_col().gap(px(SPACE[1]));
        if let Some(id) = self.model.engine().running(&machine.name) {
            let title = self
                .model
                .engine()
                .steps(machine)
                .into_iter()
                .find(|s| s.id == id)
                .map_or(id.raw().to_owned(), |s| s.title);
            activity = activity.child(busy_line(
                SharedString::from(format!("running-{}", machine.name)),
                &t::browser_running_step(&title),
                TypeRole::Label,
                Ink::TextMuted,
                a,
            ));
        }
        if let Some(line) = self.model.outcomes.get(&machine.name).filter(|_| !busy) {
            let (mark, ink) = if line.ok {
                (Icon::Done, Ink::Done)
            } else if line.guidance {
                (Icon::Info, Ink::AccentText)
            } else {
                (Icon::Fail, Ink::Expired)
            };
            activity = activity.child(marked(mark, &line.text, TypeRole::Label, ink, a));
        }
        let log = self.log(machine, a, cx);
        if log.is_some() || busy || self.model.outcomes.contains_key(&machine.name) {
            body = body.child(BrowseSheet::section(
                t::browser_activity(),
                activity.children(log),
                a,
            ));
        }
        body
    }

    fn administration(&self, machine: &Machine, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut choices = div()
            .debug_selector(|| "admin-mode".into())
            .flex()
            .flex_wrap()
            .p(px(2.))
            .gap(px(2.))
            .rounded(px(RADIUS_SM))
            .fill(Ink::Raised, a);
        for (key, title, access) in [
            (
                "sudo",
                t::browser_admin_sudo(&machine.user),
                AdminAccess::Sudo,
            ),
            (
                "root-ssh",
                t::browser_admin_root().to_owned(),
                AdminAccess::RootSsh,
            ),
        ] {
            let name = machine.name.clone();
            let kind = if machine.admin() == access {
                ButtonKind::Secondary
            } else {
                ButtonKind::Ghost
            };
            choices = choices.child(
                button(
                    SharedString::from(format!("admin-{name}-{key}")),
                    &title,
                    kind,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.model.set_admin(&name, access);
                    cx.notify();
                })),
            );
        }
        let mut body = div().flex().flex_col().gap(px(SPACE[1])).child(choices);
        if machine.admin() == AdminAccess::RootSsh {
            body = body.child(marked(
                Icon::Warning,
                &t::browser_admin_root_warning(short_host(&machine.host)),
                TypeRole::Label,
                Ink::AccentText,
                a,
            ));
        }
        body
    }

    fn card_header(
        &self,
        machine: &Machine,
        busy: bool,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let name = machine.name.clone();
        let (for_check, for_all) = (name.clone(), name.clone());
        let off = self.model.off_reason();
        let live = !busy && off.is_none();
        let check = button(
            SharedString::from(format!("check-{}", machine.name)),
            t::browser_check(),
            ButtonKind::Secondary,
            acting_state(busy, off),
            a,
        )
        .when(live, |b| {
            b.on_click(cx.listener(move |this, _, _, cx| this.check(&for_check, cx)))
        });
        let check = off_tip(check, off, a);
        let all = button(
            SharedString::from(format!("set-up-all-{}", machine.name)),
            t::browser_set_up_all(),
            ButtonKind::Primary,
            acting_state(busy, off),
            a,
        )
        .when(live, |b| {
            b.on_click(cx.listener(move |this, _, window, cx| {
                this.model.request_set_up_all(&for_all);
                window.focus(&this.focus);
                cx.notify();
            }))
        });
        let all = match &self.shown_focus {
            Some(shown) => all.track_focus(shown),
            None => all,
        };
        let all = off_tip(all, off, a);
        let more = gate::tip_text(
            icon_button(
                "machine-more",
                Icon::More,
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
            .tab_index(0)
            .focus(move |s| {
                s.look(&button_focus_look(ButtonKind::Ghost, a))
                    .focus_ring(a)
            })
            .debug_selector(|| "machine-more".into()),
            t::browser_more().into(),
            a,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            if this.more.as_deref() == Some(name.as_str()) {
                this.more = None;
                window.focus(&this.focus);
            } else {
                this.more = Some(name.clone());
                window.focus(&this.more_focus);
            }
            cx.notify();
        }));
        let more = div()
            .relative()
            .flex_shrink_0()
            .child(more)
            .children(self.more_menu(&machine.name, a, cx));
        div()
            .flex()
            .flex_col()
            .gap(px(SPACE[1]))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACE[1]))
                    .child(
                        label(&machine.name, TypeRole::Title, Ink::Text, a)
                            .elide()
                            .min_w(px(0.))
                            .flex_1(),
                    )
                    .child(more),
            )
            .child(
                label(
                    &format!("{}@{}", machine.user, short_host(&machine.host)),
                    TypeRole::Meta,
                    Ink::TextMuted,
                    a,
                )
                .elide(),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(SPACE[1]))
                    .child(check)
                    .child(all),
            )
    }

    pub(super) fn more_open(&self) -> bool {
        self.more.is_some()
            && self.model.sheet().is_none()
            && self.confirming.is_none()
            && self.model.diff.is_none()
            && !self.add_to_open()
    }

    fn more_menu(&self, name: &str, a: Appearance, cx: &mut Context<Self>) -> Option<Deferred> {
        if self.more.as_deref() != Some(name) {
            return None;
        }
        let name = name.to_owned();
        let remove = button(
            SharedString::from(format!("remove-{name}")),
            t::browser_remove(),
            ButtonKind::Ghost,
            PartState::Rest,
            a,
        )
        .track_focus(&self.more_focus)
        .on_click(cx.listener(move |this, _, window, cx| {
            this.more = None;
            this.confirming = Some(Confirming::Remove(name.clone()));
            window.focus(&this.focus);
            cx.notify();
        }));
        Some(
            deferred(
                div()
                    .absolute()
                    .top(relative(1.0))
                    .right(px(0.0))
                    .pt(px(MENU_GAP))
                    .child(
                        div()
                            .id("machine-more-click-away")
                            .absolute()
                            .top(px(-4000.0))
                            .left(px(-4000.0))
                            .size(px(8000.0))
                            .occlude()
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.more = None;
                                    window.focus(&this.focus);
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        menu_panel(a)
                            .debug_selector(|| "machine-more-menu".into())
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .child(remove),
                    ),
            )
            .with_priority(1),
        )
    }

    fn marks_line(&self, machine: &Machine, a: Appearance) -> Option<Div> {
        let lines = self.model.marks().lines(&machine.name);
        if lines.is_empty() {
            return None;
        }
        let mut row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.0))
            .child(label(Marks::heading(), TypeRole::Label, Ink::TextMuted, a));
        for line in lines {
            row = row.child(label(
                &format!("· {line}"),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        Some(row)
    }

    fn chip_line(&self, machine: &Machine, a: Appearance) -> Div {
        let chip = self.model.chip(machine);
        let mut row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.0))
            .child(
                div()
                    .size(px(8.0))
                    .rounded_full()
                    .fill(ink_of(chip.tone), a),
            )
            .child(label(
                &chip.word,
                TypeRole::Label,
                if chip.tone == Tone::Bad {
                    Ink::Expired
                } else {
                    Ink::TextMuted
                },
                a,
            ));
        for detail in &chip.details {
            row = row.child(label(
                &format!("· {detail}"),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            ));
        }
        if let Some(error) = &chip.error {
            row = row.child(label(error, TypeRole::Meta, Ink::Expired, a).elide());
        }
        row
    }

    fn step_row(
        &self,
        machine: &Machine,
        step: &SetupStep,
        result: Option<&CheckResult>,
        busy: bool,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let (mark, ink) = state_mark(result.map(|r| &r.state));
        let text = result.map_or(t::browser_checking().to_owned(), |r| {
            r.state.text().to_owned()
        });
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(
                        state_icon(
                            SharedString::from(format!("check-{}-{}", machine.name, step.title)),
                            mark,
                            ink,
                            TypeRole::Body,
                            a,
                        )
                        .w(px(16.0))
                        .flex_shrink_0(),
                    )
                    .child(
                        label(&step.title, TypeRole::Body, Ink::Text, a)
                            .flex_1()
                            .min_w(px(0.)),
                    ),
            )
            .child(text_line(&text, TypeRole::Meta, Ink::TextMuted, a));
        let actions = self.step_action(machine, step, result, busy, a, cx);
        if !actions.is_empty() {
            column = column.child(div().flex().flex_wrap().gap(px(SPACE[0])).children(actions));
        }
        let versions = (step.id == StepId::TOOL_VERSIONS)
            .then(|| self.model.version_rows(&machine.name))
            .flatten();
        if let Some(rows) = versions {
            let drift = self.model.drift_lines(&machine.name);
            column = column.child(self.version_rows(rows, drift, a, cx));
        } else if let (Some(result), true) = (result, step.id.self_update_tool().is_some()) {
            for row in place_rows(result) {
                let (mark, ink) = match row.flag {
                    PlaceFlag::Off => (Icon::Check, Ink::Done),
                    PlaceFlag::On => (Icon::Close, Ink::Expired),
                    PlaceFlag::CantRead => (Icon::Warning, Ink::AccentText),
                };
                column = column.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(icon(mark, TypeRole::Meta.spec().size, ink, a))
                        .child(label(&row.name, TypeRole::Meta, Ink::Text, a))
                        .child(
                            label(&row.detail, TypeRole::Meta, Ink::TextMuted, a)
                                .flex_1()
                                .min_w(px(0.0))
                                .w_full(),
                        ),
                );
            }
        } else if let Some(result) = result {
            for row in &result.rows {
                column = column.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .child(icon(
                            if row.ok { Icon::Check } else { Icon::Close },
                            TypeRole::Meta.spec().size,
                            if row.ok { Ink::Done } else { Ink::Expired },
                            a,
                        ))
                        .child(label(&row.name, TypeRole::Meta, Ink::Text, a))
                        .child(
                            label(&row.detail, TypeRole::Meta, Ink::TextMuted, a)
                                .flex_1()
                                .min_w(px(0.0))
                                .w_full(),
                        ),
                );
            }
        }
        if self.how_to.get(&machine.name) == Some(&step.id) {
            if let StepFix::HowTo(how) = &step.fix {
                column = column.child(
                    div()
                        .ml(px(26.0))
                        .p(px(10.0))
                        .rounded(px(RADIUS_SM))
                        .fill(Ink::Sidebar, a)
                        .child(text_line(how, TypeRole::Meta, Ink::Text, a)),
                );
            }
        }
        column
    }

    fn version_rows(
        &self,
        rows: Vec<VersionRow>,
        drift: Vec<(Tool, String)>,
        a: Appearance,
        cx: &App,
    ) -> Div {
        let mut column = div().flex().flex_col().gap(px(4.0));
        for row in rows {
            let (mark, ink) = match row.mark {
                Mark::Same => (Icon::Check, Ink::Done),
                Mark::Behind | Mark::Ahead => (Icon::Warning, Ink::AccentText),
                Mark::Held | Mark::CantPin | Mark::NotInstalled | Mark::Unknown => {
                    (Icon::Close, Ink::TextMuted)
                }
            };
            column = column.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.0))
                    .child(icon(mark, TypeRole::Meta.spec().size, ink, a))
                    .child(label(row.tool.title(), TypeRole::Meta, Ink::Text, a).flex_shrink_0())
                    .child(
                        label(&row.text, TypeRole::Meta, Ink::TextMuted, a)
                            .min_w(px(0.0))
                            .w_full(),
                    )
                    .child(label(row.mark_text, TypeRole::Meta, ink, a)),
            );
            if let Some((_, line)) = drift.iter().find(|(tool, _)| *tool == row.tool) {
                column = column.child(div().child(label(line, TypeRole::Meta, Ink::AccentText, a)));
            }
        }
        column.part("Tool Versions", a, cx)
    }

    fn step_action(
        &self,
        machine: &Machine,
        step: &SetupStep,
        result: Option<&CheckResult>,
        busy: bool,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::Stateful<Div>> {
        let mut actions = Vec::new();
        let off = self.model.off_reason();
        let live = !busy && off.is_none();
        let failed = result.is_some_and(|r| r.state.is_fail());
        let (name, id) = (machine.name.clone(), step.id.clone());
        if step.replace.is_some() && offers_replace(result) {
            let (n, i) = (name.clone(), id.clone());
            let replace = button(
                SharedString::from(format!("replace-{}-{}", machine.name, step.id.raw())),
                replace_label(&step.id),
                ButtonKind::Ghost,
                acting_state(busy, off),
                a,
            )
            .when(live, |b| {
                b.on_click(cx.listener(move |this, _, window, cx| {
                    this.model.request_replace_key(&i, &n);
                    window.focus(&this.focus);
                    cx.notify();
                }))
            });
            actions.push(gate::tip_text(
                replace.debug_selector(|| "replace-key".into()),
                off.unwrap_or(replace_tip(&step.id)).into(),
                a,
            ));
        }
        match &step.fix {
            StepFix::Run(_) if failed => {
                let set_up = button(
                    SharedString::from(format!("set-up-{}-{}", machine.name, step.id.raw())),
                    t::browser_set_up(),
                    ButtonKind::Secondary,
                    acting_state(busy, off),
                    a,
                )
                .when(live, |b| {
                    b.on_click(cx.listener(move |this, _, window, cx| {
                        this.model.request_set_up(&id, &name);
                        window.focus(&this.focus);
                        cx.notify();
                    }))
                });
                actions.push(off_tip(set_up, off, a));
            }
            StepFix::HowTo(_) if failed => {
                let open = self.how_to.get(&machine.name) == Some(&step.id);
                let how = button(
                    SharedString::from(format!("how-to-{}-{}", machine.name, step.id.raw())),
                    if open {
                        t::browser_hide()
                    } else {
                        t::browser_how_to()
                    },
                    ButtonKind::Ghost,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.how_to.get(&name) == Some(&id) {
                        this.how_to.remove(&name);
                    } else {
                        this.how_to.insert(name.clone(), id.clone());
                    }
                    cx.notify();
                }));
                actions.push(how);
            }
            _ => {}
        }
        actions
    }

    fn secrets(
        &self,
        machine: &Machine,
        rows: Vec<super::pieces::SecretRow>,
        busy: bool,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut column = div().flex().flex_col().gap(px(SPACE[1]));
        for row in rows {
            let usage = row.usage.clone();
            let off = self.model.off_reason();
            let can_send = row.can_send && !busy && off.is_none();
            let send = button(
                SharedString::from(format!("send-{}-{}", machine.name, row.id())),
                t::browser_send_again(),
                ButtonKind::Ghost,
                state(!can_send),
                a,
            )
            .when(can_send, |b| {
                b.on_click(cx.listener(move |this, _, window, cx| {
                    this.model.request_send_again(&usage);
                    window.focus(&this.focus);
                    cx.notify();
                }))
            });
            let send = off_tip(send, off, a).debug_selector(|| "send-again".into());
            let name = row.usage.name.clone();
            let renew = button(
                SharedString::from(format!("renew-{}-{}", machine.name, row.id())),
                t::browser_renew(),
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.renew(&name, cx);
                cx.notify();
            }));
            column = column.child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(
                        label(&row.text, TypeRole::Meta, Ink::Text, a)
                            .w_full()
                            .min_w(px(0.0)),
                    )
                    .child(send)
                    .child(renew.debug_selector(|| "renew".into())),
            );
        }
        column
    }

    fn log(&self, machine: &Machine, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let lines = self.model.engine().log(&machine.name);
        if lines.is_empty() {
            return None;
        }
        let open = self.log_open.contains(&machine.name)
            || self.model.engine().running(&machine.name).is_some();
        let name = machine.name.clone();
        let toggle = div()
            .id(SharedString::from(format!("log-toggle-{}", machine.name)))
            .tab_index(0)
            .debug_selector(|| "log-toggle".into())
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .child(icon(
                if open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                TypeRole::Meta.spec().size,
                Ink::TextMuted,
                a,
            ))
            .child(label(
                &t::browser_log(lines.len()),
                TypeRole::Label,
                Ink::TextMuted,
                a,
            ))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.log_open.remove(&name) {
                    this.log_open.insert(name.clone());
                }
                cx.notify();
            }));
        let mut column = div().flex().flex_col().gap(px(6.0)).child(toggle);
        if open {
            let tail = LogTail::make(&lines);
            if let Some(note) = &tail.note {
                column = column.child(label(note, TypeRole::Meta, Ink::TextMuted, a));
            }
            column = column.child(mono_box(
                format!("log-{}", machine.name),
                &tail.shown.join("\n"),
                220.0,
                a,
            ));
        }
        Some(column)
    }

    pub(super) fn confirm_overlay(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        use crate::accounts::flows::Alert;
        use crate::accounts::view_rows::alert_overlay;
        let confirming = self.confirming.clone()?;
        let alert = match &confirming {
            Confirming::Remove(name) => Alert {
                title: t::browser_remove_title(name),
                message: remove_note(
                    &self
                        .model
                        .engine()
                        .self_update_undo_plan(name)
                        .into_iter()
                        .map(|(_, title, _)| title)
                        .collect::<Vec<_>>(),
                ),
                button: t::browser_remove_button().into(),
                destructive: true,
            },
            Confirming::Close(item) => Alert {
                title: t::browser_close_title(&t::browser_issue(
                    &item.repo,
                    &item.issue.to_string(),
                )),
                message: String::new(),
                button: t::browser_close_button().into(),
                destructive: true,
            },
            Confirming::Drop(item) => Alert {
                title: t::browser_drop_title(&t::browser_issue(
                    &item.repo,
                    &item.issue.to_string(),
                )),
                message: t::browser_drop_message().into(),
                button: t::browser_drop_button().into(),
                destructive: true,
            },
        };
        let on: Handler<Self, bool> = Rc::new(move |this, yes: bool, cx| {
            this.confirming = None;
            if yes {
                match &confirming {
                    Confirming::Remove(name) => this.model.remove(name),
                    Confirming::Close(item) => {
                        let item = item.clone();
                        let i = item.clone();
                        this.perform(
                            &item,
                            Some(t::browser_closed()),
                            move |acts| acts.close(&i),
                            cx,
                        );
                    }
                    Confirming::Drop(item) => {
                        let item = item.clone();
                        let i = item.clone();
                        this.perform(
                            &item,
                            Some(t::browser_dropped()),
                            move |acts| acts.drop_item(&i),
                            cx,
                        );
                    }
                }
            }
            cx.notify();
        });
        Some(alert_overlay(&alert, false, a, cx, on))
    }
}
