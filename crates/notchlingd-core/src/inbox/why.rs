use notchling_local_api::ApiError;
use serde_json::Value;
use std::sync::{Mutex, MutexGuard, PoisonError};

const CARD: &str = "card";

#[derive(Default)]
pub struct Why(Mutex<Option<String>>);

impl Why {
    fn held(&self) -> MutexGuard<'_, Option<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn refuse(&self, why: impl Into<String>) -> bool {
        *self.held() = Some(why.into());
        false
    }

    pub fn done_or(&self, done: bool, why: impl Into<String>) -> bool {
        done || self.refuse(why)
    }

    pub fn take(&self) -> Option<String> {
        self.held().take()
    }
}

pub fn for_card(error: ApiError, words: impl Into<String>) -> ApiError {
    error.with_field(CARD, Value::String(words.into()))
}

pub fn card_words_or<'a>(error: &'a ApiError, other: &'a str) -> &'a str {
    error
        .data
        .as_ref()
        .and_then(|data| data[CARD].as_str())
        .unwrap_or(other)
}

pub fn card_words(error: &ApiError) -> &str {
    error
        .data
        .as_ref()
        .and_then(|data| data.get(CARD))
        .and_then(Value::as_str)
        .unwrap_or(&error.message)
}
