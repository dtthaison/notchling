use super::command_scope::{env_rest, stays_inside};
use crate::ask::simple_commands;
use serde_json::Value;
use std::path::Path;

fn command_line(request: &Value) -> Option<&str> {
    let call = request.get("params")?.get("toolCall")?;
    call.get("rawInput")
        .and_then(|v| v.get("CommandLine"))
        .or_else(|| call.get("args").and_then(|v| v.get("CommandLine")))
        .and_then(Value::as_str)
}

fn plain_words(command: &str) -> bool {
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            '\n' => return false,
            '\'' => loop {
                match chars.next() {
                    None | Some('\n') => return false,
                    Some('\'') => break,
                    Some(_) => {}
                }
            },
            '"' => loop {
                match chars.next() {
                    None | Some('\n' | '$' | '`' | '!') => return false,
                    Some('"') => break,
                    Some('\\') => match chars.next() {
                        None | Some('\n' | '$' | '`' | '!') => return false,
                        Some(_) => {}
                    },
                    Some(_) => {}
                }
            },
            '\\' => match chars.next() {
                None | Some('\n') => return false,
                Some(_) => {}
            },
            c if c.is_ascii_alphanumeric() || " -_./,:@+%".contains(c) => {}
            _ => return false,
        }
    }
    true
}

pub fn allows(request: &Value, binary: &Path) -> bool {
    let Some(binary) = binary.to_str().filter(|b| b.starts_with('/')) else {
        return false;
    };
    let Some(command) = command_line(request) else {
        return false;
    };
    if !plain_words(command) {
        return false;
    }
    let Some(commands) = simple_commands(command) else {
        return false;
    };
    let [words] = commands.as_slice() else {
        return false;
    };
    let [program, ask, wait, ..] = words.as_slice() else {
        return false;
    };
    program == binary && ask == "ask" && wait == "--wait"
}

pub fn runs_listed(request: &Value, listed: &[String], folder: &Path) -> bool {
    if listed.is_empty() {
        return false;
    }
    let Some(command) = command_line(request) else {
        return false;
    };
    let Some(rest) = env_rest(command) else {
        return false;
    };
    if !plain_words(rest) {
        return false;
    }
    let Some(commands) = simple_commands(command) else {
        return false;
    };
    let [words] = commands.as_slice() else {
        return false;
    };
    let Some(own) = simple_commands(rest) else {
        return false;
    };
    let [own] = own.as_slice() else {
        return false;
    };
    stays_inside(own, folder)
        && listed.iter().any(|entry| {
            let wanted: Vec<&str> = entry.split_whitespace().collect();
            !wanted.is_empty()
                && words.len() >= wanted.len()
                && words.iter().zip(&wanted).all(|(w, p)| w == p)
        })
}

#[cfg(test)]
#[path = "agy_ask_tests.rs"]
mod tests;
