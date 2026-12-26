use std::sync::Mutex;

#[path = "../all/common/mod.rs"]
mod common;

pub static SERIAL: Mutex<()> = Mutex::new(());

mod chat_budget;
mod heap_peaks;
mod transcript_finished_agents;
mod transcript_shell_titles_reads;
mod transcript_snapshot_rows;
mod transcript_subagents_handed_back;
