use crate::provider::ToolCall;

pub const SAME_CALL_LIMIT: u32 = 3;

#[derive(Default)]
pub struct DoomLoop {
    last: Option<String>,
    count: u32,
}

impl DoomLoop {
    pub fn third(&mut self, call: &ToolCall) -> bool {
        let args = call
            .arguments()
            .map(|v| v.to_string())
            .unwrap_or_else(|_| call.raw_arguments.clone());
        let key = format!("{}\u{0}{args}", call.name.to_lowercase());
        if self.last.as_deref() == Some(key.as_str()) {
            self.count += 1;
        } else {
            self.last = Some(key);
            self.count = 1;
        }
        self.count >= SAME_CALL_LIMIT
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
    fn only_calls_in_a_row_count() {
        let mut g = DoomLoop::default();
        for _ in 0..5 {
            assert!(!g.third(&call("Read", r#"{"a":1}"#)));
            assert!(!g.third(&call("Read", r#"{"a":2}"#)));
        }
        assert!(!g.third(&call("Read", r#"{"a":1}"#)));
        assert!(!g.third(&call("Read", r#"{"a":1}"#)));
        assert!(g.third(&call("Read", r#"{"a":1}"#)));
    }

    #[test]
    fn different_arguments_are_different_calls() {
        let mut g = DoomLoop::default();
        for i in 0..5 {
            assert!(!g.third(&call("Read", &format!(r#"{{"n":{i}}}"#))));
        }
    }
}
