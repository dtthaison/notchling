use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use gpui::{div, prelude::*, px, Context, Div, Entity, SharedString, Subscription, Window};
use notchling_engine::machines::node_updates::UpdateRow;
use notchling_engine::machines::update_run::{plan_digest, Run};
use notchling_engine::vault::entry::VaultEntry;
use notchling_kit::labels::Corner;
use notchling_kit::metric::SPACE;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button, card, editor_field, hsla, icon, label, KitPart, TextEditor, TextEditorEvent,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};

use super::add_sheet::AddPassword;
use super::machine_cache::MachineCache;
use super::updates::{
    banner, commands, idle_lines, lines, progress_lines, run_label, selected, Kind, ProgressKind,
};
use super::updates_admin::{
    apply, blocked, prepare, preview_plan, source, Ask, Need, Source, VaultSaver, VaultState,
};
use super::updates_state::{Offered, UpdateSession};
use super::view::ClusterSheetView;
use crate::machines::sheets_view::checkbox;
use crate::machines::view::mono_lines;
use crate::sheets::header::{card_title, close_button};
use crate::vault::pick::VaultPick;
use crate::vault::pick_view::{pick_list, PickEvent};

const SHEET_WIDTH: f32 = 560.0;
const SHEET_MAX_HEIGHT: f32 = super::HEIGHT - 60.0;

pub(super) struct UpdateUi {
    session: Arc<UpdateSession>,
    pub(super) open: bool,
    anyway: BTreeSet<String>,
    deselected: BTreeSet<String>,
    offered: Offered,
    digest: Option<String>,
    commands: bool,
    passwords: BTreeMap<String, AddPassword>,
    editors: BTreeMap<String, (Entity<TextEditor>, Subscription)>,
    vault: VaultPick,
    picking: Option<String>,
    entries: VaultState,
    needs: Vec<Need>,
    notice: Option<String>,
    pub(super) cache: MachineCache,
    requested: Option<Vec<String>>,
    plan_epoch: u64,
    planning: bool,
    show_run: bool,
}

impl UpdateUi {
    pub(super) fn vault_loaded(&mut self, result: Result<Vec<VaultEntry>, String>) {
        self.entries = VaultState::from_result(&result);
        self.vault.loaded(result);
    }

    pub(super) fn vault_reread(&mut self) {
        self.vault.reread();
    }

    pub(super) fn new(session: Arc<UpdateSession>) -> UpdateUi {
        UpdateUi {
            session,
            open: false,
            anyway: BTreeSet::new(),
            deselected: BTreeSet::new(),
            offered: Offered::default(),
            digest: None,
            commands: false,
            passwords: BTreeMap::new(),
            editors: BTreeMap::new(),
            vault: VaultPick::default(),
            picking: None,
            entries: VaultState::Reading,
            needs: Vec::new(),
            notice: None,
            cache: MachineCache::default(),
            requested: None,
            plan_epoch: 0,
            planning: false,
            show_run: false,
        }
    }

    fn reset_plan(&mut self) {
        self.plan_epoch += 1;
        self.requested = None;
        self.planning = false;
        self.offered = Offered::default();
        self.digest = None;
        self.needs.clear();
    }

    fn active_run(&self) -> Option<Run> {
        self.session.run().filter(Run::running)
    }

    fn sources(&self) -> Vec<(Need, Source)> {
        self.needs
            .iter()
            .map(|need| (need.clone(), source(need, &self.entries)))
            .collect()
    }

    fn typed(&self, machine: &str) -> bool {
        self.passwords
            .get(machine)
            .is_some_and(|password| !password.is_empty())
    }

    fn forget_passwords(&mut self) {
        self.passwords.clear();
        self.editors.clear();
        self.picking = None;
        self.vault.close();
    }
}

