pub const NO_MESSAGE: &str = "No such message.";
pub const BEING_SENT: &str = "It's being sent.";
pub const CHANGED: &str = "It changed while you edited it.";
pub const IN_QUEUE: &str = "It's in the session's queue.";
pub const BUSY: &str = "It's busy. Try again.";
pub const DELIVERED: &str = "Already delivered.";
pub const STARTED_REASON: &str = "started";

pub fn is_settled(message: &str) -> bool {
    matches!(message, NO_MESSAGE | BEING_SENT | IN_QUEUE | DELIVERED)
}
