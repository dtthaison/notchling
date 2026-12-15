use notchling_engine::settings::spec;
use notchling_locale as t;
use serde_json::Value;

use super::settings::{value, Field, Row, Unit};

pub fn poll_row(read: &dyn Fn(&str) -> Option<Value>) -> Row {
    let (min, max) = spec("githubPollMinutes")
        .and_then(|s| s.range)
        .unwrap_or((2, 60));
    Row {
        key: "githubPollMinutes",
        title: t::settings::github_poll_minutes(),
        field: Field::Stepper {
            value: value(read, "githubPollMinutes")
                .and_then(|v| v.as_i64())
                .unwrap_or(5)
                .clamp(min, max),
            min,
            max,
            step: 1,
            unit: Unit::Minutes,
        },
    }
}
