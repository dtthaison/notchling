use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui::TestAppContext;

use super::install_with;

#[gpui::test]
fn the_tool_icons_are_not_loaded_on_the_startup_path(cx: &mut TestAppContext) {
    let loaded = Arc::new(AtomicBool::new(false));
    let seen = loaded.clone();
    cx.update(|cx| {
        install_with(
            move || {
                seen.store(true, Ordering::SeqCst);
                Vec::new()
            },
            cx,
        );
        assert!(
            !loaded.load(Ordering::SeqCst),
            "the icons were loaded before the first frame could be drawn"
        );
    });
    cx.run_until_parked();
    assert!(loaded.load(Ordering::SeqCst), "the icons were never loaded");
}
