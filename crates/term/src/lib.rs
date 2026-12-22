#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod ask_dialog;
mod csi;
mod frames;
pub mod input_box;
#[cfg(test)]
mod input_box_blank_tests;
#[cfg(test)]
mod input_box_chips_tests;
#[cfg(test)]
mod input_box_ghost_tests;
#[cfg(test)]
mod input_box_guard_tests;
#[cfg(test)]
mod input_box_hint_tests;
#[cfg(test)]
mod input_box_invisible_tests;
#[cfg(test)]
mod input_box_picture_tests;
pub mod iso;
pub mod json;
pub mod keys;
mod live;
pub mod permission_dialog;
pub mod picture;
pub mod pty;
mod screen;
pub mod screen_dialog;
pub mod shell_output;
pub mod stored;
mod width;

pub use ask_dialog::dialog_open;
pub use live::Terminal;
pub use pty::{Pty, PtyCommand, PtyError, ReadOutcome, StartStep};
pub use screen::{Shade, TermCell, TermColor, TermStyle, TerminalScreen};
