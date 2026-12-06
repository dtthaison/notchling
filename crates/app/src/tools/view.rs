use std::sync::Arc;

use gpui::{div, prelude::*, px, AnyView, App, Context, Div, Render, SharedString, Window};
use notchling_engine::tools::agy::ConfigOption;
use notchling_engine::transcript::model::DiffKind;
use notchling_kit::metric::{MENU_PADDING, MENU_ROW_X, PILL_HEIGHT, RADIUS_MD};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{
    button_with, icon, label, menu_note, menu_panel_wide, menu_rule, menu_section, option_row,
    window_appearance, KitStyled, MenuItem,
};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::acp_permission::{AcpPermission, AcpTool, PREVIEW_LINES};
use super::agy_options::NOTE as AGY_NOTE;
use super::codex_picker::{CodexPicker, DEFAULT_TITLE, NOTE as CODEX_NOTE, NO_MODELS};
use super::renders::{self, Shown};
use crate::acting::{Acting, Control};
use crate::actions::Actions;
use crate::mac::gate;
use crate::sheets::second_opinion_view::SecondOpinionView;
use crate::sheets::view::Acts;

pub const PERMISSION_TITLE: &str = "Permission needed";

pub fn notchling_option_detail(id: &str, kind: &str) -> String {
    match (id, kind) {
        ("allow_session", _) => t::chat::agent_allow_session_note(),
        (_, "allow_once") => t::chat::allow_this_time(),
        (_, "allow_always") => t::chat::allow_always_note(),
        (_, "reject_once") => t::chat::agent_deny_note(),
        _ => "",
    }
    .to_owned()
}

pub fn option_detail(kind: &str) -> &'static str {
    match kind {
        "allow_once" => "This time only",
        "allow_always" => "Don't ask again for this",
        "reject_once" => "Antigravity tries something else",
        "reject_always" => "Never for this",
        _ => "",
    }
}

fn preview_line(text: &str, kind: DiffKind, a: Appearance) -> Div {
    let (sign, ink) = match kind {
        DiffKind::Add => ("+ ", Ink::Done),
        DiffKind::Remove => ("− ", Ink::Expired),
        DiffKind::Context | DiffKind::Hunk => ("", Ink::Text),
    };
    label(&format!("{sign}{text}"), TypeRole::Mono, ink, a)
        .w_full()
        .line_clamp(2)
}

pub fn agy_card<V: 'static>(
    agy: &AcpPermission,
    agent: Option<&str>,
    gate: Control,
    a: Appearance,
    cx: &mut Context<V>,
    answer: impl Fn(&mut V, &str, &mut Context<V>) + Clone + 'static,
) -> Div {
    let header = div()
        .h(px(22.0))
        .flex()
        .items_center()
        .gap(px(7.0))
        .child(icon(
            Icon::Permission,
            TypeRole::Heading.spec().size,
            Ink::AccentText,
            a,
        ))
        .child(label(
            PERMISSION_TITLE,
            TypeRole::Heading,
            Ink::AccentText,
            a,
        ))
        .child(div().flex_1())
        .children(agent.map(|name| label(name, TypeRole::Meta, Ink::TextMuted, a).elide()));
    let preview = div()
        .w_full()
        .p(px(8.0))
        .rounded(px(RADIUS_MD))
        .fill(Ink::Raised, a)
        .flex()
        .flex_col()
        .gap(px(1.0))
        .children(
            agy.preview(PREVIEW_LINES)
                .into_iter()
                .map(|(text, kind)| preview_line(&text, kind, a)),
        );
    let options = agy
        .ordered_options()
        .into_iter()
        .enumerate()
        .map(|(i, option)| {
            let row = option_row(
                SharedString::from(format!("agy-option-{i}")),
                i + 1,
                &option.name,
                &match agy.tool {
                    AcpTool::Agy => option_detail(&option.kind).to_owned(),
                    AcpTool::Notchling => notchling_option_detail(&option.id, &option.kind),
                },
                false,
                gate::state(gate),
                a,
            );
            let id = option.id.clone();
            let answer = answer.clone();
            gate::tip(row, gate, a).when(gate.enabled, |row| {
                row.on_click(cx.listener(move |this, _, _, cx| answer(this, &id, cx)))
            })
        })
        .collect::<Vec<_>>();
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(header)
        .child(
            label(
                &match agy.tool {
                    AcpTool::Agy => format!("Antigravity wants to {}", agy.title),
                    AcpTool::Notchling => t::chat::agent_wants_to(&agy.title),
                },
                TypeRole::Heading,
                Ink::Text,
                a,
            )
            .line_clamp(2),
        )
        .child(preview)
        .children(options)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerAction {
    Model(String),
    Effort(String, String),
    Reset,
}

pub(crate) fn pop_up(a: Appearance) -> Div {
    menu_panel_wide(a)
}

pub(crate) fn pick_row(
    id: impl Into<SharedString>,
    title: &str,
    detail: &str,
    selected: bool,
    a: Appearance,
) -> gpui::Stateful<Div> {
    MenuItem::new(id, title.to_owned())
        .detail(detail)
        .checked(selected)
        .build(a)
}

fn pill(
    id: impl Into<SharedString>,
    title: &str,
    selected: bool,
    a: Appearance,
) -> gpui::Stateful<Div> {
    let kind = if selected {
        ButtonKind::Secondary
    } else {
        ButtonKind::Ghost
    };
    let ink = if selected { Ink::Text } else { Ink::TextMuted };
    button_with(
        id.into(),
        label(title, TypeRole::Meta, ink, a),
        kind,
        PartState::Rest,
        a,
    )
    .h(px(PILL_HEIGHT))
    .px(px(6.0))
}

pub fn codex_picker_card<V: 'static>(
    picker: &CodexPicker,
    a: Appearance,
    cx: &mut Context<V>,
    act: impl Fn(&mut V, PickerAction, &mut Context<V>) + Clone + 'static,
) -> Div {
    let mut pop = pop_up(a).child(menu_section("Model", a));
    let rows = picker.rows();
    if rows.is_empty() {
        pop = pop.child(menu_note(NO_MODELS, a));
    }
    for (i, row) in rows.iter().enumerate() {
        let slug = row.slug.clone();
        let on_model = act.clone();
        pop = pop.child(
            pick_row(
                format!("model-{i}"),
                &row.name,
                &row.summary,
                row.selected,
                a,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                on_model(this, PickerAction::Model(slug.clone()), cx)
            })),
        );
        if !row.efforts.is_empty() {
            pop = pop.child(
                div()
                    .px(px(MENU_ROW_X))
                    .pb(px(MENU_PADDING))
                    .flex()
                    .flex_wrap()
                    .gap(px(4.0))
                    .children(row.efforts.iter().enumerate().map(|(k, e)| {
                        let (slug, effort) = (row.slug.clone(), e.effort.clone());
                        let on_effort = act.clone();
                        pill(format!("effort-{i}-{k}"), &e.title, e.selected, a).on_click(
                            cx.listener(move |this, _, _, cx| {
                                on_effort(
                                    this,
                                    PickerAction::Effort(slug.clone(), effort.clone()),
                                    cx,
                                )
                            }),
                        )
                    })),
            );
        }
    }
    let on_reset = act;
    pop.child(menu_rule(a))
        .child(
            pick_row("model-default", DEFAULT_TITLE, "", picker.is_default(), a).on_click(
                cx.listener(move |this, _, _, cx| on_reset(this, PickerAction::Reset, cx)),
            ),
        )
        .child(menu_note(CODEX_NOTE, a))
}

