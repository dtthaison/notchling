use std::sync::Mutex;

pub static SERIAL: Mutex<()> = Mutex::new(());

mod chat_history;
mod notch_rows;
mod subagent_reads;
mod subagents_before_clear;
mod switch_reads;
