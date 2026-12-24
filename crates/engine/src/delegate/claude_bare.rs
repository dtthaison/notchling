use super::claude_run;
use super::options::Options;
use serde_json::Value;

pub const NOTE_NO_TOOLS: &str =
    "Notchling note: you have no tools in this job: answer from the text you were given.";
pub const KEPT_TOOLS: &str =
    "Claude Code didn't confirm that it runs without tools, so it was stopped.";
pub const NEEDS_NOTHING: &str =
    "A Claude Code job without tools can't write, run commands or resume a session.";
pub const NO_ATTACHMENTS: &str = "CLAUDE_CODE_DISABLE_ATTACHMENTS";

const NO_TOOLS_FLAGS: [&str; 6] = [
    "--tools",
    "",
    "--strict-mcp-config",
    "--safe-mode",
    "--disable-slash-commands",
    "--no-session-persistence",
];

pub(super) fn asks_for_more(options: &Options) -> bool {
    options.write || !options.commands.is_empty() || options.session.is_some()
}

pub(super) fn arguments(options: &Options) -> Vec<String> {
    let mut args = claude_run::arguments(options);
    args.extend(NO_TOOLS_FLAGS.iter().map(|flag| flag.to_string()));
    args
}

pub(super) fn prompt_of(options: &Options) -> String {
    format!("{}\n\n{NOTE_NO_TOOLS}", options.prompt)
}

#[derive(Default)]
pub(super) struct Proof {
    shown: bool,
    broken: bool,
}

impl Proof {
    pub(super) fn admits(&mut self, line: &str) -> bool {
        let Ok(root) = serde_json::from_str::<Value>(line.trim()) else {
            return true;
        };
        let word = |key: &str| root.get(key).and_then(Value::as_str).unwrap_or("");
        let none = |key: &str| {
            root.get(key)
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
        };
        let admitted = match word("type") {
            "system" if word("subtype") == "init" => {
                let bare = none("tools") && none("mcp_servers");
                self.shown |= bare;
                bare
            }
            "assistant" | "user" => self.shown,
            "result" => {
                self.shown
                    || root.get("is_error").and_then(Value::as_bool) == Some(true)
                    || word("subtype").starts_with("error")
            }
            _ => true,
        };
        self.broken |= !admitted;
        admitted
    }

    pub(super) fn broken(&self) -> bool {
        self.broken
    }

    pub(super) fn missing(&self) -> bool {
        !self.shown
    }
}

#[cfg(test)]
#[path = "claude_bare_tests.rs"]
mod tests;
