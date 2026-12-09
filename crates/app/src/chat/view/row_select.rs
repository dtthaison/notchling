use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    canvas, fill, AnyElement, App, Bounds, CursorStyle, DispatchPhase, Element, ElementId,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, Styled,
    TextLayout, WeakEntity, Window,
};
use notchling_engine::transcript::model::ChatItem;
use notchling_kit::ui::hsla;
use notchling_kit::{Appearance, Ink};

use super::conversation_view::ConversationView;
use super::copy_menu::selects;
use super::occlusion::{pick, reachable, Hit};
use crate::chat::rows::Row;
use crate::chat::selection::{floor, ordered, range_in, word_at, At};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    pub row: SharedString,
    pub block: u16,
    pub byte: usize,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Char,
    Word,
    Block,
}

#[derive(Default)]
pub struct Selection {
    pub anchor: Option<Spot>,
    pub focus: Option<Spot>,
    pub unit: Unit,
    pub dragging: bool,
}

pub struct Note {
    row: SharedString,
    block: u16,
    text: String,
    layout: TextLayout,
    links: Vec<(Range<usize>, String)>,
    visible: Option<Bounds<Pixels>>,
}

impl Note {
    fn clipped_away(&self) -> bool {
        self.visible
            .is_some_and(|v| v.size.width <= Pixels::ZERO || v.size.height <= Pixels::ZERO)
    }

    fn bounds(&self) -> Bounds<Pixels> {
        self.visible.unwrap_or_else(|| self.layout.bounds())
    }
}

pub type SelState = Rc<RefCell<SelFrame>>;

#[derive(Default)]
pub struct SelFrame {
    pub selection: Selection,
    notes: Vec<Note>,
    at: HashMap<(SharedString, u16), usize>,
    hits: HashMap<(SharedString, u16), Hitbox>,
    pub rows: HashMap<SharedString, usize>,
    pub pointer: Option<Point<Pixels>>,
    pub scrolling: bool,
}

pub fn key_of(items: &[ChatItem], ix: usize, row: &Row) -> SharedString {
    match items.get(ix) {
        Some(item) => SharedString::from(item.id.clone()),
        None => {
            let k = ix - items.len();
            match row {
                Row::User { sending: true, .. } => SharedString::from(format!("sending-{k}")),
                Row::ShellLive { .. } => SharedString::from("shell-live"),
                _ => SharedString::from(format!("queued-{k}")),
            }
        }
    }
}

pub fn at(spot: &Spot, rows: &HashMap<SharedString, usize>) -> Option<At> {
    let row = *rows.get(&spot.row)?;
    Some(At {
        order: order(row, spot.block),
        index: spot.byte,
    })
}

fn order(row: usize, block: u16) -> usize {
    (row << 16) | usize::from(block)
}

impl Selection {
    pub fn ends(&self, rows: &HashMap<SharedString, usize>) -> Option<(At, At)> {
        let anchor = at(self.anchor.as_ref()?, rows)?;
        let focus = at(self.focus.as_ref()?, rows)?;
        Some(ordered(anchor, focus))
    }

    pub fn clear(&mut self) {
        *self = Selection::default();
    }
}

pub fn selected_ranges(
    sel: &Selection,
    rows_in_order: &[(SharedString, Vec<String>)],
) -> Option<Vec<Vec<Option<Range<usize>>>>> {
    let rows: HashMap<SharedString, usize> = rows_in_order
        .iter()
        .enumerate()
        .map(|(i, (key, _))| (key.clone(), i))
        .collect();
    let (start, end) = sel.ends(&rows)?;
    let mut out: Vec<Vec<Option<Range<usize>>>> = vec![Vec::new(); rows_in_order.len()];
    for (r, (_, blocks)) in rows_in_order
        .iter()
        .enumerate()
        .take((end.order >> 16) + 1)
        .skip(start.order >> 16)
    {
        out[r] = blocks
            .iter()
            .enumerate()
            .map(|(b, text)| {
                let b = u16::try_from(b).unwrap_or(u16::MAX);
                let range = range_in(start, end, order(r, b), text.len())?;
                Some(floor(text, range.start)..floor(text, range.end))
            })
            .collect();
    }
    Some(out)
}

pub fn copied(sel: &Selection, rows_in_order: &[(SharedString, Vec<String>)]) -> Option<String> {
    let ranges = selected_ranges(sel, rows_in_order)?;
    let mut parts: Vec<&str> = Vec::new();
    for ((_, blocks), picked) in rows_in_order.iter().zip(&ranges) {
        for (text, range) in blocks.iter().zip(picked) {
            if let Some(range) = range {
                parts.push(&text[range.clone()]);
            }
        }
    }
    let text = parts.join("\n");
    (!text.is_empty()).then_some(text)
}

pub fn clipboard_text(
    conversation: Option<String>,
    file: impl FnOnce() -> Option<String>,
) -> Option<String> {
    conversation.or_else(file)
}

