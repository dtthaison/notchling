use std::rc::Rc;
use std::time::Duration;

use gpui::{div, prelude::*, px, Context, Div, Stateful};
use notchling_kit::metric::{SIDE_PADDING, TITLE_BAR};
use notchling_kit::part::ButtonKind;
use notchling_kit::ui::{button, hsla, icon, icon_button, label, KitStyled};
use notchling_kit::{Appearance, Icon, Ink, TypeRole};
use notchling_locale as t;

use super::cost::{cost_view, Range};
use super::flows::AddPanel;
use super::model::{AGENT, CLAUDE_CODE, REFRESH_TIP};
use super::store::Snapshot;
use super::view::AccountsView;
use super::view_agent::AgentEvent;
use super::view_cost::cost_page;
use super::view_list::Shown;
use super::view_rows::AddEvent;
use crate::acting::Control;
use crate::mac::gate;
use crate::sheets::header::{close_button, dismiss};

const TRAFFIC_LIGHTS: f32 = 78.0;

impl AccountsView {
    pub(super) fn poll_add(&self, cx: &mut Context<Self>) {
        if !self.store.claim_add_poll() {
            return;
        }
        let (store, switches) = (self.store.clone(), self.switches());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let s = store.clone();
                let again = cx
                    .background_executor()
                    .spawn(async move { s.add_poll_step(&switches) })
                    .await;
                let shown = this.update(cx, |_, cx| cx.notify()).is_ok();
                if !again || !shown {
                    break;
                }
            }
            let s = store.clone();
            cx.background_executor()
                .spawn(async move { s.end_add_poll(&switches) })
                .await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    pub(super) fn header(&self, b: &Shown, a: Appearance, cx: &mut Context<Self>) -> Div {
        let refresh_control = Control {
            enabled: self.store.is_live(),
            tooltip: Some(REFRESH_TIP),
        };
        let refresh = gate::tip(
            icon_button(
                "accounts-refresh",
                Icon::Resume,
                ButtonKind::Ghost,
                gate::state(refresh_control),
                a,
            ),
            refresh_control,
            a,
        )
        .when(refresh_control.enabled, |b| {
            b.on_click(cx.listener(|this, _, _, cx| {
                this.refresh_all(cx);
                cx.notify();
            }))
        });
        let add_control = if self.provider == AGENT {
            Control {
                enabled: true,
                tooltip: None,
            }
        } else {
            match b.page(&self.provider).map(|p| &p.add) {
                Some(AddPanel::Idle { add, .. }) => *add,
                _ => Control {
                    enabled: false,
                    tooltip: None,
                },
            }
        };
        let add = gate::tip(
            button(
                "accounts-add",
                t::accounts::add(),
                ButtonKind::Secondary,
                gate::state(add_control),
                a,
            ),
            add_control,
            a,
        )
        .when(add_control.enabled, |b| {
            b.on_click(cx.listener(|this, _, _, cx| {
                if this.provider == AGENT {
                    this.agent_event(AgentEvent::Add, cx);
                } else {
                    this.add_event(AddEvent::Add, cx);
                }
            }))
        });
        let done = self
            .in_sheet
            .then(|| close_button("sheet-close", a, cx, dismiss::<Self>));
        div()
            .h(px(TITLE_BAR + 6.0))
            .flex_shrink_0()
            .pl(px(if self.in_sheet {
                SIDE_PADDING
            } else {
                TRAFFIC_LIGHTS
            }))
            .pr(px(SIDE_PADDING))
            .flex()
            .items_center()
            .gap(px(10.0))
            .fill(Ink::Card, a)
            .border_b(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .child(icon(
                Icon::Account,
                TypeRole::Heading.spec().size,
                Ink::TextMuted,
                a,
            ))
            .child(label(t::accounts::title(), TypeRole::Heading, Ink::Text, a))
            .child(div().flex_1())
            .child(add)
            .child(refresh)
            .children(done)
    }

    pub(super) fn cost_tab(
        &self,
        s: &Snapshot,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let emails = email_index(s);
        let name = move |id: &str| emails.get(id).cloned();
        let view = cost_view(s.cost.as_ref(), self.range, &self.account, &name);
        let on_range: super::view_rows::Handler<Self, Range> = Rc::new(|this, range, cx| {
            this.range = range;
            this.refresh(cx);
            cx.notify();
        });
        let on_account: super::view_rows::Handler<Self, String> = Rc::new(|this, id, cx| {
            this.account = id;
            cx.notify();
        });
        cost_page(&view, a, cx, on_range, on_account)
    }
}

pub(super) fn row_identity(s: &Snapshot, provider: &str, id: &str) -> (String, bool) {
    if provider == CLAUDE_CODE {
        let email = s
            .claude
            .accounts
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.email.clone())
            .unwrap_or_default();
        return (email, s.claude.active.as_deref() == Some(id));
    }
    s.providers
        .providers
        .iter()
        .find(|p| p.id == provider)
        .map(|p| {
            let email = p
                .accounts
                .iter()
                .find(|a| a.id == id)
                .map(|a| a.email.clone())
                .unwrap_or_default();
            (email, p.active_id.as_deref() == Some(id))
        })
        .unwrap_or_default()
}

pub(super) fn sign_in_url(s: &Snapshot, provider: &str) -> Option<String> {
    if provider == CLAUDE_CODE {
        return s.add.as_ref().and_then(|a| a.url.clone());
    }
    s.providers
        .providers
        .iter()
        .find(|p| p.id == provider)
        .and_then(|p| p.sign_in_url.clone())
}

pub(super) fn email_index(s: &Snapshot) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    for a in &s.claude.accounts {
        map.insert(a.id.clone(), a.email.clone());
    }
    for p in &s.providers.providers {
        for a in &p.accounts {
            map.entry(a.id.clone()).or_insert_with(|| a.email.clone());
        }
    }
    map
}
