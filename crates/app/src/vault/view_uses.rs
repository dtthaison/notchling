use gpui::{div, prelude::*, px, Context, Div};
use notchling_kit::ui::label;
use notchling_kit::{Appearance, Ink, TypeRole};
use notchling_locale as t;

use super::view::VaultSheetView;
use crate::bots::assistant_secrets::{who_uses, WhoUses};

impl VaultSheetView {
    pub(super) fn load_uses(&mut self, name: &str, cx: &mut Context<Self>) {
        self.uses = None;
        if self.remote_tab {
            return;
        }
        let Some(vault) = self.store() else {
            return;
        };
        let switches = self.switches();
        let entry = name.to_owned();
        cx.spawn(async move |this, cx| {
            let asked = entry.clone();
            let reply = cx
                .background_executor()
                .spawn(async move { vault.uses(&switches, &asked) })
                .await;
            this.update(cx, |view, cx| {
                if view.selected.as_deref() == Some(entry.as_str()) {
                    view.uses = reply.map(|v| (entry, who_uses(&v)));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn uses_section(&self, name: &str, a: Appearance) -> Option<Div> {
        let (entry, found) = self.uses.as_ref()?;
        if entry != name {
            return None;
        }
        Some(uses_lines(found, a))
    }
}

fn uses_lines(found: &WhoUses, a: Appearance) -> Div {
    let mut out = div().flex().flex_col().gap(px(2.0)).child(label(
        t::bots::secrets_who_title(),
        TypeRole::Meta,
        Ink::TextFaint,
        a,
    ));
    if let Some(bot) = &found.owner_bot {
        out = out.child(label(
            &t::bots::secrets_who_owner(bot),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ));
    }
    if found.lines.is_empty() {
        return out.child(label(
            t::bots::secrets_who_none(),
            TypeRole::Meta,
            Ink::TextMuted,
            a,
        ));
    }
    for line in &found.lines {
        out = out.child(label(line, TypeRole::Meta, Ink::TextMuted, a));
    }
    out
}
