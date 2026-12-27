use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui::App;
use notchling_local_api::footprint::{self, Sample};
use notchling_platform::{graphics, heap};

use super::render::cpu_ms;
use crate::chat::view::pane::ROOT_RENDERS;

fn sample() -> Sample {
    Sample {
        at_ms: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64),
        chat_draws: ROOT_RENDERS.load(Ordering::Relaxed),
        cpu_ms: cpu_ms(),
    }
}

pub fn texture_bytes(cx: &mut App) -> Option<u64> {
    cx.windows()
        .into_iter()
        .filter_map(|window| {
            window
                .update(cx, |_, window, _| window.texture_bytes())
                .ok()
                .flatten()
        })
        .map(|bytes| bytes.total())
        .reduce(|sum, bytes| sum + bytes)
}

pub fn watch(cx: &mut App, app_dir: PathBuf) {
    let pid = std::process::id();
    cx.spawn(async move |cx| {
        let mut before = sample();
        loop {
            cx.background_executor()
                .timer(Duration::from_secs(footprint::EVERY_SECS))
                .await;
            let now = sample();
            let mut report = footprint::report(pid, before, now);
            before = now;
            report.texture_bytes = cx.update(texture_bytes).ok().flatten();
            let dir = app_dir.clone();
            cx.background_executor()
                .spawn(async move {
                    if let Some(usage) = heap::usage() {
                        report.heap_used_bytes = Some(usage.used);
                        report.heap_allocated_bytes = Some(usage.allocated);
                    }
                    if let Some(usage) = graphics::usage() {
                        report.gpu_bytes = Some(usage.gpu);
                        report.surface_bytes = Some(usage.surfaces);
                    }
                    footprint::write(&dir, &report).ok();
                    heap::give_back_freed_memory();
                })
                .await;
        }
    })
    .detach();
}
