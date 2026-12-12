use gpui::{div, prelude::*, px, Context, Div, Entity, SharedString};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, card, editor_field, hsla, label, TextEditor, TextEditorEvent};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::{OpenMcpAdd, SettingsView};
use crate::sheets::settings_agent_mcp::{self as mcp, Line};

#[derive(Default)]
pub struct McpUi {
    lines: Vec<Line>,
    editor: Option<Entity<TextEditor>>,
    result: Option<(String, bool)>,
    busy: bool,
    clear_editor: bool,
}

impl McpUi {
    fn finish(&mut self, outcome: Result<String, String>) -> bool {
        self.busy = false;
        let clear = std::mem::take(&mut self.clear_editor) && outcome.is_ok();
        self.result = match outcome {
            Ok(text) if text.is_empty() => None,
            Ok(text) => Some((text, false)),
            Err(text) => Some((text, true)),
        };
        clear
    }

    fn button_state(&self) -> PartState {
        if self.busy {
            PartState::Disabled
        } else {
            PartState::Rest
        }
    }
}

impl SettingsView {
    pub fn ask_mcp(&mut self, cx: &mut Context<Self>) {
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let lines = cx
                .background_executor()
                .spawn(async move { mcp::load(&actions) })
                .await;
            this.update(cx, |view, cx| {
                if let Ok(lines) = lines {
                    view.mcp.lines = lines;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn mcp_done(&mut self, outcome: Result<String, String>, cx: &mut Context<Self>) {
        if self.mcp.finish(outcome) {
            if let Some(editor) = self.mcp.editor.clone() {
                editor.update(cx, |e, cx| e.set_text("", cx));
            }
        }
        self.ask_mcp(cx);
        cx.notify();
    }

    fn mcp_run(
        &mut self,
        work: impl FnOnce(&crate::actions::Actions) -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.mcp.busy {
            return;
        }
        self.mcp.busy = true;
        self.mcp.result = None;
        let actions = self.acts.actions.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { work(&actions) })
                .await;
            this.update(cx, |view, cx| view.mcp_done(outcome, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    fn add_mcp(&mut self, cx: &mut Context<Self>) {
        if self.mcp.busy {
            return;
        }
        let Some(editor) = self.mcp.editor.clone() else {
            return;
        };
        let text = editor.read(cx).text().to_owned();
        match mcp::parse_add(&text) {
            Ok(args) => {
                self.mcp.clear_editor = true;
                self.mcp_run(move |a| mcp::set(a, args).map(|_| String::new()), cx);
            }
            Err(e) => {
                self.mcp.result = Some((e, true));
                cx.notify();
            }
        }
    }

    fn remove_mcp(&mut self, name: String, cx: &mut Context<Self>) {
        self.mcp_run(move |a| mcp::remove(a, &name).map(|_| String::new()), cx);
    }

    fn import_mcp(&mut self, cx: &mut Context<Self>) {
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
        self.mcp_run(move |a| mcp::import_claude(a, &home), cx);
    }

    fn mcp_editor(&mut self, cx: &mut Context<Self>) -> Entity<TextEditor> {
        if let Some(editor) = &self.mcp.editor {
            return editor.clone();
        }
        let editor =
            cx.new(|cx| TextEditor::new(t::settings::mcp_placeholder(), 1, cx).single_line());
        cx.subscribe(&editor, |this, _, event: &TextEditorEvent, cx| {
            if matches!(event, TextEditorEvent::Submit) {
                this.add_mcp(cx);
            }
        })
        .detach();
        self.mcp.editor = Some(editor.clone());
        editor
    }

    fn mcp_line(&self, k: usize, line: &Line, a: Appearance, cx: &mut Context<Self>) -> Div {
        let name = line.name.clone();
        let state = self.mcp.button_state();
        let remove = button(
            SharedString::from(format!("mcp-remove-{k}")),
            t::settings::mcp_remove(),
            ButtonKind::Ghost,
            state,
            a,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.remove_mcp(name.clone(), cx)));
        div()
            .py(px(6.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .when(k > 0, |r| {
                r.border_t(px(1.0))
                    .border_color(hsla(Ink::Hairline.color(a)))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(label(&line.name, TypeRole::Body, Ink::Text, a))
                    .child(
                        label(&line.kind, TypeRole::Meta, Ink::TextFaint, a)
                            .flex_1()
                            .min_w(px(0.0)),
                    )
                    .child(remove),
            )
            .child(label(&line.summary, TypeRole::Meta, Ink::TextMuted, a))
            .children(mcp::vault_note(line).map(|n| label(&n, TypeRole::Meta, Ink::TextFaint, a)))
    }

    pub(super) fn mcp_section(&mut self, a: Appearance, cx: &mut Context<Self>) -> Div {
        let editor = self.mcp_editor(cx);
        let lines: Vec<Div> = self
            .mcp
            .lines
            .clone()
            .iter()
            .enumerate()
            .map(|(k, line)| self.mcp_line(k, line, a, cx))
            .collect();
        let state = self.mcp.button_state();
        let mut body = div()
            .px(px(14.0))
            .py(px(8.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(lines)
            .when(self.mcp.lines.is_empty(), |b| {
                b.child(label(
                    t::settings::mcp_none(),
                    TypeRole::Body,
                    Ink::TextMuted,
                    a,
                ))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(editor_field(&editor, false, a)),
                    )
                    .child(
                        button(
                            "mcp-add",
                            t::settings::mcp_add(),
                            ButtonKind::Primary,
                            state,
                            a,
                        )
                        .debug_selector(|| "mcp-add".to_owned())
                        .on_click(cx.listener(|this, _, _, cx| this.add_mcp(cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        button(
                            "mcp-import",
                            t::settings::mcp_import(),
                            ButtonKind::Ghost,
                            state,
                            a,
                        )
                        .debug_selector(|| "mcp-import".to_owned())
                        .on_click(cx.listener(|this, _, _, cx| this.import_mcp(cx))),
                    )
                    .child(
                        button(
                            "mcp-claude-add",
                            t::settings::mcp_claude_add(),
                            ButtonKind::Ghost,
                            PartState::Rest,
                            a,
                        )
                        .debug_selector(|| "mcp-claude-add".to_owned())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenMcpAdd))),
                    ),
            );
        if let Some((text, failed)) = &self.mcp.result {
            let ink = if *failed { Ink::Needs } else { Ink::TextFaint };
            body = body.child(label(text, TypeRole::Meta, ink, a));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(label(
                t::settings::mcp_section(),
                TypeRole::Section,
                Ink::TextFaint,
                a,
            ))
            .child(
                card(a)
                    .flex()
                    .flex_col()
                    .debug_selector(|| "mcp-card".to_owned())
                    .child(body),
            )
            .child(label(
                t::settings::mcp_note(),
                TypeRole::Meta,
                Ink::TextFaint,
                a,
            ))
    }
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