impl SelFrame {
    fn note(&self, row: &SharedString, block: u16) -> Option<&Note> {
        let i = *self.at.get(&(row.clone(), block))?;
        self.notes.get(i)
    }

    fn hit_at(&self, position: Point<Pixels>, window: &Window) -> Hit<(SharedString, u16)> {
        let candidates: Vec<((SharedString, u16), bool, bool)> = self
            .notes
            .iter()
            .map(|n| {
                let key = (n.row.clone(), n.block);
                let reach = reachable(self.hits.get(&key), window);
                (key, n.bounds().contains(&position), reach)
            })
            .collect();
        pick(&candidates)
    }

    fn note_drawn(&mut self, note: Note) {
        let key = (note.row.clone(), note.block);
        match self.at.get(&key) {
            Some(&i) if i < self.notes.len() => self.notes[i] = note,
            _ => {
                self.at.insert(key, self.notes.len());
                self.notes.push(note);
            }
        }
    }

    pub fn noted(&self) -> Vec<(SharedString, u16, String)> {
        self.notes
            .iter()
            .map(|n| (n.row.clone(), n.block, n.text.clone()))
            .collect()
    }

    pub fn link_at(&self, position: Point<Pixels>) -> Option<String> {
        let note = self.notes.iter().find(|n| n.bounds().contains(&position))?;
        let index = note.layout.index_for_position(position).ok()?;
        crate::chat::link_target::link_at(&note.links, index).map(str::to_owned)
    }

    pub fn spot_at(&self, position: Point<Pixels>) -> Option<Spot> {
        let mut next = None;
        let mut closest = None;
        for note in &self.notes {
            if note.clipped_away() {
                continue;
            }
            let bounds = note.bounds();
            if position.y > bounds.bottom() {
                continue;
            }
            next.get_or_insert(note);
            if position.y < bounds.top() {
                continue;
            }
            let distance = (bounds.left() - position.x).max(position.x - bounds.right());
            if closest.is_none_or(|(_, best)| distance < best) {
                closest = Some((note, distance));
            }
            if distance <= Pixels::ZERO {
                break;
            }
        }
        let (note, index) = if let Some((note, _)) = closest {
            let index = note
                .layout
                .index_for_position(position)
                .unwrap_or_else(|nearest| nearest);
            (note, index)
        } else if let Some(note) = next {
            (note, 0)
        } else {
            let last = self.notes.last()?;
            (last, last.text.len())
        };
        Some(Spot {
            row: note.row.clone(),
            block: note.block,
            byte: floor(&note.text, index),
        })
    }

    pub fn begin(&mut self, spot: Spot, click_count: usize) {
        let text = self
            .note(&spot.row, spot.block)
            .map(|n| n.text.as_str())
            .unwrap_or_default();
        let (unit, range) = match click_count {
            1 => (Unit::Char, spot.byte..spot.byte),
            2 => (Unit::Word, word_at(text, spot.byte)),
            _ => (Unit::Block, 0..text.len()),
        };
        self.selection.unit = unit;
        self.selection.anchor = Some(Spot {
            byte: range.start,
            ..spot.clone()
        });
        self.selection.focus = Some(Spot {
            byte: range.end,
            ..spot
        });
        self.selection.dragging = true;
    }

    pub fn widen(&self, spot: Spot) -> Spot {
        let Some(note) = self.note(&spot.row, spot.block) else {
            return spot;
        };
        let forward = match (
            self.selection
                .anchor
                .as_ref()
                .and_then(|a| at(a, &self.rows)),
            at(&spot, &self.rows),
        ) {
            (Some(a), Some(f)) => f >= a,
            _ => true,
        };
        let range = match self.selection.unit {
            Unit::Char => return spot,
            Unit::Word => word_at(&note.text, spot.byte),
            Unit::Block => 0..note.text.len(),
        };
        Spot {
            byte: if forward { range.end } else { range.start },
            ..spot
        }
    }

    pub fn drag_to(&mut self, spot: Spot) -> bool {
        let spot = self.widen(spot);
        if self.selection.focus.as_ref() == Some(&spot) {
            return false;
        }
        self.selection.focus = Some(spot);
        true
    }

    pub fn prune(&mut self) {
        let gone = |spot: &Option<Spot>| {
            spot.as_ref()
                .is_some_and(|s| !self.rows.contains_key(&s.row))
        };
        if gone(&self.selection.anchor) || gone(&self.selection.focus) {
            self.selection.clear();
        }
    }
}

pub fn autoscroll_speed(pointer_y: f32, top: f32, bottom: f32) -> f32 {
    let past = if pointer_y < top {
        pointer_y - top
    } else if pointer_y > bottom {
        pointer_y - bottom
    } else {
        return 0.0;
    };
    (past.abs() / 4.0).clamp(2.0, 40.0).copysign(past)
}

