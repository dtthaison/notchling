use std::rc::Rc;

use gpui::{div, prelude::*, px, Context, Div, Entity, SharedString, Stateful};
use notchling_kit::metric::{RADIUS_SM, SPACE};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, hsla, icon_button, label, KitStyled, TextEditor};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;
use serde_json::Value;

use super::model::{
    show, Base, Health, Numbers, Preview, Saved, APPROVERS, BATCH, OSES, PHASES, SIZE_KEYS, T0,
    T0_NEW_ONLY, T2,
};
use super::view::{DeliveryView, NUMBER_KEYS};
use crate::accounts::view_rows::{segmented_full, Handler};

const OWN: &str = "own";

fn section(title: &str, a: Appearance) -> Div {
    card(a)
        .p(px(SPACE[2]))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(label(title, TypeRole::Heading, Ink::Text, a))
}

fn dot(ink: Ink, a: Appearance) -> Div {
    div()
        .flex_shrink_0()
        .size(px(6.0))
        .rounded_full()
        .fill(ink, a)
}

fn action(
    id: impl Into<SharedString>,
    text: &str,
    kind: ButtonKind,
    enabled: bool,
    a: Appearance,
) -> Stateful<Div> {
    let state = if enabled {
        PartState::Rest
    } else {
        PartState::Disabled
    };
    button(id.into(), text, kind, state, a)
}

fn gated(
    button: Stateful<Div>,
    enabled: bool,
    cx: &mut Context<DeliveryView>,
    f: impl Fn(&mut DeliveryView, &mut Context<DeliveryView>) + 'static,
) -> Stateful<Div> {
    if enabled {
        button.on_click(cx.listener(move |this, _, _, cx| f(this, cx)))
    } else {
        button
    }
}

fn path_title(key: &str) -> &'static str {
    match key {
        APPROVERS => t::settings::delivery_approvers(),
        T0 => t::settings::delivery_t0(),
        T0_NEW_ONLY => t::settings::delivery_t0_new(),
        _ => t::settings::delivery_t2(),
    }
}

fn number_title(key: &str) -> &'static str {
    match key {
        k if k == SIZE_KEYS[0] => t::settings::delivery_size_t0_lines(),
        k if k == SIZE_KEYS[1] => t::settings::delivery_size_t1_lines(),
        k if k == SIZE_KEYS[2] => t::settings::delivery_size_t1_files(),
        k if k == SIZE_KEYS[3] => t::settings::delivery_size_t1_commits(),
        BATCH => t::settings::delivery_batch(),
        _ => t::settings::delivery_max_jobs(),
    }
}

fn phase_title(phase: u8) -> &'static str {
    match phase {
        0 => t::settings::delivery_phase_shadow(),
        1 => t::settings::delivery_phase_train(),
        2 => t::settings::delivery_phase_small(),
        3 => t::settings::delivery_phase_reviewer(),
        _ => t::settings::delivery_phase_full(),
    }
}

fn phase_note(phase: u8) -> &'static str {
    match phase {
        0 => t::settings::delivery_phase_note_shadow(),
        1 => t::settings::delivery_phase_note_train(),
        2 => t::settings::delivery_phase_note_small(),
        3 => t::settings::delivery_phase_note_reviewer(),
        _ => t::settings::delivery_phase_note_full(),
    }
}

fn os_title(os: &str) -> &'static str {
    match os {
        "linux" => t::settings::delivery_os_linux(),
        "windows" => t::settings::delivery_os_windows(),
        _ => t::settings::delivery_os_macos(),
    }
}

fn percent(rate: Option<f64>) -> String {
    match rate {
        Some(rate) => format!("{:.0}%", rate * 100.0),
        None => "—".to_owned(),
    }
}

fn value_text(value: &Value) -> String {
    let text = show(value);
    if text.is_empty() {
        t::settings::delivery_empty_value().to_owned()
    } else {
        text
    }
}

