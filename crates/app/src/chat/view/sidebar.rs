use gpui::{div, prelude::*, px, AnyElement, App, Context, Div, ExternalPaths, SharedString};
use notchling_kit::labels::Corner;
use notchling_kit::metric::TITLE_BAR;
use notchling_kit::metric::{OFFLINE_OPACITY, TOOL_ICON};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::scrollbar::GUTTER;
use notchling_kit::ui::{
    account_line, button, hsla, icon_button, label, node_line, scrollable, session_row_marked,
    tool_icon, KitPart, KitStyled, ToolMark,
};
use notchling_kit::{Appearance, Icon, Ink, Status, TypeRole};
use notchling_locale as t;

use super::ChatView;
use crate::chat::data::Tool;
use crate::chat::sidebar::{sidebar_model, RowAccount, Section, SidebarModel};
use crate::mac::gate;

fn footer_button(
    id: &'static str,
    mark: Icon,
    help: &'static str,
    a: Appearance,
) -> gpui::Stateful<Div> {
    let button = icon_button(id, mark, ButtonKind::Ghost, PartState::Rest, a);
    gate::tip_text(button, help.into(), a)
}

pub(super) const FOOTER_HEIGHT: f32 = 44.0;

fn footer(
    a: Appearance,
    note: Option<&'static str>,
    held: Option<String>,
    cx: &mut Context<ChatView>,
) -> Div {
    div()
        .min_h(px(FOOTER_HEIGHT))
        .flex_shrink_0()
        .px(px(12.0))
        .py(px(6.0))
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            footer_button("settings", Icon::Settings, t::chat::settings_tip(), a)
                .part_at("Settings Button", Corner::TopLeading, a, cx)
                .on_click(cx.listener(|this, _, _, cx| this.open_settings(cx))),
        )
        .child(
            footer_button("accounts", Icon::Account, t::chat::accounts_tip(), a)
                .part_at("Accounts Button", Corner::TopLeading, a, cx)
                .on_click(cx.listener(|this, _, _, cx| this.open_accounts_sheet(None, cx))),
        )
        .child(
            footer_button("vault", Icon::Key, t::chat::vault_tip(), a)
                .part_at("Vault Button", Corner::TopLeading, a, cx)
                .on_click(cx.listener(|this, _, _, cx| this.open_vault_sheet(cx))),
        )
        .child(
            footer_button("cluster", Icon::Server, t::cluster::tip(), a)
                .part_at("Cluster Button", Corner::TopLeading, a, cx)
                .on_click(cx.listener(|this, _, _, cx| this.open_cluster_sheet(cx))),
        )
        .child(
            footer_button("bots", Icon::Cpu, t::bots::board_tip(), a)
                .part_at("Bots Button", Corner::TopLeading, a, cx)
                .on_click(cx.listener(|this, _, _, cx| this.open_bots_sheet(cx))),
        )
        .children(note.filter(|_| held.is_none()).map(|note| {
            let line = label(note, TypeRole::Meta, Ink::TextFaint, a);
            line.part_at("Daemon Note", Corner::TopLeading, a, cx)
        }))
        .children(held.map(|words| {
            let line = label(&words, TypeRole::Meta, Ink::TextFaint, a);
            div()
                .w_full()
                .child(line.part_at("Daemon Note", Corner::TopLeading, a, cx))
        }))
}

const TOGGLE_LEFT: f32 = 76.0;
const TOGGLE_TOP: f32 = (HEADER_ROW - HEADER_BUTTON) / 2.0;
const TOGGLE_WIDTH: f32 = HEADER_BUTTON;

pub const HEADER_ROW: f32 = 40.0;
pub const HEADER_BUTTON: f32 = 28.0;
pub const HIDDEN_HEADER_START: f32 = TOGGLE_LEFT + TOGGLE_WIDTH + 4.0 + TOGGLE_WIDTH + 12.0;

pub fn toggle_button(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> Div {
    let hidden = view.sidebar_hidden;
    let tip = if hidden {
        t::chat::show_sidebar()
    } else {
        t::chat::hide_sidebar()
    };
    let button = icon_button(
        "sidebar-toggle",
        Icon::PanelLeft,
        ButtonKind::Ghost,
        PartState::Rest,
        a,
    )
    .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)));
    let button = gate::tip_text(button, tip.into(), a);
    div()
        .absolute()
        .top(px(TOGGLE_TOP))
        .left(px(TOGGLE_LEFT))
        .child(button.part_at("Sidebar Button", Corner::Bottom, a, cx))
}

