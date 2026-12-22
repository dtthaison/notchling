use std::sync::Arc;

use gpui::{div, prelude::*, px, size, AnyView, Context, Render, Window};
use notchling_kit::metric::{RADIUS_CARD, SIDE_PADDING};
use notchling_kit::part::{ButtonKind, PartState};
use notchling_kit::ui::{button, hsla, icon, label, window_appearance, KitStyled};
use notchling_kit::{Icon, Ink, TypeRole};

use super::restart::{
    turn_back_on, turn_on_picked, Area, Restart, RestartNotice, Said, TurnOn, APPLY_WAIT,
    CONFIRM_SIZE, CONFIRM_TITLE, NOTICE_BUTTON, NOTICE_SIZE,
};
use crate::remembered::Ask;
use notchling_locale as t;

const NOTE_HEIGHT: f32 = 28.0;
const CONFIRM_SHOWN_AREAS: usize = 3;
const AREA_HEIGHT: f32 = 58.0;
const CONFIRM_MAX_HEIGHT: f32 = 620.0;
const REASON_HEIGHT: f32 = 36.0;

pub fn confirm_height(areas: usize) -> f32 {
    let extra = areas.saturating_sub(CONFIRM_SHOWN_AREAS) as f32 * AREA_HEIGHT;
    (CONFIRM_SIZE.1 + extra).min(CONFIRM_MAX_HEIGHT)
}

pub fn window_size(confirming: bool, has_note: bool, areas: usize) -> (f32, f32) {
    match (confirming, has_note) {
        (true, _) => (CONFIRM_SIZE.0, confirm_height(areas)),
        (false, true) => (NOTICE_SIZE.0, NOTICE_SIZE.1 + NOTE_HEIGHT),
        (false, false) => NOTICE_SIZE,
    }
}

pub fn size_for(state: &Restart, confirming: bool, has_note: bool) -> (f32, f32) {
    if state.asking().is_some() {
        let note = if state.stalled() { NOTE_HEIGHT } else { 0.0 };
        return (
            CONFIRM_SIZE.0,
            confirm_height(state.choosing().len()) + note,
        );
    }
    let (width, height) = window_size(confirming, has_note, state.offer().len());
    if confirming {
        return (width, height);
    }
    let reasons = state.reasons().len() as f32 * REASON_HEIGHT;
    (width, (height + reasons).min(CONFIRM_MAX_HEIGHT))
}

pub struct RestartNoticeView {
    notice: Arc<RestartNotice>,
    turn_on: Option<Arc<dyn TurnOn>>,
    confirming: bool,
    busy: bool,
    note: Option<String>,
}

impl RestartNoticeView {
    pub fn live(notice: Arc<RestartNotice>, turn_on: Arc<dyn TurnOn>) -> Self {
        RestartNoticeView {
            notice,
            turn_on: Some(turn_on),
            confirming: false,
            busy: false,
            note: None,
        }
    }

    pub fn fixed(areas: &[Area], confirming: bool) -> Self {
        let notice = Arc::new(RestartNotice::default());
        for area in areas {
            notice.chose(*area, true);
            notice.observe(*area, Said::Off);
        }
        RestartNoticeView {
            notice,
            turn_on: None,
            confirming,
            busy: false,
            note: None,
        }
    }

    fn state(&self) -> Restart {
        self.notice.state()
    }