pub fn listener(state: SelState, view: WeakEntity<ConversationView>) -> impl IntoElement {
    let begin = state.clone();
    canvas(
        move |_, _, _| {
            let mut frame = begin.borrow_mut();
            frame.notes.clear();
            frame.at.clear();
            frame.hits.clear();
        },
        move |_, _, window, _| {
            let (down, drag, up) = (state.clone(), state.clone(), state);
            let (down_view, drag_view) = (view.clone(), view);
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let menu_open = down_view
                    .upgrade()
                    .is_some_and(|view| view.read(cx).copy_menu_open(cx));
                if menu_open && event.button == MouseButton::Left {
                    return;
                }
                let mut frame = down.borrow_mut();
                let hit = frame.hit_at(event.position, window);
                if hit == Hit::Covered {
                    return;
                }
                let over = match hit {
                    Hit::Text(key) => Some(key),
                    Hit::Covered | Hit::Empty => None,
                };
                if event.button == MouseButton::Right {
                    if over.is_some() {
                        let enabled = selects(
                            frame.selection.anchor.as_ref(),
                            frame.selection.focus.as_ref(),
                        );
                        let link = frame.link_at(event.position);
                        drop(frame);
                        let at = event.position;
                        down_view
                            .update(cx, |view, cx| view.right_click(at, enabled, link, cx))
                            .ok();
                    }
                    return;
                }
                if event.button != MouseButton::Left {
                    return;
                }
                let Some((row, block)) = over else {
                    if frame.selection.anchor.take().is_some() {
                        frame.selection.focus = None;
                        drop(frame);
                        down_view.update(cx, |_, cx| cx.notify()).ok();
                    }
                    return;
                };
                let Some(spot) = frame
                    .spot_at(event.position)
                    .filter(|p| p.row == row && p.block == block)
                else {
                    return;
                };
                frame.begin(spot, event.click_count);
                drop(frame);
                down_view.update(cx, |_, cx| cx.notify()).ok();
            });
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let mut frame = drag.borrow_mut();
                if !frame.selection.dragging {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    frame.selection.dragging = false;
                    return;
                }
                frame.pointer = Some(event.position);
                let moved = frame
                    .spot_at(event.position)
                    .is_some_and(|spot| frame.drag_to(spot));
                drop(frame);
                drag_view
                    .update(cx, |view, cx| {
                        if moved {
                            cx.notify();
                        }
                        view.drag_scroll(cx);
                    })
                    .ok();
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    up.borrow_mut().selection.dragging = false;
                }
            });
        },
    )
    .absolute()
    .size_0()
}

pub fn selectable(
    row: SharedString,
    block: u16,
    text: String,
    layout: TextLayout,
    child: AnyElement,
    a: Appearance,
    state: &SelState,
) -> Selectable {
    Selectable {
        row,
        block,
        text,
        layout,
        child: Some(child),
        a,
        state: state.clone(),
        links: Vec::new(),
        clipped: false,
    }
}

impl Selectable {
    pub fn links(mut self, links: Vec<(Range<usize>, String)>) -> Selectable {
        self.links = links;
        self
    }

    pub fn clipped(mut self) -> Selectable {
        self.clipped = true;
        self
    }
}

pub struct Selectable {
    row: SharedString,
    block: u16,
    text: String,
    layout: TextLayout,
    child: Option<AnyElement>,
    a: Appearance,
    state: SelState,
    links: Vec<(Range<usize>, String)>,
    clipped: bool,
}

impl IntoElement for Selectable {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Selectable {
    type RequestLayoutState = AnyElement;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self
            .child
            .take()
            .unwrap_or_else(|| gpui::Empty.into_any_element());
        (child.request_layout(window, cx), child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        child.prepaint(window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let visible = self
            .clipped
            .then(|| bounds.intersect(&window.content_mask().bounds));
        let mut frame = self.state.borrow_mut();
        frame
            .hits
            .insert((self.row.clone(), self.block), hitbox.clone());
        frame.note_drawn(Note {
            row: self.row.clone(),
            block: self.block,
            text: std::mem::take(&mut self.text),
            layout: self.layout.clone(),
            links: std::mem::take(&mut self.links),
            visible,
        });
        drop(frame);
        hitbox
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        let selected = {
            let frame = self.state.borrow();
            frame.selection.ends(&frame.rows).and_then(|(start, end)| {
                let row = *frame.rows.get(&self.row)?;
                let len = frame.note(&self.row, self.block)?.text.len();
                range_in(start, end, order(row, self.block), len)
            })
        };
        child.paint(window, cx);
        if let Some(range) = selected {
            let wash = hsla(Ink::Accent.color(self.a).with_alpha(0.32));
            for rect in super::select::rects(&self.layout, range) {
                window.paint_quad(fill(rect, wash));
            }
        }
    }
}

#[cfg(test)]
#[path = "row_select_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "row_select_issue_115_tests.rs"]
mod issue_115_tests;
