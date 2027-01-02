use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    point, prelude::*, px, size, App, AsyncApp, Bounds, WeakEntity, WindowBackgroundAppearance,
    WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSEvent, NSScreen, NSStatusWindowLevel, NSView, NSViewLayerContentsPlacement, NSWindow,
    NSWindowCollectionBehavior, NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::layout::{
    canvas_now, geometry, hit_test, shape_rect, Canvas, NotchState, Rect, ScreenInfo, SETTLE_MS,
};
use super::model::NotchModel;
use super::prefs::NotchPrefs;
use super::source::{now_ms, Source};
use super::view::NotchView;
use crate::actions::Actions;
use crate::mac::capture::ns_view;
use crate::mac::native_spin::draw_now;
use crate::mac::shell::AppInbox;
use crate::session_source::SessionSource;
use crate::tools::live::ToolLive;
use crate::tools::requests::{agy_conversation, parse_conversation};

pub(super) const TICK: Duration = Duration::from_millis(50);
const POLL: Duration = Duration::from_secs(2);
const ACTING_EVERY: u32 = 5;

fn screen_info(mtm: MainThreadMarker) -> Option<ScreenInfo> {
    let screens = NSScreen::screens(mtm);
    let screen = screens
        .iter()
        .find(|s| s.safeAreaInsets().top > 0.0)
        .or_else(|| NSScreen::mainScreen(mtm))?;
    let f = screen.frame();
    let width = |w: f64| (w > 0.0).then_some(w);
    let visible = screen.visibleFrame();
    Some(ScreenInfo {
        frame: Rect::new(f.origin.x, f.origin.y, f.size.width, f.size.height),
        visible_max_y: visible.origin.y + visible.size.height,
        safe_top: screen.safeAreaInsets().top,
        aux_left_width: width(screen.auxiliaryTopLeftArea().size.width),
        aux_right_width: width(screen.auxiliaryTopRightArea().size.width),
    })
}

pub struct NotchWindow(pub WindowHandle<NotchView>);

impl gpui::Global for NotchWindow {}

pub fn apply_effects(cx: &mut App, effects: &[crate::attention::Effect]) {
    let Some(handle) = cx.try_global::<NotchWindow>().map(|w| w.0) else {
        return;
    };
    let now = now_ms();
    let items = cx
        .try_global::<AppInbox>()
        .map(|inbox| inbox.0.snapshot(now).items().to_vec());
    handle
        .update(cx, |view, _, cx| {
            if !view.prefs.shown {
                return;
            }
            view.model.now_ms = now;
            if let Some(items) = &items {
                view.model.set_inbox_items(items, now);
            }
            view.model.apply_effects(effects, now);
            cx.notify();
        })
        .ok();
}

pub fn open(
    cx: &mut App,
    source: Source,
    sessions: Arc<SessionSource>,
    actions: Arc<Actions>,
) -> Option<WindowHandle<NotchView>> {
    let mtm = MainThreadMarker::new()?;
    let geometry = geometry(&screen_info(mtm)?);
    let canvas = canvas_now(&geometry, Some(SETTLE_MS));
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(canvas.w as f32), px(canvas.h as f32)),
        })),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Transparent,
        focus: false,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    cx.open_window(options, |window, cx| {
        let ns = ns_view(window).and_then(|view| {
            never_scale_old_picture(&view);
            view.window()
        });
        if let Some(w) = &ns {
            configure(w);
        }
        cx.new(|cx| {
            let mut model = NotchModel::default();
            model.notch = geometry.notch;
            model.now_ms = now_ms();
            let mut view = NotchView::new(model, false, actions, cx);
            view.canvas_window = ns.clone().map(|w| Rc::new(w) as Rc<dyn CanvasWindow>);
            view.ns_window = ns;
            view.geometry = Some(geometry);
            view.canvas = Canvas::settled();
            let mut source = source;
            if let Some(prefs) = NotchPrefs::read(&source.root.data_dir) {
                view.apply_prefs(prefs);
            }
            let reader = view.actions.clone();
            source.agy_reader = Some(Arc::new(move |id: &str| {
                let reply = reader.read(&agy_conversation(id, true)).ok()?;
                parse_conversation(&reply)
                    .filter(|c| c.open)
                    .map(|c| c.conversation)
            }));
            view.root = Some(source.root.clone());
            view.source = Some(source);
            view.sessions = Some(sessions);
            grow_when_opening(cx);
            cx.spawn(async move |this, cx| loop {
                if this.update(cx, tick).is_err() || fit(&this, now_ms(), cx).is_err() {
                    break;
                }
                cx.background_executor().timer(TICK).await;
            })
            .detach();
            cx.spawn(async move |this, cx| poll_forever(this, cx).await)
                .detach();
            view
        })
    })
    .map_err(|e| eprintln!("open the notch: {e}"))
    .ok()
}

