use crate::layout::Layout;
use std::path::Path;

pub(crate) fn layout_for(socket: Option<&Path>) -> Option<Layout> {
    let layout = Layout::from_env(socket);
    if layout.is_none() {
        eprintln!("notchling: no home folder in the environment, so no data folder");
    }
    layout
}

pub(crate) fn run_daemon(socket: Option<&Path>) -> i32 {
    let Some(layout) = layout_for(socket) else {
        return 1;
    };
    crate::signals::install();
    match crate::daemon::run(
        layout,
        crate::daemon::DaemonOptions::default(),
        &crate::signals::stop_requested,
    ) {
        Ok(()) => 0,
        Err(e @ crate::daemon::DaemonError::AlreadyRunning(_)) => {
            eprintln!("notchling: {e}");
            0
        }
        Err(e) => {
            eprintln!("notchling: {e}");
            1
        }
    }
}