impl ClusterSheetView {
    pub(super) fn update_banner_row(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        if self.update.active_run().is_some() {
            return None;
        }
        let (build, rows) = &self.update.cache.offer;
        if self.update.session.hides(build.as_deref()) && !self.update.open {
            return None;
        }
        let shown = banner(rows)?;
        let open = button(
            "cluster-update-open",
            &shown.button,
            ButtonKind::Secondary,
            PartState::Rest,
            a,
        )
        .on_click(cx.listener(|this, _, _, cx| this.open_update(cx)));
        let later = button(
            "cluster-update-not-now",
            t::cluster::update_not_now(),
            ButtonKind::Ghost,
            PartState::Rest,
            a,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.update
                .session
                .hide(this.update.cache.offer.0.as_deref());
            cx.notify();
        }));
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(SPACE[1]))
                .child(icon(
                    Icon::Info,
                    TypeRole::Meta.spec().size,
                    Ink::AccentText,
                    a,
                ))
                .child(div().flex_1().min_w(px(0.0)).child(label(
                    &shown.text,
                    TypeRole::Meta,
                    Ink::AccentText,
                    a,
                )))
                .child(open)
                .child(later)
                .part("Update Machines", a, cx),
        )
    }

    fn progress_rows(&self, run: &Run, a: Appearance) -> Vec<Div> {
        progress_lines(run)
            .into_iter()
            .map(|row| {
                let ink = match row.kind {
                    ProgressKind::Waiting => Ink::TextMuted,
                    ProgressKind::Updating => Ink::Working,
                    ProgressKind::Done => Ink::Done,
                    ProgressKind::Failed => Ink::Needs,
                };
                div()
                    .flex()
                    .items_start()
                    .gap(px(SPACE[1]))
                    .child(label(&row.machine, TypeRole::Label, Ink::Text, a))
                    .child(div().flex_1().min_w(px(0.0)).child(label(
                        &row.text,
                        TypeRole::Meta,
                        ink,
                        a,
                    )))
            })
            .collect()
    }

    pub(super) fn update_progress(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        let run = self.update.session.run()?;
        let action = if run.running() {
            button(
                "cluster-update-progress",
                t::cluster::update_progress_open(),
                ButtonKind::Secondary,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(|this, _, _, cx| this.open_update(cx)))
        } else {
            let id = run.id.clone();
            close_button("cluster-update-dismiss", a, cx, move |this, _, cx| {
                this.update.session.dismiss_run(&id);
                cx.notify();
            })
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(SPACE[1]))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SPACE[1]))
                        .child(div().flex_1().child(label(
                            t::cluster::update_title(),
                            TypeRole::Label,
                            Ink::Text,
                            a,
                        )))
                        .child(action),
                )
                .children(self.progress_rows(&run, a)),
        )
    }

    pub(super) fn preview_update(&mut self, cx: &mut Context<Self>) {
        self.update.open = true;
        let mut items = vec!["github", "npm", "registry"];
        let state = super::add::renders::update_state();
        if matches!(state.as_str(), "linked" | "two" | "running") {
            items.push("m1-admin");
        }
        self.update.entries = VaultState::Items(items.into_iter().map(str::to_owned).collect());
        if state.is_empty() || state == "nolink" {
            self.update
                .passwords
                .entry("m1".to_owned())
                .or_default()
                .field()
                .push_str("hunter22");
        }
        let names = selected(
            &self.update.cache.offer.1,
            &self.update.anyway,
            &self.update.deselected,
        );
        if let Some(parts) = self.feed.add_source().parts() {
            (self.update.offered, self.update.needs, self.update.digest) =
                preview_plan(&parts, names.clone());
            self.update.requested = Some(names.clone());
        }
        if state == "running" {
            self.update.session.begin(Run::new("preview".into(), names));
            self.update.show_run = true;
        }
        cx.notify();
    }

    pub(super) fn open_update(&mut self, cx: &mut Context<Self>) {
        if self.update.open {
            return;
        }
        self.update.open = true;
        self.update.show_run = self.update.active_run().is_some();
        self.update.anyway.clear();
        self.update.deselected.clear();
        self.update.commands = false;
        self.update.forget_passwords();
        self.update.notice = None;
        self.update.entries = VaultState::Reading;
        self.update.reset_plan();
        if !self.update.show_run {
            self.read_vault_entries(cx);
            self.sync_plan(cx);
        }
        cx.notify();
    }

    pub(super) fn sync_plan(&mut self, cx: &mut Context<Self>) {
        if !self.update.open || self.update.show_run || self.update.active_run().is_some() {
            return;
        }
        let names = selected(
            &self.update.cache.offer.1,
            &self.update.anyway,
            &self.update.deselected,
        );
        if self.update.requested.as_ref() == Some(&names) {
            return;
        }
        self.update.reset_plan();
        self.update.requested = Some(names.clone());
        if names.is_empty() {
            return;
        }
        self.update.planning = true;
        let epoch = self.update.plan_epoch;
        let source = self.feed.add_source();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let parts = source.parts()?;
                    Some(preview_plan(&parts, names))
                })
                .await;
            this.update(cx, |view, cx| {
                if view.update.plan_epoch == epoch {
                    view.update.planning = false;
                    if let Some(result) = result {
                        (view.update.offered, view.update.needs, view.update.digest) = result;
                    }
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn close_update(&mut self, cx: &mut Context<Self>) {
        self.update.reset_plan();
        self.update.forget_passwords();
        self.update.notice = None;
        self.update.open = false;
        self.update.show_run = false;
        cx.notify();
    }

    fn update_anyway(&mut self, machine: &str, cx: &mut Context<Self>) {
        if self.update.active_run().is_some() {
            return;
        }
        self.update.anyway.insert(machine.to_owned());
        self.update.deselected.remove(machine);
        self.sync_plan(cx);
        cx.notify();
    }

    fn update_toggle(&mut self, machine: &str, cx: &mut Context<Self>) {
        if self.update.active_run().is_some() {
            return;
        }
        if !self.update.deselected.remove(machine) {
            self.update.deselected.insert(machine.to_owned());
        }
        self.sync_plan(cx);
        cx.notify();
    }

    fn update_blocked(&self) -> Option<super::updates_admin::Blocked> {
        blocked(
            &self.update.sources(),
            &|machine| self.update.typed(machine),
            &self.update.entries,
        )
    }

    fn start_update(&mut self, cx: &mut Context<Self>) {
        let (Some(plan), Some(expected)) = (
            self.update.offered.shown().cloned(),
            self.update.digest.clone(),
        ) else {
            return;
        };
        if self.update_blocked().is_some() || !self.feed.is_live() {
            return;
        }
        let names = self.update.offered.names();
        let session = self.update.session.clone();
        if !session.begin(Run::new(String::new(), names.clone())) {
            return;
        }
        let sources = self.update.sources();
        let mut typed = BTreeMap::new();
        for (need, source) in &sources {
            if matches!(source, Source::Ask(_)) {
                if let Some(secret) = self
                    .update
                    .passwords
                    .get_mut(&need.machine)
                    .and_then(AddPassword::take)
                {
                    typed.insert(need.machine.clone(), secret);
                }
            }
        }
        let prepared = prepare(&sources, typed);
        self.note = None;
        self.close_update(cx);
        let feed = self.feed.clone();
        let vault = self.access.local.clone();
        let switches = self.access.switches.switches();
        cx.spawn(async move |this, cx| {
            let error = cx
                .background_executor()
                .spawn(async move {
                    let result = (|| {
                        let saver = VaultSaver {
                            vault: &vault,
                            switches: &switches,
                        };
                        let prepared = feed
                            .add_source()
                            .parts()
                            .ok_or_else(|| t::cluster::update_interrupted().to_owned())
                            .and_then(|parts| {
                                if plan_digest(&plan, &parts.registry.all()) != expected {
                                    return Err(t::cluster::update_changed().to_owned());
                                }
                                apply(prepared, &*parts.engine, &saver)
                            });
                        let mut args = json!({"machines": names, "digest": expected});
                        match prepared {
                            Ok(typed) => {
                                args["passwords"] = Value::Object(
                                    typed
                                        .iter()
                                        .map(|(machine, secret)| {
                                            (machine.clone(), json!(secret.expose()))
                                        })
                                        .collect(),
                                );
                            }
                            Err(why) => args["preparationError"] = json!(why),
                        }
                        let reply = feed.send(&super::wire::Request {
                            op: ops::MACHINES_UPDATE,
                            args,
                        })?;
                        serde_json::from_value::<Run>(reply["run"].clone())
                            .map_err(|_| t::cluster::update_interrupted().to_owned())
                    })();
                    match result {
                        Ok(run) => {
                            session.submitted(Some(run));
                            None
                        }
                        Err(error) => {
                            session.submitted(None);
                            Some(error)
                        }
                    }
                })
                .await;
            this.update(cx, |view, cx| {
                view.note = error.map(|error| (error, true));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn update_pick(&mut self, machine: &str, cx: &mut Context<Self>) {
        let same = self.update.picking.as_deref() == Some(machine);
        if same && self.update.vault.is_open() {
            self.update.vault.close();
            self.update.picking = None;
        } else {
            self.update.picking = Some(machine.to_owned());
            if self.update.vault.is_open() {
                self.update.vault.reread();
            } else {
                self.update.vault.toggle();
            }
            self.read_vault_entries(cx);
        }
        cx.notify();
    }

    pub(super) fn update_vault_event(
        &mut self,
        event: PickEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PickEvent::Choose(id) => {
                let Some(machine) = self.update.picking.clone() else {
                    return;
                };
                let source = self.feed.add_source();
                let epoch = self.update.plan_epoch;
                cx.spawn(async move |this, cx| {
                    let result = cx
                        .background_executor()
                        .spawn({
                            let machine = machine.clone();
                            async move {
                                let parts = source
                                    .parts()
                                    .ok_or_else(|| t::cluster::update_interrupted().to_owned())?;
                                parts.engine.set_admin_secret(&machine, Some(&id))
                            }
                        })
                        .await;
                    this.update(cx, |view, cx| {
                        if view.update.plan_epoch != epoch {
                            return;
                        }
                        match result {
                            Ok(()) => {
                                view.update.notice = None;
                                view.update.passwords.remove(&machine);
                                view.update.editors.remove(&machine);
                                view.update.picking = None;
                                view.update.vault.close();
                                view.update.requested = None;
                                view.sync_plan(cx);
                            }
                            Err(why) => {
                                view.update.notice = Some(t::cluster::update_save_failed(&why))
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
            PickEvent::Toggle | PickEvent::Clear | PickEvent::New => {
                self.update.picking = None;
                self.update.vault.close();
            }
        }
        cx.notify();
    }

    fn update_typed(
        &mut self,
        machine: &str,
        editor: &Entity<TextEditor>,
        event: &TextEditorEvent,
        cx: &mut Context<Self>,
    ) {
        let text = editor.read(cx).text().to_owned();
        let field = self
            .update
            .passwords
            .entry(machine.to_owned())
            .or_default()
            .field();
        field.clear();
        field.push_str(&text);
        if matches!(event, TextEditorEvent::Submit) {
            self.start_update(cx);
        }
        cx.notify();
    }

    pub(super) fn update_overlay(
        &mut self,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !self.update.open {
            return None;
        }
        let rows = self.update.cache.offer.1.clone();
        let model = self.feed.snapshot();
        let run = if self.update.show_run {
            self.update.session.run()
        } else {
            self.update.active_run()
        };
        let idle = self.update.show_run || run.is_some();
        let names = selected(&rows, &self.update.anyway, &self.update.deselected);
        let sources = self.update.sources();
        let mut shown = lines(&rows, &self.update.anyway);
        shown.extend(idle_lines(&model, &rows));
        self.update
            .editors
            .retain(|machine, _| self.update.needs.iter().any(|n| &n.machine == machine));
        for need in &self.update.needs {
            if !self.update.editors.contains_key(&need.machine) {
                let editor = cx.new(|cx| {
                    TextEditor::new(t::cluster::update_password_placeholder(), 1, cx)
                        .single_line()
                        .masked()
                });
                let typed = self
                    .update
                    .passwords
                    .get_mut(&need.machine)
                    .map(|password| password.field().clone())
                    .unwrap_or_default();
                editor.update(cx, |editor, cx| editor.set_text(&typed, cx));
                let machine = need.machine.clone();
                let events = cx.subscribe(&editor, move |this, editor, event, cx| {
                    this.update_typed(&machine, &editor, event, cx)
                });
                self.update
                    .editors
                    .insert(need.machine.clone(), (editor, events));
            }
        }
        let mut body = div().flex().flex_col().gap(px(SPACE[1])).child(label(
            t::cluster::update_intro(),
            TypeRole::Body,
            Ink::TextMuted,
            a,
        ));
        if idle {
            if let Some(run) = &run {
                body = div()
                    .flex()
                    .flex_col()
                    .gap(px(SPACE[1]))
                    .children(self.progress_rows(run, a));
            }
        } else {
            for line in &shown {
                body = body.child(self.update_card(line, &names, &sources, window, a, cx));
            }
            if let Some(plan) = self.update.offered.shown() {
                let open = self.update.commands;
                body = body.child(
                    div().flex().child(
                        button(
                            "update-commands",
                            if open {
                                t::cluster::add_hide_commands()
                            } else {
                                t::cluster::add_show_commands()
                            },
                            ButtonKind::Ghost,
                            PartState::Rest,
                            a,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.update.commands = !this.update.commands;
                            cx.notify();
                        })),
                    ),
                );
                if open {
                    let text = commands(plan)
                        .into_iter()
                        .map(|(title, shown)| format!("{title}\n{shown}"))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    body = body.child(mono_lines("update-commands-text", &text, 220.0, a));
                }
            }
            if let Some(notice) = &self.update.notice {
                body = body.child(label(notice, TypeRole::Meta, Ink::Needs, a));
            }
        }
        let footer = self.update_footer(&rows, idle, a, cx);
        let close = close_button("update-close", a, cx, |this: &mut Self, _, cx| {
            this.close_update(cx)
        });
        Some(
            div()
                .absolute()
                .size_full()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(hsla(Ink::Shadow.color(a)))
                .child(
                    card(a)
                        .w(px(SHEET_WIDTH))
                        .max_h(px(SHEET_MAX_HEIGHT))
                        .p(px(SPACE[3]))
                        .flex()
                        .flex_col()
                        .gap(px(SPACE[1]))
                        .child(card_title(
                            label(t::cluster::update_title(), TypeRole::Heading, Ink::Text, a),
                            close,
                        ))
                        .child(
                            div()
                                .id("update-body")
                                .flex_1()
                                .min_h(px(0.0))
                                .overflow_y_scroll()
                                .child(body),
                        )
                        .child(footer)
                        .part_at("Update Machines Sheet", Corner::TopTrailing, a, cx),
                ),
        )
    }

    fn update_footer(
        &mut self,
        rows: &[UpdateRow],
        idle: bool,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let names = self.update.offered.names();
        let planned = self.update.offered.shown().is_some();
        let blocked = self.update_blocked();
        let reason = if idle {
            None
        } else if self.update.planning {
            Some(t::cluster::update_plan_reading().to_owned())
        } else if let Some(error) = self.update.offered.error() {
            Some(error.to_owned())
        } else if names.is_empty() {
            let any_runnable = !selected(rows, &self.update.anyway, &BTreeSet::new()).is_empty();
            Some(if any_runnable {
                t::cluster::update_pick_one().to_owned()
            } else {
                t::cluster::update_nothing().to_owned()
            })
        } else {
            blocked.as_ref().and_then(|b| b.reason())
        };
        let mut footer = div()
            .pt(px(SPACE[1]))
            .flex()
            .items_center()
            .gap(px(SPACE[1]))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .children(reason.map(|why| label(&why, TypeRole::Meta, Ink::TextMuted, a))),
            );
        if !idle && !names.is_empty() && planned {
            let can_run = blocked.is_none();
            footer = footer.child(
                button(
                    "update-run",
                    &run_label(&names),
                    ButtonKind::Primary,
                    if can_run {
                        PartState::Rest
                    } else {
                        PartState::Disabled
                    },
                    a,
                )
                .when(can_run, |b| {
                    b.on_click(cx.listener(|this, _, _, cx| this.start_update(cx)))
                }),
            );
        }
        footer
    }

    #[allow(clippy::too_many_arguments)]
    fn update_card(
        &self,
        line: &super::updates::Line,
        names: &[String],
        sources: &[(Need, Source)],
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let selectable = matches!(line.kind, Kind::Ready | Kind::Chosen);
        let on = names.contains(&line.machine);
        let ink = match line.kind {
            Kind::Ready => Ink::Done,
            Kind::Chosen => Ink::AccentText,
            Kind::Busy => Ink::Needs,
            Kind::Skipped | Kind::Idle => Ink::TextFaint,
        };
        let name_ink = if matches!(line.kind, Kind::Skipped | Kind::Idle) {
            Ink::TextMuted
        } else {
            Ink::Text
        };
        let title: Div = if selectable {
            let machine = line.machine.clone();
            div().child(checkbox(
                SharedString::from(format!("update-select-{}", line.machine)),
                &line.machine,
                on,
                a,
                cx,
                move |this: &mut Self, cx| this.update_toggle(&machine, cx),
            ))
        } else {
            div().child(label(&line.machine, TypeRole::Body, name_ink, a))
        };
        let mut head = div().flex().items_center().gap(px(SPACE[1])).child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(title)
                .child(label(&line.text, TypeRole::Meta, ink, a)),
        );
        if line.offers_anyway() {
            let name = line.machine.clone();
            head = head.child(
                button(
                    SharedString::from(format!("update-anyway-{}", line.machine)),
                    t::cluster::update_anyway(),
                    ButtonKind::Secondary,
                    PartState::Rest,
                    a,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.update_anyway(&name, cx))),
            );
        }
        let mut card_body = div().flex().flex_col().gap(px(SPACE[1])).child(head);
        if on {
            if let Some((need, source)) = sources.iter().find(|(n, _)| n.machine == line.machine) {
                card_body = card_body.child(self.update_admin(need, source, window, a, cx));
            }
        }
        card(a).p(px(SPACE[1])).child(card_body)
    }

    fn update_admin(
        &self,
        need: &Need,
        source: &Source,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let machine = need.machine.clone();
        let mut block = div().flex().flex_col().gap(px(SPACE[0]));
        let picker = |label_key: &str, text: &str, kind: ButtonKind, cx: &mut Context<Self>| {
            let machine = machine.clone();
            button(
                SharedString::from(format!("{label_key}-{machine}")),
                text,
                kind,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.update_pick(&machine, cx)))
        };
        match source {
            Source::Linked(item) => {
                block = block.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SPACE[1]))
                        .child(icon(Icon::Check, TypeRole::Meta.spec().size, Ink::Done, a))
                        .child(div().flex_1().min_w(px(0.0)).child(label(
                            &t::cluster::update_saved_in(item),
                            TypeRole::Body,
                            Ink::Text,
                            a,
                        )))
                        .child(picker(
                            "update-change",
                            t::cluster::update_change(),
                            ButtonKind::Ghost,
                            cx,
                        )),
                );
            }
            Source::Ask(ask) => {
                block = block.child(self.update_password(need, ask, window, a, cx));
                if self.update.entries != VaultState::Unavailable {
                    block = block.child(div().flex().child(picker(
                        "update-choose",
                        t::cluster::update_choose(),
                        ButtonKind::Secondary,
                        cx,
                    )));
                }
            }
        }
        if self.update.picking.as_deref() == Some(need.machine.as_str())
            && self.update.vault.is_open()
        {
            block = block.child(pick_list(
                "update",
                &self.update.vault,
                need.link.as_deref(),
                false,
                a,
                cx,
                ClusterSheetView::update_vault_event,
            ));
        }
        block
    }

    fn update_password(
        &self,
        need: &Need,
        ask: &Ask,
        window: &Window,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut prompt = div().flex().flex_col().gap(px(SPACE[0]));
        prompt = prompt.child(label(
            &t::cluster::update_password_for(&need.machine),
            TypeRole::Body,
            Ink::Text,
            a,
        ));
        if let Some(gone) = &ask.gone {
            prompt = prompt.child(label(
                &t::cluster::update_link_gone(gone),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        if let Some((editor, _)) = self.update.editors.get(&need.machine) {
            let focused = editor.read(cx).is_focused(window);
            prompt = prompt.child(
                div()
                    .id(SharedString::from(format!(
                        "update-password-{}",
                        need.machine
                    )))
                    .w_full()
                    .child(editor_field(editor, focused, a)),
            );
        }
        let (note, ink) = match &ask.saves_as {
            Some(item) => (t::cluster::update_will_save(item), Ink::TextMuted),
            None => (t::cluster::update_vault_off().to_owned(), Ink::Needs),
        };
        prompt.child(label(&note, TypeRole::Meta, ink, a))
    }
}