pub(super) fn never_scale_old_picture(view: &NSView) {
    view.setLayerContentsPlacement(NSViewLayerContentsPlacement::Top);
}

fn configure(w: &NSWindow) {
    w.setStyleMask(NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel);
    w.setLevel(NSStatusWindowLevel);
    w.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    w.setHasShadow(false);
    w.setMovable(false);
    w.setHidesOnDeactivate(false);
    w.setIgnoresMouseEvents(true);
}

fn tick(view: &mut NotchView, cx: &mut gpui::Context<NotchView>) {
    let (Some(w), Some(g)) = (view.ns_window.clone(), view.geometry) else {
        return;
    };
    let now = now_ms();
    let state = view.model.state.clone();
    let shape = shape_rect(&g, view.model.size(&state), state == NotchState::Collapsed);
    let mouse = NSEvent::mouseLocation();
    let shown = w.isVisible();
    let on_screen = shown && w.occlusionState().contains(NSWindowOcclusionState::Visible);
    let inside = shown && hit_test(shape, (mouse.x, mouse.y));
    if w.ignoresMouseEvents() == inside {
        w.setIgnoresMouseEvents(!inside);
    }
    let was = view.model.hovering();
    view.model.hover(inside, now);
    if view.model.blocking.count() > 0 || view.model.blocking.farewell.is_some() {
        view.model.now_ms = now;
    }
    let moved = view.model.tick(now);
    let pet = on_screen && view.step_pet(now as f64 / 1000.0);
    let shrunk = std::mem::take(&mut view.canvas.shrunk);
    if moved || pet || was != inside || shrunk {
        cx.notify();
    }
}

pub(super) fn grow_when_opening(cx: &mut gpui::Context<NotchView>) {
    cx.observe_self(|view, cx| {
        if view.canvas.small && !view.model.resting() {
            cx.spawn(async move |this, cx| fit(&this, now_ms(), cx).ok())
                .detach();
        }
    })
    .detach();
}

pub(super) trait CanvasWindow {
    fn placed(&self) -> Rect;
    fn place(&self, want: Rect);
}

impl CanvasWindow for Retained<NSWindow> {
    fn placed(&self) -> Rect {
        let f = self.frame();
        Rect::new(f.origin.x, f.origin.y, f.size.width, f.size.height)
    }

    fn place(&self, want: Rect) {
        let frame = NSRect::new(NSPoint::new(want.x, want.y), NSSize::new(want.w, want.h));
        self.setFrame_display(frame, true);
        draw_now();
    }
}

fn reframe(view: &mut NotchView, now: i64) -> Option<(Rc<dyn CanvasWindow>, Rect)> {
    let (w, g) = (view.canvas_window.clone()?, view.geometry?);
    let resting = view.model.resting();
    let want = view.canvas.step(&g, resting, w.placed(), now)?;
    Some((w, want))
}

