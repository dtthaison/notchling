use std::sync::Mutex;

pub static SERIAL: Mutex<()> = Mutex::new(());

mod chat_history;
mod subagent_reads;
mod subagents_before_clear;
mod switch_reads;
