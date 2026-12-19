use crate::layout::Layout;
use crate::{daemon, signals};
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
    signals::install();
    match daemon::run(
        layout,
        daemon::DaemonOptions::default(),
        &signals::stop_requested,
    ) {
        Ok(()) => 0,
        Err(e @ daemon::DaemonError::AlreadyRunning(_)) => {
            eprintln!("notchling: {e}");
            0
        }
        Err(e) => {
            eprintln!("notchling: {e}");
            1
        }
    }
}
