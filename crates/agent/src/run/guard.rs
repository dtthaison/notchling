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
            .map(|v| canonical(&v))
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

fn canonical(value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            let mut entries: Vec<_> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            let parts: Vec<String> = entries
                .into_iter()
                .map(|(k, v)| format!("{}:{}", Value::String(k.clone()), canonical(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", parts.join(","))
        }
        other => other.to_string(),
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
    fn nested_key_order_does_not_matter() {
        let mut g = DoomLoop::default();
        assert!(!g.third(&call("Edit", r#"{"a":{"x":1,"y":[{"p":1,"q":2}]},"b":2}"#)));
        assert!(!g.third(&call("Edit", r#"{"b":2,"a":{"y":[{"q":2,"p":1}],"x":1}}"#)));
        assert!(g.third(&call("Edit", r#"{"a":{"x":1,"y":[{"p":1,"q":2}]},"b":2}"#)));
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