impl DeliveryView {
    pub(super) fn field_box(&self, editor: &Entity<TextEditor>, bad: bool, a: Appearance) -> Div {
        let edge = if bad { Ink::Needs } else { Ink::Hairline };
        div()
            .h(px(30.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded(px(RADIUS_SM))
            .fill(Ink::Card, a)
            .border(px(1.0))
            .border_color(hsla(edge.color(a)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .kit_type(TypeRole::Body)
                    .ink(Ink::Text, a)
                    .child(editor.clone()),
            )
    }

    pub(super) fn picker(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let chosen = self.model.project.as_deref();
        let chips = self.model.projects.iter().map(|(name, repo)| {
            let kind = if chosen == Some(repo.as_str()) {
                ButtonKind::Secondary
            } else {
                ButtonKind::Ghost
            };
            let target = repo.clone();
            button(
                SharedString::from(format!("delivery-project-{repo}")),
                name,
                kind,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.choose(&target, cx)))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(label(
                t::settings::delivery_project(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .child(div().flex().flex_wrap().gap(px(4.0)).children(chips))
    }

    pub(super) fn body(&self, page: Div, a: Appearance, cx: &mut Context<Self>) -> Div {
        page.child(self.state_block(a, cx))
            .child(self.approvers_card(a, cx))
            .child(self.tiers_card(a, cx))
            .child(self.size_card(a))
            .child(self.train_card(a, cx))
            .child(self.release_card(a, cx))
            .child(self.runners_card(a, cx))
            .child(self.changes_card(a, cx))
            .child(self.status_card(a, cx))
    }

    fn state_block(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let (ink, text) = match &self.model.base {
            Base::Valid => (Ink::Done, t::settings::delivery_base_valid().to_owned()),
            Base::Missing => (
                Ink::Working,
                t::settings::delivery_base_missing().to_owned(),
            ),
            Base::Broken(why) => (Ink::Needs, t::settings::delivery_base_broken(why)),
        };
        let mut block = div().flex().flex_col().gap(px(8.0)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(dot(ink, a))
                .child(
                    label(&text, TypeRole::Label, Ink::TextMuted, a)
                        .flex_1()
                        .min_w(px(0.0)),
                ),
        );
        if self.model.adopting() {
            let open = !matches!(self.model.saved, Saved::Opened { .. } | Saved::Already);
            block = block
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            gated(
                                action(
                                    "delivery-adopt",
                                    t::settings::delivery_adopt(),
                                    ButtonKind::Primary,
                                    self.model.can_adopt() && open,
                                    a,
                                ),
                                self.model.can_adopt() && open,
                                cx,
                                |this, cx| this.propose(true, cx),
                            )
                            .flex_shrink_0(),
                        )
                        .child(
                            label(
                                t::settings::delivery_adopt_note(),
                                TypeRole::Meta,
                                Ink::TextFaint,
                                a,
                            )
                            .flex_1()
                            .min_w(px(0.0)),
                        ),
                )
                .children(self.saved_block(a, cx));
        }
        block
    }

    fn path_list(
        &self,
        key: &'static str,
        at: usize,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let paths = self.model.paths(key);
        let mut list = div().flex().flex_col().gap(px(4.0));
        if paths.is_empty() {
            list = list.child(label(
                if key == APPROVERS {
                    t::settings::delivery_no_approvers()
                } else {
                    t::settings::delivery_no_paths()
                },
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        }
        for (i, path) in paths.iter().enumerate() {
            let target = path.clone();
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(RADIUS_SM))
                    .fill(Ink::Raised, a)
                    .child(
                        label(path, TypeRole::Label, Ink::Text, a)
                            .flex_1()
                            .min_w(px(0.0)),
                    )
                    .child(
                        icon_button(
                            SharedString::from(format!("delivery-remove-{at}-{i}")),
                            Icon::Close,
                            ButtonKind::Ghost,
                            PartState::Rest,
                            a,
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_path(key, &target, cx);
                        })),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(label(path_title(key), TypeRole::Label, Ink::Text, a))
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        self.field_box(&self.adds[at], false, a)
                            .flex_1()
                            .min_w(px(0.0)),
                    )
                    .child(
                        action(
                            SharedString::from(format!("delivery-add-{at}")),
                            t::settings::delivery_add(),
                            ButtonKind::Secondary,
                            true,
                            a,
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener(move |this, _, _, cx| this.add_path(key, cx))),
                    ),
            )
    }

    fn approvers_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        card(a)
            .p(px(SPACE[2]))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.path_list(APPROVERS, 3, a, cx))
            .child(label(
                t::settings::delivery_approvers_note(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ))
    }

    fn tiers_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut card = section(t::settings::delivery_tiers(), a);
        for (at, key) in [T0, T0_NEW_ONLY, T2].into_iter().enumerate() {
            card = card.child(self.path_list(key, at, a, cx));
        }
        card.child(label(
            t::settings::delivery_t1_note(),
            TypeRole::Meta,
            Ink::TextFaint,
            a,
        ))
    }

    fn number_row(&self, at: usize, a: Appearance) -> Div {
        let key = NUMBER_KEYS[at];
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                label(number_title(key), TypeRole::Label, Ink::Text, a)
                    .flex_1()
                    .min_w(px(0.0)),
            )
            .child(
                self.field_box(&self.numbers[at], self.model.is_bad(key), a)
                    .w(px(90.0))
                    .flex_shrink_0(),
            )
    }

    fn size_card(&self, a: Appearance) -> Div {
        let mut card = section(t::settings::delivery_size(), a);
        for at in 0..SIZE_KEYS.len() {
            card = card.child(self.number_row(at, a));
        }
        card.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label(
                    t::settings::delivery_reviewer(),
                    TypeRole::Label,
                    Ink::Text,
                    a,
                ))
                .child(self.field_box(&self.reviewer, false, a)),
        )
    }

    fn release_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut card = section(t::settings::delivery_release(), a);
        if let Some(on) = self.model.release {
            let (ink, text, turn) = if on {
                (
                    Ink::Done,
                    t::settings::delivery_release_on(),
                    t::settings::delivery_release_turn_off(),
                )
            } else {
                (
                    Ink::TextFaint,
                    t::settings::delivery_release_off(),
                    t::settings::delivery_release_turn_on(),
                )
            };
            card = card
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(dot(ink, a))
                        .child(
                            label(text, TypeRole::Label, Ink::TextMuted, a)
                                .flex_1()
                                .min_w(px(0.0)),
                        )
                        .child(
                            action("delivery-release", turn, ButtonKind::Secondary, true, a)
                                .flex_shrink_0()
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_release(cx))),
                        ),
                )
                .child(label(
                    t::settings::delivery_release_note(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
        }
        if let Some(why) = &self.model.release_failed {
            card = card.child(label(
                &t::settings::delivery_release_failed(why),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        card
    }

    fn train_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut card = section(t::settings::delivery_train(), a);
        if let Some(train) = &self.model.train {
            let (ink, text, turn) = if train.on {
                (
                    Ink::Done,
                    t::settings::delivery_train_on(),
                    t::settings::delivery_train_turn_off(),
                )
            } else {
                (
                    Ink::TextFaint,
                    t::settings::delivery_train_off(),
                    t::settings::delivery_train_turn_on(),
                )
            };
            card = card
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(dot(ink, a))
                        .child(
                            label(text, TypeRole::Label, Ink::TextMuted, a)
                                .flex_1()
                                .min_w(px(0.0)),
                        )
                        .child(
                            action("delivery-train", turn, ButtonKind::Secondary, true, a)
                                .flex_shrink_0()
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_train(cx))),
                        ),
                )
                .child(label(
                    &t::settings::delivery_train_counts(
                        &train.landed.to_string(),
                        &train.held.to_string(),
                        &train.ejected.to_string(),
                    ),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
        }
        if let Some(why) = &self.model.train_failed {
            card = card.child(label(
                &t::settings::delivery_train_failed(why),
                TypeRole::Meta,
                Ink::Needs,
                a,
            ));
        }
        card.child(self.phase_row(a, cx))
            .child(self.number_row(NUMBER_KEYS.len() - 2, a))
    }

    fn phase_row(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let phase = self.model.phase();
        let options: Vec<(String, String)> = (0..PHASES)
            .map(|n| (n.to_string(), phase_title(n).to_owned()))
            .collect();
        let pick: Handler<DeliveryView, String> = Rc::new(move |this, id, cx| {
            if let Ok(n) = id.parse::<u8>() {
                this.set_phase(n, cx);
            }
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        label(t::settings::delivery_phase(), TypeRole::Label, Ink::Text, a)
                            .w(px(70.0))
                            .flex_shrink_0(),
                    )
                    .child(
                        segmented_full("delivery-phase", &options, &phase.to_string(), a, cx, pick)
                            .flex_1()
                            .min_w(px(0.0)),
                    ),
            )
            .child(label(phase_note(phase), TypeRole::Meta, Ink::TextFaint, a))
    }

    fn runners_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut card = section(t::settings::delivery_runners(), a);
        for os in OSES {
            let hosted = self.model.hosted(os);
            let options = vec![
                (
                    "github".to_owned(),
                    t::settings::delivery_runner_github().to_owned(),
                ),
                (
                    OWN.to_owned(),
                    t::settings::delivery_runner_own().to_owned(),
                ),
            ];
            let pick: Handler<DeliveryView, String> =
                Rc::new(move |this, id, cx| this.set_hosted(os, id != OWN, cx));
            let picked = if hosted { "github" } else { OWN };
            let mut row = div().flex().flex_col().gap(px(4.0)).child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        label(os_title(os), TypeRole::Label, Ink::Text, a)
                            .w(px(70.0))
                            .flex_shrink_0(),
                    )
                    .child(
                        segmented_full(
                            &format!("delivery-runner-{os}"),
                            &options,
                            picked,
                            a,
                            cx,
                            pick,
                        )
                        .flex_1()
                        .min_w(px(0.0)),
                    ),
            );
            if !hosted {
                row = row.child(label(
                    &t::settings::delivery_runner_labels(
                        &self.model.text(&format!("runners.{os}")),
                    ),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
            }
            card = card.child(row);
        }
        card.child(self.number_row(NUMBER_KEYS.len() - 1, a))
            .child(label(
                t::settings::delivery_runners_note(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ))
    }

    fn saved_block(&self, a: Appearance, cx: &mut Context<Self>) -> Option<Div> {
        match &self.model.saved {
            Saved::No => None,
            Saved::Already => Some(div().child(label(
                t::settings::delivery_already(),
                TypeRole::Label,
                Ink::Done,
                a,
            ))),
            Saved::Failed(why) => Some(div().child(label(
                &t::settings::delivery_save_failed(why),
                TypeRole::Label,
                Ink::Needs,
                a,
            ))),
            Saved::Opened { number, .. } => Some(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(dot(Ink::Done, a))
                    .child(
                        label(
                            &t::settings::delivery_opened(&number.to_string()),
                            TypeRole::Label,
                            Ink::Text,
                            a,
                        )
                        .flex_1()
                        .min_w(px(0.0)),
                    )
                    .child(
                        action(
                            "delivery-open-pull",
                            t::settings::delivery_open_pull(),
                            ButtonKind::Secondary,
                            true,
                            a,
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, _, cx| this.open_pull(cx))),
                    ),
            ),
        }
    }

    fn changes_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let mut card = section(t::settings::delivery_changes(), a);
        let mut lines = div().flex().flex_col().gap(px(3.0));
        match &self.model.preview {
            Preview::Idle if self.model.changes().is_empty() => {
                lines = lines.child(label(
                    t::settings::delivery_no_changes(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
            }
            Preview::Idle if self.model.needs_approver() => {
                lines = lines.child(label(
                    t::settings::delivery_add_approver_first(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
            }
            Preview::Idle => {}
            Preview::Checking => {
                lines = lines.child(label(
                    t::settings::delivery_checking(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ));
            }
            Preview::Failed(why) => {
                lines = lines.child(label(why, TypeRole::Label, Ink::Needs, a));
            }
            Preview::Ready(rows) => {
                for row in rows {
                    lines = lines.child(label(
                        &t::settings::delivery_change_line(
                            &row.key,
                            &value_text(&row.from),
                            &value_text(&row.to),
                        ),
                        TypeRole::Label,
                        Ink::Text,
                        a,
                    ));
                }
            }
        }
        if let Some(found) = self.model.tiering() {
            lines = lines.child(super::view_tiering::block(found, a));
        }
        card = card.child(lines);
        if !self.model.adopting() {
            card = card
                .child(label(
                    t::settings::delivery_save_note(),
                    TypeRole::Meta,
                    Ink::TextFaint,
                    a,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(gated(
                            action(
                                "delivery-save",
                                t::settings::delivery_save(),
                                ButtonKind::Primary,
                                self.model.can_save(),
                                a,
                            ),
                            self.model.can_save(),
                            cx,
                            |this, cx| this.propose(false, cx),
                        ))
                        .child(gated(
                            action(
                                "delivery-discard",
                                t::settings::delivery_discard(),
                                ButtonKind::Secondary,
                                self.model.can_discard(),
                                a,
                            ),
                            self.model.can_discard(),
                            cx,
                            |this, cx| this.discard(cx),
                        )),
                )
                .children(self.saved_block(a, cx));
        }
        card
    }

    fn numbers_lines(&self, n: &Numbers, a: Appearance) -> Div {
        let mut lines = div()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(label(
                &t::settings::delivery_merged(i64::from(n.merged), i64::from(n.days)),
                TypeRole::Label,
                Ink::Text,
                a,
            ))
            .child(label(
                &t::settings::delivery_main_red(i64::from(n.main_red)),
                TypeRole::Label,
                Ink::Text,
                a,
            ))
            .child(label(
                &t::settings::delivery_flake(&percent(n.flake_rate)),
                TypeRole::Label,
                Ink::Text,
                a,
            ))
            .child(label(
                &t::settings::delivery_follow_ups(&percent(n.follow_up_rate)),
                TypeRole::Label,
                Ink::Text,
                a,
            ));
        if !n.complete {
            lines = lines.child(label(
                t::settings::delivery_partial(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ));
        }
        lines
    }

    fn status_card(&self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let card = section(t::settings::delivery_status(), a);
        let body = match &self.model.health {
            Health::Idle | Health::Empty => div().child(label(
                t::settings::delivery_no_numbers(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            )),
            Health::Loading => div().child(label(
                t::settings::delivery_reading(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            )),
            Health::Failed(why) => div().child(label(why, TypeRole::Label, Ink::Needs, a)),
            Health::Ready(numbers) => self.numbers_lines(numbers, a),
        };
        card.child(body).child(div().flex().child(gated(
            action(
                "delivery-measure",
                t::settings::delivery_measure(),
                ButtonKind::Secondary,
                self.model.can_measure(),
                a,
            ),
            self.model.can_measure(),
            cx,
            |this, cx| this.measure(cx),
        )))
    }
}
