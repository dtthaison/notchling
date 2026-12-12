use std::collections::HashMap;

use gpui::{prelude::*, App, Div, ElementId, FocusHandle, Stateful, Window};

#[derive(Default)]
pub struct FocusCycle {
    previous: HashMap<ElementId, FocusHandle>,
    controls: Vec<(ElementId, FocusHandle)>,
}

impl FocusCycle {
    pub fn begin(&mut self) {
        self.previous.clear();
        self.previous.extend(self.controls.drain(..));
    }

    pub fn button(&mut self, button: Stateful<Div>, cx: &App) -> Stateful<Div> {
        let Some(id) = gpui::Element::id(&button) else {
            return button;
        };
        let handle = self
            .previous
            .remove(&id)
            .unwrap_or_else(|| cx.focus_handle().tab_stop(true));
        let button = button.track_focus(&handle);
        self.push(id, handle);
        button
    }

    pub fn push(&mut self, id: impl Into<ElementId>, handle: FocusHandle) {
        self.controls.push((id.into(), handle));
    }

    pub fn focused(&self, window: &Window) -> Option<&ElementId> {
        self.controls
            .iter()
            .find(|(_, handle)| handle.is_focused(window))
            .map(|(id, _)| id)
    }

    pub fn advance(&self, window: &mut Window, back: bool) -> bool {
        let n = self.controls.len();
        if n == 0 {
            return false;
        }
        let current = self
            .controls
            .iter()
            .position(|(_, handle)| handle.is_focused(window));
        let next = match (current, back) {
            (Some(i), true) => (i + n - 1) % n,
            (Some(i), false) => (i + 1) % n,
            (None, true) => n - 1,
            (None, false) => 0,
        };
        window.focus(&self.controls[next].1);
        true
    }
}