    fn fit(&self, window: &mut Window) {
        if self.turn_on.is_none() {
            return;
        }
        let (w, h) = size_for(&self.state(), self.confirming, self.note.is_some());
        window.resize(size(px(w), px(h)));
    }

    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirming = true;
        self.note = None;
        self.fit(window);
        cx.notify();
    }

    fn not_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirming {
            self.confirming = false;
            self.fit(window);
        } else {
            if self.state().asking().is_some() {
                if let Some(turn_on) = self.turn_on.clone() {
                    cx.background_executor()
                        .spawn(async move { turn_on.answered() })
                        .detach();
                }
            }
            self.notice.dismiss();
        }
        cx.notify();
    }

    fn take_picked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = self.state().picked();
        let Some(turn_on) = self.turn_on.clone() else {
            return;
        };
        if self.busy || picked.is_empty() {
            return;
        }
        self.busy = true;
        let notice = self.notice.clone();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .spawn(async move { turn_on_picked(&picked, turn_on, &notice, APPLY_WAIT) })
                .await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                view.fit(window);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(turn_on), Some(confirm)) = (self.turn_on.clone(), self.state().confirm()) else {
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        cx.spawn_in(window, async move |this, cx| {
            let failed = cx
                .background_executor()
                .spawn(async move { turn_back_on(&confirm.areas, turn_on.as_ref()) })
                .await;
            this.update_in(cx, |view, window, cx| {
                view.busy = false;
                view.confirming = false;
                view.note = (!failed.is_empty()).then(|| failed.join(" "));
                view.fit(window);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }
}

impl Render for RestartNoticeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let a = window_appearance(window);
        let state = self.state();
        let shell = div()
            .id("restart-notice")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(SIDE_PADDING + 4.0))
            .rounded(px(RADIUS_CARD))
            .border(px(1.0))
            .border_color(hsla(Ink::Hairline.color(a)))
            .fill(Ink::Window, a)
            .overflow_hidden();
        let rest = if self.busy {
            PartState::Disabled
        } else {
            PartState::Rest
        };
        let cancel_word = if self.confirming { "Cancel" } else { "Not Now" };
        let cancel = button("restart-not-now", cancel_word, ButtonKind::Ghost, rest, a)
            .when(!self.busy, |b| {
                b.on_click(cx.listener(|this, _, window, cx| this.not_now(window, cx)))
            });
        if let Some(ask) = state.asking() {
            let words = match ask {
                Ask::Moved => t::settings::switches_ask_moved().to_owned(),
                Ask::Unreadable(why) => t::settings::switches_ask_unreadable(why),
            };
            let picked = state.picked();
            let ready = if self.busy || picked.is_empty() {
                PartState::Disabled
            } else {
                PartState::Rest
            };
            let ok = button("restart-pick", NOTICE_BUTTON, ButtonKind::Primary, ready, a)
                .when(ready == PartState::Rest, |b| {
                    b.on_click(cx.listener(|this, _, window, cx| this.take_picked(window, cx)))
                });
            let rows = state.choosing().into_iter().map(|area| {
                let mark = if picked.contains(&area) {
                    Icon::Check
                } else {
                    Icon::Circle
                };
                div()
                    .id(("restart-area", area as usize))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon(mark, TypeRole::Body.spec().size, Ink::Text, a))
                    .child(div().flex_1().min_w_0().child(label(
                        area.meaning(),
                        TypeRole::Body,
                        Ink::TextMuted,
                        a,
                    )))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.notice.pick(area);
                        cx.notify();
                    }))
            });
            return shell
                .child(label(CONFIRM_TITLE, TypeRole::Title, Ink::Text, a))
                .child(label(&words, TypeRole::Meta, Ink::TextMuted, a))
                .child(
                    div()
                        .id("restart-areas")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .children(rows),
                )
                .children(state.stalled().then(|| {
                    label(
                        t::settings::switches_ask_no_daemon(),
                        TypeRole::Meta,
                        Ink::Needs,
                        a,
                    )
                }))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(cancel)
                        .child(ok),
                )
                .into_any_element();
        }
        let body = match (self.confirming, state.confirm(), state.banner()) {
            (true, Some(confirm), _) => {
                let ok = button("restart-confirm", confirm.ok, ButtonKind::Primary, rest, a)
                    .when(!self.busy, |b| {
                        b.on_click(cx.listener(|this, _, window, cx| this.confirmed(window, cx)))
                    });
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(label(confirm.title, TypeRole::Title, Ink::Text, a))
                    .child(
                        div()
                            .id("restart-confirm-lines")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .children(
                                confirm
                                    .lines
                                    .iter()
                                    .map(|l| label(l, TypeRole::Body, Ink::TextMuted, a)),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(cancel)
                            .child(ok),
                    )
            }
            (_, _, Some(banner)) => {
                let open = button(
                    "restart-turn-back-on",
                    NOTICE_BUTTON,
                    ButtonKind::Primary,
                    rest,
                    a,
                )
                .when(!self.busy, |b| {
                    b.on_click(cx.listener(|this, _, window, cx| this.ask(window, cx)))
                });
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(icon(
                                Icon::Permission,
                                TypeRole::Title.spec().size,
                                Ink::Needs,
                                a,
                            ))
                            .child(label(&banner, TypeRole::Heading, Ink::Text, a)),
                    )
                    .child(label(
                        "Notchling tried to turn these back on after it restarted, and couldn't.",
                        TypeRole::Meta,
                        Ink::TextMuted,
                        a,
                    ))
                    .children(
                        state
                            .reasons()
                            .iter()
                            .map(|r| label(r, TypeRole::Meta, Ink::Needs, a)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap(px(8.0))
                            .child(cancel)
                            .child(open),
                    )
            }
            _ => div().flex_1().child(label(
                "Everything is back on.",
                TypeRole::Body,
                Ink::TextMuted,
                a,
            )),
        };
        shell
            .child(body)
            .children(
                self.note
                    .as_deref()
                    .map(|n| label(n, TypeRole::Meta, Ink::Needs, a)),
            )
            .into_any_element()
    }
}

pub fn build_render(name: &str, cx: &mut gpui::App) -> Option<AnyView> {
    let three = [Area::Acting, Area::Vault, Area::Accounts];
    let (areas, confirming): (&[Area], bool) = match name {
        "restart-notice" => (&three, false),
        "restart-notice-confirm" => (&three, true),
        "restart-notice-confirm-all" => (&Area::ALL, true),
        _ => return None,
    };
    Some(
        cx.new(|_| RestartNoticeView::fixed(areas, confirming))
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_switch_back_at_once_grows_the_confirmation_and_stops_at_the_cap() {
        assert_eq!(window_size(true, false, 3), CONFIRM_SIZE);
        assert_eq!(window_size(true, false, 1), CONFIRM_SIZE);
        let seven = window_size(true, false, 7).1;
        assert!(seven >= CONFIRM_SIZE.1 + 4.0 * AREA_HEIGHT);
        assert!(window_size(true, false, 8).1 <= CONFIRM_MAX_HEIGHT);
        assert_eq!(window_size(true, false, 50).1, CONFIRM_MAX_HEIGHT);
        assert_eq!(
            window_size(true, false, Area::ALL.len()).1,
            crate::switches::restart::VIEWS[2].size.1
        );
    }

    #[test]
    fn each_variant_has_its_own_window_height() {
        let notice = window_size(false, false, 3);
        let confirm = window_size(true, false, 3);
        assert_eq!((notice, confirm), (NOTICE_SIZE, CONFIRM_SIZE));
        assert!(
            notice.1 < confirm.1,
            "the notice is not the confirmation's height"
        );
        assert!(window_size(false, true, 3).1 > notice.1);
        assert_eq!(window_size(true, true, 3), confirm);
        assert_eq!(notice.0, confirm.0);
    }
}