pub fn agy_options_card<V: 'static>(
    options: &[ConfigOption],
    gate: Control,
    a: Appearance,
    cx: &mut Context<V>,
    set: impl Fn(&mut V, &str, &str, &mut Context<V>) + Clone + 'static,
) -> Div {
    let mut pop = pop_up(a);
    for (i, option) in options.iter().enumerate() {
        pop = pop.child(menu_section(&option.name, a)).child(
            div()
                .px(px(MENU_ROW_X))
                .pb(px(MENU_PADDING))
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .children(option.values.iter().enumerate().map(|(k, v)| {
                    let (id, value) = (option.id.clone(), v.value.clone());
                    let set = set.clone();
                    let selected = v.value == option.current;
                    let pill = pill(format!("agy-option-{i}-{k}"), &v.name, selected, a);
                    gate::tip(pill, gate, a).when(gate.enabled, |p| {
                        p.on_click(cx.listener(move |this, _, _, cx| set(this, &id, &value, cx)))
                    })
                })),
        );
    }
    pop.children(gate.tooltip.map(|why| menu_note(why, a)))
        .child(menu_note(AGY_NOTE, a))
}

pub struct CodexPickerRender {
    pub picker: CodexPicker,
}

impl Render for CodexPickerRender {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        div()
            .size_full()
            .p(px(16.0))
            .fill(Ink::Window, a)
            .child(codex_picker_card(
                &self.picker,
                a,
                cx,
                |this, action, cx| {
                    match action {
                        PickerAction::Model(slug) => this.picker.choose_model(&slug),
                        PickerAction::Effort(slug, effort) => {
                            this.picker.choose_effort(&slug, &effort)
                        }
                        PickerAction::Reset => this.picker.reset(),
                    }
                    cx.notify();
                },
            ))
    }
}

pub fn build_render(name: &str, cx: &mut App) -> Option<AnyView> {
    Some(match renders::shown(name)? {
        Shown::AcpPermission => {
            crate::notch::backdrop::build_scene(renders::agy_permission_scene(), cx)
        }
        Shown::CodexPicker => cx
            .new(|_| CodexPickerRender {
                picker: renders::codex_picker(),
            })
            .into(),
        Shown::SecondOpinion => {
            let acts = Acts {
                actions: Arc::new(Actions::fixed(Acting::Off)),
                sessions: None,
            };
            cx.new(|cx| SecondOpinionView::new(renders::second_opinion(), acts, None, cx))
                .into()
        }
    })
}
