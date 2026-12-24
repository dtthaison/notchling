use super::LocalRows;
use notchling_local_api::ApiError;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Clock = Box<dyn Fn() -> Instant + Send + Sync>;

pub struct SharedRows {
    rows: Arc<dyn LocalRows>,
    keep: Duration,
    clock: Clock,
    held: Mutex<Option<(Instant, Vec<Value>)>>,
}

impl SharedRows {
    pub fn new(rows: Arc<dyn LocalRows>, keep: Duration) -> SharedRows {
        SharedRows::with_clock(rows, keep, Box::new(Instant::now))
    }

    fn with_clock(rows: Arc<dyn LocalRows>, keep: Duration, clock: Clock) -> SharedRows {
        SharedRows {
            rows,
            keep,
            clock,
            held: Mutex::new(None),
        }
    }
}

impl LocalRows for SharedRows {
    fn rows(&self) -> Result<Vec<Value>, ApiError> {
        self.rows.rows()
    }

    fn complete_rows(&self) -> Result<Option<Vec<Value>>, ApiError> {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((built, rows)) = held.as_ref() {
            if (self.clock)().saturating_duration_since(*built) < self.keep {
                return Ok(Some(rows.clone()));
            }
        }
        *held = None;
        let answer = self.rows.complete_rows()?;
        *held = answer.clone().map(|rows| ((self.clock)(), rows));
        Ok(answer)
    }
}

#[cfg(test)]
#[path = "shared_rows_tests.rs"]
mod tests;
