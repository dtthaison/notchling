use notchling_engine::settings::keys::{DISK_MIN_FREE_FOR_WRITE, DISK_PAUSE_FREE, DISK_WARN_FREE};
use notchling_engine::settings::spec;
use notchling_locale as t;
use serde_json::Value;

use super::settings::{value, Field, Row, Unit};

const STEP_GB: i64 = 5;

pub fn rows(read: &dyn Fn(&str) -> Option<Value>) -> Vec<Row> {
    vec![
        gigabytes(
            read,
            DISK_MIN_FREE_FOR_WRITE,
            t::settings::disk_min_free_for_write_gb(),
        ),
        gigabytes(read, DISK_WARN_FREE, t::settings::disk_warn_free_gb()),
        gigabytes(read, DISK_PAUSE_FREE, t::settings::disk_pause_free_gb()),
    ]
}

fn gigabytes(read: &dyn Fn(&str) -> Option<Value>, key: &'static str, title: &'static str) -> Row {
    let found = spec(key);
    let (min, max) = found.and_then(|s| s.range).unwrap_or((1, 1000));
    let fallback = found
        .and_then(|s| s.default_value())
        .and_then(|v| v.as_i64())
        .unwrap_or(min);
    Row {
        key,
        title,
        field: Field::Stepper {
            value: value(read, key)
                .and_then(|v| v.as_i64())
                .unwrap_or(fallback)
                .clamp(min, max),
            min,
            max,
            step: STEP_GB,
            unit: Unit::Gigabytes,
        },
    }
}
