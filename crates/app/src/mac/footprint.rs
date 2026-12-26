use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use gpui::App;
use notchling_local_api::footprint::{self, Sample};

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

pub fn watch(cx: &mut App, app_dir: PathBuf) {
    let pid = std::process::id();
    cx.spawn(async move |cx| {
        let mut before = sample();
        loop {
            cx.background_executor()
                .timer(Duration::from_secs(footprint::EVERY_SECS))
                .await;
            let now = sample();
            let report = footprint::report(pid, before, now);
            before = now;
            let dir = app_dir.clone();
            cx.background_executor()
                .spawn(async move {
                    footprint::write(&dir, &report).ok();
                    notchling_platform::heap::give_back_freed_memory();
                })
                .await;
        }
    })
    .detach();
}