pub fn new_session_button(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> Div {
    let left = if view.sidebar_hidden {
        TOGGLE_LEFT + TOGGLE_WIDTH + 4.0
    } else {
        view.sidebar_width() - 12.0 - TOGGLE_WIDTH
    };
    let button = icon_button(
        "new-session",
        Icon::Plus,
        ButtonKind::Ghost,
        PartState::Rest,
        a,
    )
    .on_click(cx.listener(|this, _, _, cx| this.open_new_session(cx)));
    let button = gate::tip_text(button, t::chat::new_session().into(), a);
    div()
        .absolute()
        .top(px(TOGGLE_TOP))
        .left(px(left))
        .child(button.part_at("New Session Button", Corner::Bottom, a, cx))
}

fn mark_of(tool: Tool) -> ToolMark {
    match tool {
        Tool::Claude => ToolMark::Claude,
        Tool::Codex => ToolMark::Codex,
        Tool::Antigravity => ToolMark::Antigravity,
        Tool::Notchling => ToolMark::Notchling,
    }
}

pub(super) fn model(view: &ChatView, _: &App) -> SidebarModel {
    let running = view.shells.held + view.subagent_counts.running > 0;
    let busy = crate::chat::sidebar_running::busy(
        &view.sessions,
        &view.job_parents,
        view.selected.as_deref(),
        running,
    );
    let shown = crate::chat::sidebar_running::lifted(&view.sessions, &busy);
    let accounts = view.accounts.snapshot();
    sidebar_model(
        &shown,
        view.now_ms,
        view.selected.as_deref(),
        &accounts,
        view.daemon_note,
    )
    .with_session_accounts(|id| view.pinned_account(id, &accounts), &accounts)
    .with_nodes(&view.nodes())
    .with_folders(&view.folders_gone, &view.sessions)
    .with_asks(&view.source.asks(), &view.sessions)
    .with_vault(view.vault.waiting())
    .with_reload(&view.reload)
    .with_completed(view.completed_open, &view.sessions, &view.past, view.now_ms)
    .with_daemon_held(view.daemon_held.clone())
}

fn completed(
    mut list: gpui::Stateful<Div>,
    m: &SidebarModel,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> gpui::Stateful<Div> {
    let c = &m.completed;
    if c.open {
        let heading = label(t::chat::completed(), TypeRole::Section, Ink::TextFaint, a);
        let heading = heading.part_at("Completed Heading", Corner::Trailing, a, cx);
        let count = label(&c.rows.len().to_string(), TypeRole::Meta, Ink::TextFaint, a);
        list = list.child(
            div()
                .px(px(8.0))
                .pt(px(12.0))
                .pb(px(4.0))
                .flex()
                .items_center()
                .justify_between()
                .child(heading)
                .child(count.part_at("Completed Count", Corner::Bottom, a, cx)),
        );
        if c.rows.is_empty() {
            list = list.child(div().px(px(8.0)).child(label(
                t::chat::completed_none(),
                TypeRole::Meta,
                Ink::TextMuted,
                a,
            )));
        }
        for row in &c.rows {
            let id = row.id.clone();
            let state = if m.selected.as_deref() == Some(row.id.as_str()) {
                PartState::Selected
            } else {
                PartState::Rest
            };
            let tool = tool_icon(mark_of(row.tool), TOOL_ICON, a);
            let row_el = session_row_marked(
                SharedString::from(format!("completed-{}", row.id)),
                &row.name,
                tool,
                None::<gpui::Empty>,
                &row.folder,
                &row.age,
                Status::Done,
                state,
                false,
                a,
            )
            .opacity(OFFLINE_OPACITY)
            .on_click(cx.listener(move |this, _, _, cx| this.select(&id, cx)));
            let row_el = super::row_menu::on_right_click(row_el, row.id.clone(), cx);
            list = list.child(row_el.part_at("Completed Row", Corner::Trailing, a, cx));
        }
        if c.more {
            let more = button(
                "completed-more",
                t::chat::load_more(),
                ButtonKind::Ghost,
                PartState::Rest,
                a,
            )
            .on_click(cx.listener(|this, _, _, cx| this.load_more_past(cx)));
            let more = more.part_at("Load More Button", Corner::Bottom, a, cx);
            list = list.child(div().px(px(8.0)).child(more));
        }
    }
    let title = if c.open {
        t::chat::hide_completed()
    } else {
        t::chat::show_completed()
    };
    let link = button(
        "completed-toggle",
        title,
        ButtonKind::Ghost,
        PartState::Rest,
        a,
    )
    .on_click(cx.listener(|this, _, _, cx| this.toggle_completed(cx)));
    list.child(
        div()
            .px(px(8.0))
            .pt(px(8.0))
            .pb(px(8.0))
            .flex()
            .child(link.part_at("Completed Toggle", Corner::Bottom, a, cx)),
    )
}

pub(super) fn render(m: &SidebarModel, a: Appearance, cx: &mut Context<ChatView>) -> AnyElement {
    let mut list = div()
        .id("sessions")
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .pl(px(8.0))
        .pr(px(GUTTER))
        .flex()
        .flex_col()
        .gap(px(4.0));
    if m.sections.is_empty() {
        list = list.child(div().px(px(8.0)).child(label(
            t::chat::no_sessions(),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        )));
    }
    let mut accounts = m.accounts.iter();
    for section in &m.sections {
        if section.title.is_empty() {
            list = list.child(div().h(px(8.0)).flex_shrink_0());
            list = section_rows(list, section, &mut accounts, m, a, cx);
            continue;
        }
        let heading = label(section.title, TypeRole::Section, Ink::TextFaint, a);
        let heading = heading.part_at("Group Heading", Corner::Trailing, a, cx);
        list = list.child(
            div()
                .px(px(8.0))
                .pt(px(12.0))
                .pb(px(4.0))
                .flex()
                .items_center()
                .justify_between()
                .child(heading)
                .child(
                    label(
                        &section.rows.len().to_string(),
                        TypeRole::Meta,
                        Ink::TextFaint,
                        a,
                    )
                    .part_at("Group Count", Corner::Bottom, a, cx),
                ),
        );
        list = section_rows(list, section, &mut accounts, m, a, cx);
    }
    list = completed(list, m, a, cx);
    div()
        .size_full()
        .fill(Ink::Sidebar, a)
        .border_r(px(1.0))
        .border_color(hsla(Ink::Hairline.color(a)))
        .flex()
        .flex_col()
        .child(div().h(px(TITLE_BAR)).flex_shrink_0())
        .child(scrollable(list))
        .child(footer(a, m.daemon_note, m.daemon_held.clone(), cx))
        .part_inside("Sidebar", Corner::Trailing, a, cx)
        .into_any_element()
}

fn section_rows(
    mut list: gpui::Stateful<Div>,
    section: &Section,
    accounts: &mut std::slice::Iter<'_, Option<RowAccount>>,
    m: &SidebarModel,
    a: Appearance,
    cx: &mut Context<ChatView>,
) -> gpui::Stateful<Div> {
    for row in &section.rows {
        let id = row.id.clone();
        let state = if m.selected.as_deref() == Some(row.id.as_str()) {
            PartState::Selected
        } else {
            PartState::Rest
        };
        let tool = gate::tip_text(
            tool_icon(mark_of(row.tool), TOOL_ICON, a)
                .id(SharedString::from(format!("tool-{}", row.id))),
            mark_of(row.tool).name().into(),
            a,
        )
        .part_at("Tool Icon", Corner::Leading, a, cx);
        let account = accounts.next().and_then(Option::as_ref).map(|acc| {
            let line = account_line(&acc.text, acc.lane, a);
            line.part_at("Session Account", Corner::Trailing, a, cx)
        });
        let account = match &row.node {
            Some(node) => {
                let line = node_line(&node.line(), a);
                Some(line.part_at("Session Node", Corner::Trailing, a, cx))
            }
            None => account,
        };
        let dimmed = row.node.as_ref().is_some_and(|node| !node.online);
        let menu_id = row.id.clone();
        let drop_id = row.id.clone();
        let over = hsla(Ink::Selection.color(a));
        let row_el = session_row_marked(
            SharedString::from(format!("session-{}", row.id)),
            &row.name,
            tool,
            account,
            &row.status_line,
            &row.age,
            row.status,
            state,
            false,
            a,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.select(&id, cx)));
        let row_el = if row.takes_files {
            row_el
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(over))
                .on_drop::<ExternalPaths>(cx.listener(move |this, paths: &ExternalPaths, w, cx| {
                    this.select(&drop_id, cx);
                    this.drop_paths(paths.paths(), w, cx);
                    cx.stop_propagation();
                }))
        } else {
            row_el
        };
        let row_el = super::row_menu::on_right_click(row_el, menu_id, cx)
            .when(dimmed, |row| row.opacity(OFFLINE_OPACITY));
        list = list.child(row_el.part_at("Session Row", Corner::Trailing, a, cx));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_row_carries_its_own_mark() {
        assert_eq!(mark_of(Tool::Claude), ToolMark::Claude);
        assert_eq!(mark_of(Tool::Codex), ToolMark::Codex);
        assert_eq!(mark_of(Tool::Antigravity), ToolMark::Antigravity);
        assert_eq!(mark_of(Tool::Notchling), ToolMark::Notchling);
    }
}
