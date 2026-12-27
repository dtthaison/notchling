use gpui::{div, prelude::*, px, App, Context, Div, Global, Subscription, WeakEntity, Window};
use notchling_kit::metric::RADIUS_SM;
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, label, KitStyled};
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;
use serde_json::json;

use super::SettingsView;
use crate::mac::shell;
use crate::search::shortcut::{refusal, Mods, Setting, Shortcut, Slot};

#[derive(Default)]
pub(super) struct ShortcutState {
    recording: Option<(Slot, [Subscription; 2])>,
    note: Option<(Slot, String, bool)>,
}

impl ShortcutState {
    pub(super) fn end_recording(&mut self) {
        self.recording = None;
    }
}

fn ids(slot: Slot) -> (&'static str, &'static str) {
    match slot {
        Slot::Search => ("setting-shortcut-record", "setting-shortcut-off"),
        Slot::Inbox => (
            "setting-inbox-shortcut-record",
            "setting-inbox-shortcut-off",
        ),
    }
}

struct Recorder(WeakEntity<SettingsView>);

impl Global for Recorder {}

pub fn take_hot_key(cx: &mut App, key: Shortcut) -> bool {
    let Some(view) = cx.try_global::<Recorder>().map(|held| held.0.clone()) else {
        return false;
    };
    view.update(cx, |this, cx| {
        let Some(slot) = this.shortcut.recording.as_ref().map(|(slot, _)| *slot) else {
            return false;
        };
        this.set_shortcut(slot, Setting::On(key), cx);
        true
    })
    .unwrap_or(false)
}

impl SettingsView {
    pub(super) fn shortcut_field(
        &self,
        slot: Slot,
        setting: Setting,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Div {
        let recording = self.shortcut.recording.as_ref().map(|(s, _)| *s) == Some(slot);
        let (title, kind) = match (recording, setting) {
            (true, _) => (
                t::settings::shortcut_recording().to_owned(),
                ButtonKind::Primary,
            ),
            (false, Setting::On(key)) => (key.label(), ButtonKind::Secondary),
            (false, Setting::Off) => (t::settings::shortcut_record().to_owned(), ButtonKind::Ghost),
        };
        let off_kind = if setting == Setting::Off {
            ButtonKind::Secondary
        } else {
            ButtonKind::Ghost
        };
        let (record_id, off_id) = ids(slot);
        div()
            .flex()
            .p(px(2.0))
            .gap(px(2.0))
            .rounded(px(RADIUS_SM))
            .fill(Ink::Raised, a)
            .child(
                button(record_id, &title, kind, PartState::Rest, a)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_recording(slot, window, cx)
                    }))
                    .on_mouse_down_out(
                        cx.listener(move |this, _, _, cx| this.stop_recording(slot, cx)),
                    ),
            )
            .child(
                button(
                    off_id,
                    t::settings::shortcut_off(),
                    off_kind,
                    PartState::Rest,
                    a,
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.set_shortcut(slot, Setting::Off, cx)),
                ),
            )
    }

    pub(super) fn shortcut_note(
        &self,
        slot: Slot,
        a: Appearance,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let (text, bad) = match &self.shortcut.note {
            Some((noted, text, bad)) if *noted == slot => (text.clone(), *bad),
            _ => (shell::shortcut_failure(cx, slot)?, true),
        };
        let ink = if bad { Ink::Needs } else { Ink::TextFaint };
        Some(label(&text, TypeRole::Meta, ink, a))
    }

    fn toggle_recording(&mut self, slot: Slot, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((recording, _)) = self.shortcut.recording.take() {
            if recording == slot {
                cx.notify();
                return;
            }
        }
        self.shortcut.note = None;
        let view = cx.entity().downgrade();
        cx.set_global(Recorder(view.clone()));
        let intercept = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            let key = &event.keystroke;
            let mods = Mods {
                ctrl: key.modifiers.control,
                alt: key.modifiers.alt,
                shift: key.modifiers.shift,
                cmd: key.modifiers.platform,
            };
            let name = key.key.clone();
            view.update(cx, |this, cx| this.recorded(slot, &name, mods, cx))
                .ok();
        });
        let left = cx.observe_window_activation(window, move |this, window, cx| {
            if !window.is_window_active() {
                this.stop_recording(slot, cx);
            }
        });
        self.shortcut.recording = Some((slot, [intercept, left]));
        cx.notify();
    }

    fn stop_recording(&mut self, slot: Slot, cx: &mut Context<Self>) {
        if self.shortcut.recording.as_ref().map(|(s, _)| *s) == Some(slot) {
            self.shortcut.recording = None;
            cx.notify();
        }
    }

    fn recorded(&mut self, slot: Slot, key: &str, mods: Mods, cx: &mut Context<Self>) {
        if key == "escape" && mods == Mods::default() {
            self.stop_recording(slot, cx);
            return;
        }
        match Shortcut::from_keystroke(key, mods) {
            Some(shortcut) => self.set_shortcut(slot, Setting::On(shortcut), cx),
            None => {
                self.shortcut.note =
                    Some((slot, t::settings::shortcut_needs_key().to_owned(), true));
                cx.notify();
            }
        }
    }

    fn set_shortcut(&mut self, slot: Slot, setting: Setting, cx: &mut Context<Self>) {
        self.shortcut.recording = None;
        let before = shell::active_shortcut(cx, slot);
        if let Setting::On(key) = setting {
            if let Some(problem) = key.problem() {
                self.shortcut.note = Some((slot, problem.to_owned(), true));
                cx.notify();
                return;
            }
        }
        if let Err(e) = shell::set_shortcut(cx, slot, setting) {
            self.shortcut.note = Some((slot, refusal(&e, before), true));
            cx.notify();
            return;
        }
        let value = json!(setting.value());
        if let Some(store) = &mut self.store {
            if let Err(e) = store.set(slot.key(), value.clone()) {
                self.error = Some(e.to_string());
            }
        }
        self.values.insert(slot.key().to_owned(), value.clone());
        self.shortcut.note = match setting {
            Setting::On(key) => key.clash().map(|c| (slot, c.to_owned(), false)),
            Setting::Off => None,
        };
        cx.emit(super::SettingChanged {
            key: slot.key().to_owned(),
            value,
        });
        cx.notify();
    }
}

#[cfg(test)]
#[path = "shortcut_tests.rs"]
mod tests;
