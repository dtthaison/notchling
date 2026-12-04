use crate::provider::ToolCall;
use std::collections::HashMap;

pub const SAME_CALL_LIMIT: u32 = 3;

#[derive(Default)]
pub struct DoomLoop {
    seen: HashMap<String, u32>,
}

impl DoomLoop {
    pub fn third(&mut self, call: &ToolCall) -> bool {
        let args = call
            .arguments()
            .map(|v| v.to_string())
            .unwrap_or_else(|_| call.raw_arguments.clone());
        let key = format!("{}\u{0}{args}", call.name.to_lowercase());
        let count = self.seen.entry(key).or_insert(0);
        *count += 1;
        *count >= SAME_CALL_LIMIT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: &str) -> ToolCall {
        ToolCall {
            id: "c".into(),
            name: name.into(),
            raw_arguments: args.into(),
        }
    }

    #[test]
    fn the_third_identical_call_trips_it_whatever_the_spacing_or_key_order() {
        let mut g = DoomLoop::default();
        assert!(!g.third(&call("Read", r#"{"a":1,"b":2}"#)));
        assert!(!g.third(&call("read", r#"{ "b": 2, "a": 1 }"#)));
        assert!(g.third(&call("Read", r#"{"a":1,"b":2}"#)));
    }

    #[test]
    fn different_arguments_are_different_calls() {
        let mut g = DoomLoop::default();
        for i in 0..5 {
            assert!(!g.third(&call("Read", &format!(r#"{{"n":{i}}}"#))));
        }
    }
}
