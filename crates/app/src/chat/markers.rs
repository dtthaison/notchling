pub const EXITED: &str = "Exited";
pub const FAILED_LABELS: [&str; 2] = ["Failed", "Error"];
pub const ENDED_LABELS: [&str; 12] = [
    EXITED,
    "Stopped",
    "Failed",
    "Killed",
    "Crashed",
    "Error",
    "Errored",
    "Ended",
    "Cancelled",
    "Canceled",
    "Dead",
    "Gone",
];
pub const CODEX_GROUP: &str = "Codex";

pub const GONE: &str = "isn't showing that permission";
pub const QUESTION_GONE: &str = "isn't open in the session any more";
pub const DIALOG: &str = "The session is asking you something";
pub const ANSWER_IN_TERMINAL: &str = "Answer it in the terminal";
pub const APPROVE: &str = "approve ";
pub const ANSWER_PREFIX: &str = "answer:";
pub const DIDNT_ANSWER: &str = "didn't answer in time";
pub const CLOSED_CONNECTION: &str = "closed the connection";

pub const FILE_TOOLS: [&str; 5] = ["Write", "Edit", "MultiEdit", "NotebookEdit", "Read"];
pub const NO_ALWAYS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

pub const PAST_STEPS: [&str; 8] = [
    "Ran ",
    "Read ",
    "Edited ",
    "Wrote ",
    "Searched the web for ",
    "Searched for ",
    "Found files matching ",
    "Used ",
];

pub fn model_command(id: &str) -> String {
    format!("/model {id}")
}

pub fn effort_command(level: &str) -> String {
    format!("/effort {level}")
}

pub const OUTBOX_BUBBLE: &str = "Outbox Bubble";
pub const UNSENT_ANSWER: &str = "Unsent Answer";

pub fn bubble_part(queued: bool, sending: bool) -> &'static str {
    match (queued, sending) {
        (_, true) => "Sending Bubble",
        (true, false) => "Queued Bubble",
        (false, false) => "Your Message",
    }
}

pub const FACT_FOLDER: &str = "Folder";
pub const FACT_BRANCH: &str = "Branch";
pub const FACT_TURNS: &str = "Turns";
pub const FACT_TOKENS: &str = "Tokens";
pub const FACT_COMMANDS: &str = "Commands";
pub const FACT_MODEL: &str = "Model";
pub const FACT_ENDPOINT: &str = "Endpoint";
pub const FACT_MODE: &str = "Mode";
pub const FACT_EFFORT: &str = "Effort";
pub const FACT_RUNS_IN: &str = "Runs in";
pub const FACT_AUTO: &str = "Auto";
pub const FACT_AUTO_CALL: &str = "Auto call";

pub const TOOL_CLAUDE_CODE: &str = "Claude Code";
pub const TOOL_CODEX: &str = "Codex";
pub const TOOL_ANTIGRAVITY: &str = "Antigravity";
pub const TOOL_NOTCHLING: &str = "Notchling Agent";