pub(super) fn fit(this: &WeakEntity<NotchView>, now: i64, cx: &mut AsyncApp) -> gpui::Result<()> {
    let Some((w, want)) = this.update(cx, |view, _| reframe(view, now))? else {
        return Ok(());
    };
    w.place(want);
    this.update(cx, |view, _| view.canvas.put(want, w.placed()))
}

async fn poll_forever(this: WeakEntity<NotchView>, cx: &mut AsyncApp) {
    let mut polls = 0u32;
    let mut was_attached = false;
    loop {
        polls = polls.wrapping_add(1);
        let asking = this.update(cx, |view, _| {
            let attached = view.sessions.as_ref().is_some_and(|s| s.link().attached());
            let fresh = attached && !was_attached;
            was_attached = attached;
            let due = fresh || polls % ACTING_EVERY == 1 || view.actions.asks_again();
            (attached && due).then(|| view.actions.clone())
        });
        match asking {
            Ok(Some(actions)) => {
                cx.background_executor()
                    .spawn(async move { actions.refresh() })
                    .await;
            }
            Ok(None) => {}
            Err(_) => break,
        }
        let taken = this.update(cx, |view, _| {
            let answer = view.sessions.as_ref().map(|s| s.view());
            let mut source = view.source.take();
            if let Some(source) = &mut source {
                source.opened = view.model.opened().map(str::to_owned);
            }
            (source, answer)
        });
        let Ok((source, answer)) = taken else {
            break;
        };
        let (claude, others, prompts, live, note, answered, outbox, asks, gates) = match answer {
            Some(answer) => {
                let note = answer.note();
                (
                    answer.agents,
                    answer.others,
                    answer.prompts,
                    answer.tools,
                    note,
                    answer.answered,
                    answer.outbox,
                    answer.asks,
                    answer.gates,
                )
            }
            None => (
                None,
                None,
                None,
                ToolLive::default(),
                None,
                Default::default(),
                Default::default(),
                Default::default(),
                Default::default(),
            ),
        };
        if let Some(mut source) = source {
            let (source, loaded, prefs) = cx
                .background_executor()
                .spawn(async move {
                    source.others = others;
                    let loaded = source.load_live(claude, prompts, &live, now_ms());
                    let prefs = NotchPrefs::read(&source.root.data_dir);
                    (source, loaded, prefs)
                })
                .await;
            let applied = this.update(cx, |view, cx| {
                let before = view.model.drawn();
                let geometry_before = view.geometry;
                view.source = Some(source);
                let prefs_changed = prefs.is_some_and(|prefs| view.apply_prefs(prefs));
                view.model.daemon_note = note;
                view.model.answered.extend(answered);
                let unread = cx
                    .try_global::<AppInbox>()
                    .map_or(0, |inbox| inbox.0.unread());
                view.model.set_inbox_unread(unread);
                let now = now_ms();
                view.model.now_ms = now;
                view.model.reduce_motion = crate::mac::tray::reduce_motion();
                if let Some(info) = MainThreadMarker::new().and_then(screen_info) {
                    let g = geometry(&info);
                    view.model.notch = g.notch;
                    view.model.screen_h = g.screen.h;
                    view.geometry = Some(g);
                }
                let items = cx
                    .try_global::<AppInbox>()
                    .map(|inbox| inbox.0.snapshot(now).items().to_vec())
                    .unwrap_or_default();
                view.model.set_inbox_items(&items, now);
                view.model.set_asks(&asks);
                let peek = view
                    .model
                    .update(loaded.agents, loaded.snapshots, loaded.requests);
                view.model.set_message_needs(&outbox);
                view.model.set_gates(&gates);
                if let Some(id) = peek {
                    view.model.peek(&id, now);
                }
                if prefs_changed || view.model.drawn() != before || view.geometry != geometry_before
                {
                    cx.notify();
                }
            });
            if applied.is_err() {
                break;
            }
        }
        cx.background_executor().timer(POLL).await;
    }
}
