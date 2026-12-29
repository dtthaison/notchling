use std::time::Duration;

use gpui::{div, prelude::*, px, relative, Context, Div, KeyDownEvent, SharedString, Window};
use notchling_engine::contract::commands::{split, SendBy};
use notchling_engine::contract::ToolCommands;
use notchling_engine::control::slash::{self, SlashCommand};
use notchling_kit::labels::Corner;
use notchling_kit::metric::{MENU_GAP, SIDE_PADDING};
use notchling_kit::ui::{label, menu_note, menu_panel, menu_row, KitPart, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::ChatView;
use crate::acting::Request;
use crate::actions::CommandsError;
use crate::chat::chrome;
use crate::chat::data::Session;
use crate::chat::remote_control::Action;
use crate::chat::send_gate::Job;
use crate::chat::slash_menu::{
    find_command, listed_route_for, note_for_route, parse_reply, pick_action, picked, query,
    slash_list, unknown_in_listed, CommandState, PendingEnter, PickAction, RefreshKey, Route,
};
use crate::tools::requests::is_draft;

const FIRST_LIST_ENTER_WAIT: Duration = Duration::from_millis(400);

impl ChatView {
    pub(super) fn slash_rows(&self, cx: &gpui::App) -> Vec<SlashCommand> {
        let Some(session) = self.selected_session() else {
            return Vec::new();
        };
        if self.remote_refused(&session.agent.id, Action::Slash) {
            return Vec::new();
        }
        let text = self.tools.editor.read(cx).text().to_owned();
        if chrome::slash_offered(session) && self.slash.hidden_at.as_deref() != Some(text.as_str())
        {
            let spaced = chrome::spaced(&text);
            if !spaced.is_empty() {
                return spaced;
            }
        }
        let CommandState::Loaded(commands) = self.slash_cache.state_for(&session.agent.id) else {
            return Vec::new();
        };
        let listed = slash_list(commands);
        self.slash
            .rows(&text, &chrome::commands_for(session, &listed))
    }

    pub(super) fn slash_not_loaded(&self, cx: &gpui::App) -> bool {
        let Some(session) = self.selected_session() else {
            return false;
        };
        if self.remote_refused(&session.agent.id, Action::Slash) {
            return false;
        }
        let text = self.tools.editor.read(cx).text().to_owned();
        if query(&text).is_none() || self.slash.hidden_at.as_deref() == Some(text.as_str()) {
            return false;
        }
        matches!(
            self.slash_cache.state_for(&session.agent.id),
            CommandState::NotLoaded
        )
    }

    pub(super) fn slash_popup_open(&self, cx: &gpui::App) -> bool {
        !self.slash_rows(cx).is_empty() || self.slash_not_loaded(cx)
    }

    fn slash_refresh_key(&self, session: &Session) -> RefreshKey {
        let id = &session.agent.id;
        RefreshKey {
            agy_change: self.tools.live.agy_changes.get(id).copied().unwrap_or(0),
            row_change: self.tools.live.row_changes.get(id).copied().unwrap_or(0),
            connection: self.source.connection(),
            cwd: session.agent.cwd.clone(),
        }
    }

    pub(super) fn fetch_slash_commands(&mut self, id: &str, cx: &mut Context<Self>) {
        self.fetch_slash_commands_with(id, false, cx);
    }

    pub(super) fn fetch_slash_commands_with(
        &mut self,
        id: &str,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        if self.remote_refused(id, Action::Slash) {
            return;
        }
        let Some(session) = self.sessions.iter().find(|s| s.agent.id == id) else {
            return;
        };
        let tool = session.tool.contract();
        let local = tool.reads_commands_locally() && session.agent.node.is_none();
        let key = self.slash_refresh_key(session);
        let Some(seq) = self.slash_cache.start_refresh(id, key.clone(), force) else {
            return;
        };
        let asked = id.to_owned();
        if local {
            let home = self.root.home.clone();
            let claude_dir = session
                .agent
                .config_dir
                .as_deref()
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| self.root.claude_dir.clone());
            let codex_dir = self.root.codex_dir.clone();
            let cwd = session.agent.cwd.clone();
            cx.spawn(async move |this, cx| {
                let listed = cx
                    .background_executor()
                    .spawn(async move {
                        crate::chat::slash_menu::local_commands(
                            tool,
                            &home,
                            Some(&claude_dir),
                            &codex_dir,
                            &cwd,
                        )
                    })
                    .await;
                this.update(cx, |view, cx| {
                    let same_cwd = view
                        .sessions
                        .iter()
                        .find(|s| s.agent.id == asked)
                        .is_some_and(|s| s.agent.cwd == key.cwd);
                    if view.selected.as_deref() != Some(asked.as_str()) || !same_cwd {
                        view.slash_cache.drop_stale(&asked, seq);
                        return;
                    }
                    let changed = match listed {
                        Some(commands) => view.slash_cache.finish(
                            &asked,
                            seq,
                            key,
                            CommandState::Loaded(commands),
                        ),
                        None => view.slash_cache.finish_failed(&asked, seq),
                    };
                    if changed {
                        view.redraw_chrome(cx);
                    }
                    view.finish_pending_enter_for(&asked, cx);
                })
                .ok();
            })
            .detach();
            return;
        }
        let actions = self.acts(cx).actions;
        let request = if is_draft(&asked) {
            Request::commands_for(tool.name(), &session.agent.cwd)
        } else {
            Request::commands(&asked)
        };
        cx.spawn(async move |this, cx| {
            let reply = cx
                .background_executor()
                .spawn(async move { actions.read_commands(&request) })
                .await;
            this.update(cx, |view, cx| {
                let same_cwd = view
                    .sessions
                    .iter()
                    .find(|s| s.agent.id == asked)
                    .is_some_and(|s| s.agent.cwd == key.cwd);
                if view.selected.as_deref() != Some(asked.as_str()) || !same_cwd {
                    view.slash_cache.drop_stale(&asked, seq);
                    return;
                }
                let changed = match reply {
                    Ok(value) => match parse_reply(&value) {
                        Some(commands) => view.slash_cache.finish(
                            &asked,
                            seq,
                            key,
                            CommandState::Loaded(commands),
                        ),
                        None => view.slash_cache.finish_failed(&asked, seq),
                    },
                    Err(CommandsError::NotLoaded) => {
                        view.slash_cache
                            .finish(&asked, seq, key, CommandState::NotLoaded)
                    }
                    Err(CommandsError::Unsupported) => {
                        view.slash_cache
                            .finish(&asked, seq, key, CommandState::Empty)
                    }
                    Err(CommandsError::Unavailable) => view.slash_cache.finish_failed(&asked, seq),
                };
                if changed {
                    view.redraw_chrome(cx);
                }
                view.finish_pending_enter_for(&asked, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn refresh_slash_commands(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(id) {
            return;
        }
        let wanted = query(self.tools.editor.read(cx).text()).is_some() || self.composer.add_menu;
        if wanted {
            self.fetch_slash_commands(id, cx);
        }
    }

    pub(super) fn hold_unknown_slash(
        &mut self,
        session: &Session,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if text.trim_start().starts_with('/')
            && !session.tool.contract().reads_commands_locally()
            && !matches!(
                self.slash_cache.state_for(&session.agent.id),
                CommandState::Loaded(_)
            )
        {
            self.fetch_slash_commands(&session.agent.id, cx);
        }
        if let Some(note) = self.command_note_for(session, text) {
            let word = slash::word_of(text).unwrap_or_default().to_owned();
            self.tools.unknown_slash = Some((session.agent.id.clone(), word, false));
            self.tools.command_note = Some(note);
            cx.notify();
            return true;
        }
        self.tools.command_note = None;
        let forced = self
            .tools
            .unknown_slash
            .as_ref()
            .is_some_and(|(row, _, anyway)| *anyway && *row == session.agent.id);
        if forced {
            self.tools.unknown_slash = None;
            return false;
        }
        let Some(word) = self.unknown_slash_word(session, text) else {
            return false;
        };
        self.tools.unknown_slash = Some((session.agent.id.clone(), word, false));
        cx.notify();
        true
    }

    pub(super) fn run_listed_command(
        &mut self,
        session: &Session,
        text: &str,
        from_box: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = &session.agent.id;
        if is_draft(id)
            || self
                .tools
                .editing
                .as_ref()
                .is_some_and(|e| e.chat_row == *id)
        {
            return false;
        }
        let CommandState::Loaded(commands) = self.slash_cache.state_for(id) else {
            return false;
        };
        let Some((_, route)) = listed_route_for(commands, text) else {
            return false;
        };
        if route != Route::Compact {
            return false;
        }
        let cleared = from_box.then(|| (self.tools.draft(id).to_owned(), self.attached(id)));
        if cleared.is_some() {
            self.put_draft(id, String::new(), cx);
            self.set_attached(id, &[], cx);
        }
        let asked = id.clone();
        self.spawn_send(
            id,
            Job::Other,
            Request::command(id, text.trim()),
            move |view, result, cx| {
                if let Err(message) = result {
                    view.put_back_command(&asked, cleared, cx);
                    view.tools.error = Some(message);
                }
                view.reload_now(cx);
            },
            cx,
        );
        true
    }

    pub(super) fn command_note_for(&self, session: &Session, text: &str) -> Option<String> {
        if !crate::chat::slash_menu::checks_here(
            session.agent.node.is_some(),
            session.agent.config_dir.as_deref(),
        ) {
            return None;
        }
        if let CommandState::Loaded(commands) = self.slash_cache.state_for(&session.agent.id) {
            if session.tool.contract().command_send_by() == SendBy::Terminal {
                return None;
            }
            slash::word_of(text)?;
            let (name, rest) = split(text);
            let command = find_command(commands, name)?;
            return note_for_route(command, rest, session.tool.title());
        }
        crate::chat::slash_menu::not_a_message(
            session.tool.contract(),
            &self.root.home,
            &self.root.codex_dir,
            &session.agent.cwd,
            text,
        )
    }

    pub(super) fn unknown_slash_word(&self, session: &Session, text: &str) -> Option<String> {
        let local = crate::chat::slash_menu::checks_here(
            session.agent.node.is_some(),
            session.agent.config_dir.as_deref(),
        );
        if !local {
            return None;
        }
        if !session.tool.contract().reads_commands_locally() {
            if let CommandState::Loaded(commands) = self.slash_cache.state_for(&session.agent.id) {
                return unknown_in_listed(commands, text);
            }
        }
        crate::chat::slash_menu::unknown_for_at(
            session.tool.contract(),
            &self.root.home,
            Some(&self.root.claude_dir),
            &session.agent.cwd,
            text,
        )
    }

    pub(super) fn send_as_text(&mut self, cx: &mut Context<Self>) {
        let text = slash::as_plain_text(
            self.tools.editor.read(cx).text(),
            t::chat::slash_text_lead(),
        );
        self.replace_box(text, cx);
        self.send_text(cx);
    }

    pub(super) fn send_anyway(&mut self, cx: &mut Context<Self>) {
        if let Some((_, _, anyway)) = self.tools.unknown_slash.as_mut() {
            *anyway = true;
        }
        self.send_text(cx);
    }

    pub(super) fn slash_typed(&mut self, text: &str, cx: &mut Context<Self>) {
        self.slash.typed(text);
        if !text.starts_with('/') {
            return;
        }
        if self.selected_refused(Action::Slash) {
            return;
        }
        let Some(id) = self.selected.clone() else {
            return;
        };
        let force = self.selected_session().is_some_and(|s| {
            s.agent.id == id
                && s.tool.contract().reads_commands_locally()
                && s.agent.node.is_none()
                && text == "/"
        });
        self.fetch_slash_commands_with(&id, force, cx);
    }

    fn pick_slash(&mut self, command: &SlashCommand, cx: &mut Context<Self>) {
        let Some(session) = self.selected_session().cloned() else {
            return;
        };
        let id = session.agent.id;
        self.put_draft(&id, picked(command), cx);
        let action = match self.slash_cache.state_for(&id) {
            CommandState::Loaded(commands) => find_command(commands, &command.name)
                .map(|entry| {
                    pick_action(
                        entry,
                        session.tool.contract().command_send_by(),
                        session.tool.title(),
                    )
                })
                .unwrap_or(PickAction::Insert),
            CommandState::Empty | CommandState::NotLoaded => PickAction::Insert,
        };
        match action {
            PickAction::Insert => {
                self.tools.unknown_slash = None;
                self.tools.command_note = None;
            }
            PickAction::Hold(note) => {
                self.tools.unknown_slash = Some((id, command.name.clone(), false));
                self.tools.command_note = Some(note);
            }
        }
        self.redraw_chrome(cx);
    }

    fn waiting_for_first_slash(&self, cx: &gpui::App) -> Option<(String, String)> {
        let session = self.selected_session()?;
        let id = &session.agent.id;
        if self.remote_refused(id, Action::Slash) || !self.slash_cache.first_loading(id) {
            return None;
        }
        let text = self.tools.editor.read(cx).text().to_owned();
        if query(&text).is_none() || self.slash.hidden_at.as_deref() == Some(text.as_str()) {
            return None;
        }
        Some((id.clone(), text))
    }

    fn apply_pending_enter(&mut self, pending: PendingEnter, cx: &mut Context<Self>) {
        if self.selected.as_deref() != Some(pending.id.as_str()) {
            return;
        }
        let text = self.tools.editor.read(cx).text().to_owned();
        if text != pending.text || self.slash.hidden_at.as_deref() == Some(text.as_str()) {
            return;
        }
        let rows = self.slash_rows(cx);
        if !rows.is_empty() {
            let at = self.slash.selected.min(rows.len() - 1);
            self.pick_slash(&rows[at], cx);
        } else {
            self.send_text(cx);
        }
    }

    fn finish_pending_enter_for(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(pending) = self.slash.take_pending_enter(id) {
            self.apply_pending_enter(pending, cx);
        }
    }

    fn finish_pending_enter(&mut self, generation: u64, cx: &mut Context<Self>) {
        if let Some(pending) = self.slash.take_pending_enter_gen(generation) {
            self.apply_pending_enter(pending, cx);
        }
    }

    pub(super) fn capture_slash_key(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tools.focus.is_focused(window) {
            return;
        }
        let keys = &event.keystroke;
        let m = &keys.modifiers;
        if m.platform || m.control || m.alt {
            return;
        }
        let rows = self.slash_rows(cx);
        if rows.is_empty() {
            match keys.key.as_str() {
                "escape" => {
                    self.slash.clear_pending_enter();
                    if self.slash_not_loaded(cx) {
                        self.slash.hidden_at = Some(self.tools.editor.read(cx).text().to_owned());
                        cx.stop_propagation();
                        self.redraw_chrome(cx);
                    }
                }
                "enter" if !m.shift => {
                    if let Some((id, text)) = self.waiting_for_first_slash(cx) {
                        if let Some(generation) = self.slash.wait_enter(id, text) {
                            cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(FIRST_LIST_ENTER_WAIT).await;
                                this.update(cx, |view, cx| {
                                    view.finish_pending_enter(generation, cx);
                                })
                                .ok();
                            })
                            .detach();
                        }
                        cx.stop_propagation();
                    }
                }
                _ => {}
            }
            return;
        }
        match keys.key.as_str() {
            "up" => self.slash.step(-1, rows.len()),
            "down" => self.slash.step(1, rows.len()),
            "tab" | "enter" => {
                let at = self.slash.selected.min(rows.len() - 1);
                self.pick_slash(&rows[at], cx);
            }
            "escape" => {
                self.slash.clear_pending_enter();
                self.slash.hidden_at = Some(self.tools.editor.read(cx).text().to_owned());
            }
            _ => return,
        }
        cx.stop_propagation();
        self.redraw_chrome(cx);
    }
}

pub fn render(view: &ChatView, a: Appearance, cx: &mut Context<ChatView>) -> Option<Div> {
    let rows = view.slash_rows(cx);
    let list = if rows.is_empty() {
        if !view.slash_not_loaded(cx) {
            return None;
        }
        menu_panel(a)
            .w(relative(1.0))
            .max_w(relative(1.0))
            .child(menu_note(t::chat::slash_not_loaded(), a))
    } else {
        let selected = view.slash.selected.min(rows.len() - 1);
        let mut list = menu_panel(a).w(relative(1.0)).max_w(relative(1.0));
        for (i, command) in rows.into_iter().enumerate() {
            let hint = command.argument_hint.clone().unwrap_or_default();
            let pick = command.clone();
            let row = menu_row(SharedString::from(format!("slash-{}", command.name)), a)
                .when(i == selected, |r| r.fill(Ink::Raised, a))
                .child(
                    label(&format!("/{}", command.name), TypeRole::Meta, Ink::Text, a)
                        .flex_shrink_0(),
                )
                .when(!hint.is_empty(), |r| {
                    r.child(label(&hint, TypeRole::Meta, Ink::TextFaint, a).flex_shrink_0())
                })
                .child(
                    label(&command.description, TypeRole::Meta, Ink::TextMuted, a)
                        .flex_1()
                        .min_w(px(0.0))
                        .elide(),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick_slash(&pick, cx)));
            list = list.child(row);
        }
        list
    };
    Some(
        div()
            .absolute()
            .bottom(relative(1.0))
            .left(px(SIDE_PADDING))
            .right(px(SIDE_PADDING))
            .pb(px(MENU_GAP))
            .child(list)
            .part_at("Command List", Corner::TopTrailing, a, cx),
    )
}

#[cfg(test)]
#[path = "slash_unknown_view_tests.rs"]
mod unknown_view_tests;

#[cfg(test)]
#[path = "slash_menu_view_tests.rs"]
mod menu_view_tests;

#[cfg(test)]
#[path = "slash_menu_review_tests.rs"]
mod review_tests;
