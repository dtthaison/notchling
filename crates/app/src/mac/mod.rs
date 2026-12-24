pub mod app_icons;
pub mod appearance;
pub mod attention_watch;
pub mod bench;
pub mod bench_events;
pub mod bench_scroll;
pub mod big_blocks;
pub mod capture;
pub mod dock;
mod footprint;
pub mod gate;
pub mod hotkey;
pub mod images;
pub mod native_spin;
pub mod native_spin_geometry;
pub mod pair_prompt;
pub mod render;
pub mod restart_notice;
pub mod rich_clip;
pub mod settings_live;
pub mod shell;
pub mod sound;
pub mod tray;
mod tray_draw;
mod tray_view;
pub mod update_watch;
pub mod vault_prompts;
pub mod views;
pub mod window;

use std::io::Write;

use crate::cli::Command;

pub fn run(command: Command) -> i32 {
    match command {
        Command::Run {
            data_root,
            open_chat,
        } => shell::run(data_root, open_chat),
        Command::Render {
            view,
            out,
            data_root,
        } => render::run(&view, &out, data_root.as_deref()),
        Command::ProbeChoices { read: false } => probe(crate::remembered_probe::run),
        Command::ProbeChoices { read: true } => probe(crate::remembered_probe::read),
        Command::DrawSvg { room, deadline } => crate::chat::svg_helper::serve(room, deadline),
        Command::Version | Command::Help => 0,
    }
}

fn probe(run: fn(&mut dyn Write) -> std::io::Result<i32>) -> i32 {
    run(&mut std::io::stdout()).unwrap_or(1)
}
