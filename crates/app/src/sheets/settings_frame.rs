use std::path::Path;

use notchling_engine::settings::Settings;
use serde_json::{json, Value};

pub const KEY: &str = "settingsSheet";

pub const MIN_WIDTH: f32 = 600.0;
pub const MIN_HEIGHT: f32 = 420.0;
pub const DEFAULT_WIDTH: f32 = 900.0;
pub const DEFAULT_HEIGHT: f32 = 640.0;
pub const MARGIN: f32 = 40.0;

pub const SIDEBAR_DEFAULT: f32 = 240.0;
pub const SIDEBAR_MIN: f32 = 180.0;
pub const SIDEBAR_MAX: f32 = 360.0;
pub const PAGE_MIN: f32 = 360.0;

pub const EDGE_HIT: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub x: bool,
    pub y: bool,
}

impl Edge {
    pub const ALL: [(Edge, i8, i8); 8] = [
        (Edge { x: true, y: false }, -1, 0),
        (Edge { x: true, y: false }, 1, 0),
        (Edge { x: false, y: true }, 0, -1),
        (Edge { x: false, y: true }, 0, 1),
        (Edge { x: true, y: true }, -1, -1),
        (Edge { x: true, y: true }, 1, -1),
        (Edge { x: true, y: true }, -1, 1),
        (Edge { x: true, y: true }, 1, 1),
    ];
}

fn fit(length: f32, min: f32, window: f32) -> f32 {
    let max = (window - 2.0 * MARGIN).max(0.0);
    length.min(max).max(min.min(max))
}

pub fn size(wanted: (f32, f32), window: (f32, f32)) -> (f32, f32) {
    (
        fit(wanted.0, MIN_WIDTH, window.0),
        fit(wanted.1, MIN_HEIGHT, window.1),
    )
}

pub fn dragged(edge: Edge, pointer: (f32, f32), window: (f32, f32), now: (f32, f32)) -> (f32, f32) {
    let span = |on: bool, at: f32, whole: f32, current: f32| {
        if on {
            2.0 * (at - whole / 2.0).abs()
        } else {
            current
        }
    };
    size(
        (
            span(edge.x, pointer.0, window.0, now.0),
            span(edge.y, pointer.1, window.1, now.1),
        ),
        window,
    )
}

pub fn sidebar_room(sheet_width: f32) -> f32 {
    SIDEBAR_MAX.min(sheet_width - PAGE_MIN).max(SIDEBAR_MIN)
}

pub fn sidebar_shown(preferred: f32, sheet_width: f32) -> Option<f32> {
    (sheet_width >= SIDEBAR_MIN + PAGE_MIN)
        .then(|| preferred.clamp(SIDEBAR_MIN, sidebar_room(sheet_width)))
}

pub fn sidebar_dragged(pointer_x: f32, sheet_left: f32, sheet_width: f32) -> f32 {
    (pointer_x - sheet_left).clamp(SIDEBAR_MIN, sidebar_room(sheet_width))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Saved {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub sidebar: Option<f32>,
}

fn ratio(length: f32, window: f32) -> Option<f32> {
    (window > 0.0)
        .then(|| length / window)
        .filter(|r| r.is_finite() && *r > 0.0 && *r <= 1.0)
}

impl Saved {
    pub fn size(&self, window: (f32, f32)) -> (f32, f32) {
        let part = |r: Option<f32>, whole: f32, default: f32| r.map_or(default, |r| r * whole);
        size(
            (
                part(self.width, window.0, DEFAULT_WIDTH),
                part(self.height, window.1, DEFAULT_HEIGHT),
            ),
            window,
        )
    }

    pub fn resized(&mut self, to: (f32, f32), window: (f32, f32)) {
        self.width = ratio(to.0, window.0).or(self.width);
        self.height = ratio(to.1, window.1).or(self.height);
    }

    pub fn sidebar_width(&self) -> f32 {
        self.sidebar
            .map_or(SIDEBAR_DEFAULT, |w| w.clamp(SIDEBAR_MIN, SIDEBAR_MAX))
    }

    pub fn set_sidebar(&mut self, width: f32) {
        let width = width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
        self.sidebar = ((width - SIDEBAR_DEFAULT).abs() > 0.5).then_some(width);
    }

    pub fn to_value(&self) -> Value {
        json!({"width": self.width, "height": self.height, "sidebar": self.sidebar})
    }

    pub fn from_value(value: Option<&Value>) -> Saved {
        let Some(v) = value.and_then(Value::as_object) else {
            return Saved::default();
        };
        let number = |k: &str| {
            v.get(k)
                .and_then(Value::as_f64)
                .map(|n| n as f32)
                .filter(|n| n.is_finite() && *n > 0.0)
        };
        Saved {
            width: number("width").filter(|r| *r <= 1.0),
            height: number("height").filter(|r| *r <= 1.0),
            sidebar: number("sidebar").map(|w| w.clamp(SIDEBAR_MIN, SIDEBAR_MAX)),
        }
    }
}

pub fn save(settings: &Path, saved: &Saved) -> Result<(), String> {
    let mut store = Settings::open(settings).map_err(|e| e.to_string())?;
    store.set(KEY, saved.to_value()).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "settings_frame_tests.rs"]
mod tests;
