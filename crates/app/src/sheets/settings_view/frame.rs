use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, Context, CursorStyle, DragMoveEvent,
    EmptyView, EventEmitter, SharedString, Window,
};
use notchling_kit::ui::panel_edge;
use notchling_kit::Appearance;

use super::SettingsView;
use crate::sheets::settings_frame::{self, Edge, Saved, EDGE_HIT};

const SAVE_AFTER: Duration = Duration::from_millis(400);
const CORNER: f32 = 12.0;

#[derive(Clone, Copy)]
pub(super) struct SheetEdge(Edge);

#[derive(Clone, Copy)]
pub(super) struct Divider;

pub struct FrameChanged;

impl EventEmitter<FrameChanged> for SettingsView {}

#[derive(Default)]
pub(super) struct Frame {
    saved: Saved,
    in_sheet: bool,
    path: Option<PathBuf>,
    changes: u64,
    dragging_divider: bool,
}

fn viewport(window: &Window) -> (f32, f32) {
    let size = window.viewport_size();
    (f32::from(size.width), f32::from(size.height))
}

fn cursor(edge: Edge, sx: i8, sy: i8) -> CursorStyle {
    match (edge.x, edge.y) {
        (true, false) => CursorStyle::ResizeLeftRight,
        (false, _) => CursorStyle::ResizeUpDown,
        (true, true) if sx == sy => CursorStyle::ResizeUpLeftDownRight,
        (true, true) => CursorStyle::ResizeUpRightDownLeft,
    }
}

impl SettingsView {
    pub fn in_sheet(mut self) -> SettingsView {
        self.frame.in_sheet = true;
        self.frame.saved = Saved::from_value(self.values.get(settings_frame::KEY));
        self.frame.path = self.store.as_ref().map(|s| s.path().to_path_buf());
        self
    }

    pub fn sheet_size(&self, window: (f32, f32)) -> Option<(f32, f32)> {
        self.frame.in_sheet.then(|| self.frame.saved.size(window))
    }

    pub(super) fn frame_width(&self, window: &Window) -> f32 {
        let whole = viewport(window);
        self.sheet_size(whole).map_or(whole.0, |size| size.0)
    }

    pub(super) fn frame_sidebar(&self, sheet_width: f32) -> Option<f32> {
        settings_frame::sidebar_shown(self.frame.saved.sidebar_width(), sheet_width)
    }

    fn drag_sheet(
        &mut self,
        event: &DragMoveEvent<SheetEdge>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let edge = event.drag(cx).0;
        let whole = viewport(window);
        let now = self.frame.saved.size(whole);
        let pointer = (
            f32::from(event.event.position.x),
            f32::from(event.event.position.y),
        );
        let to = settings_frame::dragged(edge, pointer, whole, now);
        if (to.0 - now.0).abs() > 0.01 || (to.1 - now.1).abs() > 0.01 {
            self.frame.saved.resized(to, whole);
            self.frame_changed(cx);
        }
    }

    fn drag_divider(&mut self, event: &DragMoveEvent<Divider>, cx: &mut Context<Self>) {
        let width = settings_frame::sidebar_dragged(
            f32::from(event.event.position.x),
            f32::from(event.bounds.left()),
            f32::from(event.bounds.size.width),
        );
        self.frame.dragging_divider = true;
        if (self.frame.saved.sidebar_width() - width).abs() > 0.01 {
            self.frame.saved.set_sidebar(width);
            self.frame_changed(cx);
        }
    }

    fn reset_divider(&mut self, cx: &mut Context<Self>) {
        self.frame.saved.sidebar = None;
        self.frame_changed(cx);
    }

    fn frame_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(FrameChanged);
        cx.notify();
        let Some(path) = self.frame.path.clone() else {
            return;
        };
        self.frame.changes += 1;
        let n = self.frame.changes;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let saved = this
                .update(cx, |view, _| {
                    (view.frame.changes == n).then_some(view.frame.saved)
                })
                .ok()
                .flatten();
            if let Some(saved) = saved {
                cx.background_executor()
                    .spawn(async move {
                        if let Err(e) = settings_frame::save(&path, &saved) {
                            eprintln!("save the Settings sheet's size: {e}");
                        }
                    })
                    .await;
            }
        })
        .detach();
    }

    pub(super) fn follow_frame_drags<E: InteractiveElement>(
        element: E,
        cx: &mut Context<Self>,
    ) -> E {
        element
            .on_drag_move::<SheetEdge>(
                cx.listener(|this, event, window, cx| this.drag_sheet(event, window, cx)),
            )
            .on_drag_move::<Divider>(cx.listener(|this, event, _, cx| this.drag_divider(event, cx)))
    }

    pub(super) fn frame_divider(
        &mut self,
        x: f32,
        a: Appearance,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        panel_edge("settings-sidebar-edge", x, self.frame.dragging_divider, a)
            .on_drag(Divider, |_, _, _, cx| cx.new(|_| EmptyView))
            .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                if event.click_count() >= 2 {
                    this.reset_divider(cx);
                }
            }))
            .into_any_element()
    }

    pub(super) fn frame_settle(&mut self, cx: &App) {
        if !cx.has_active_drag() {
            self.frame.dragging_divider = false;
        }
    }

    pub(super) fn frame_overlays(&self, cx: &App) -> Vec<AnyElement> {
        let mut parts = Vec::new();
        if self.frame.dragging_divider && cx.has_active_drag() {
            parts.push(
                div()
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .size_full()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .into_any_element(),
            );
        }
        if !self.frame.in_sheet {
            return parts;
        }
        for (i, (edge, sx, sy)) in Edge::ALL.into_iter().enumerate() {
            let corner = edge.x && edge.y;
            let mut zone = div()
                .id(SharedString::from(format!("settings-sheet-edge-{i}")))
                .absolute()
                .cursor(cursor(edge, sx, sy));
            zone = match sx {
                -1 => zone.left(px(0.0)),
                1 => zone.right(px(0.0)),
                _ => zone.left(px(CORNER)).right(px(CORNER)),
            };
            zone = match sy {
                -1 => zone.top(px(0.0)),
                1 => zone.bottom(px(0.0)),
                _ => zone.top(px(CORNER)).bottom(px(CORNER)),
            };
            let (w, h) = match (corner, edge.x) {
                (true, _) => (Some(CORNER), Some(CORNER)),
                (false, true) => (Some(EDGE_HIT), None),
                (false, false) => (None, Some(EDGE_HIT)),
            };
            zone = zone
                .when_some(w, |z, w| z.w(px(w)))
                .when_some(h, |z, h| z.h(px(h)));
            parts.push(
                zone.on_drag(SheetEdge(edge), |_, _, _, cx| cx.new(|_| EmptyView))
                    .into_any_element(),
            );
        }
        parts
    }
}
