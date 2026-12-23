#[rustfmt::skip]
mod mirror;

pub use mirror::*;

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug)]
pub enum Arg<'a> {
    Str(&'a str),
    Num(Num),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Num(pub i64);

impl From<i64> for Num {
    fn from(value: i64) -> Num {
        Num(value)
    }
}

impl From<u32> for Num {
    fn from(value: u32) -> Num {
        Num(i64::from(value))
    }
}

impl From<i32> for Num {
    fn from(value: i32) -> Num {
        Num(i64::from(value))
    }
}

impl From<u64> for Num {
    fn from(value: u64) -> Num {
        Num(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl From<usize> for Num {
    fn from(value: usize) -> Num {
        Num(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

#[derive(Clone, Copy)]
pub struct Resolver {
    pub text: fn(&'static str) -> Option<&'static str>,
    pub say: fn(&'static str, &[Arg<'_>]) -> Option<String>,
}

static RESOLVER: OnceLock<Resolver> = OnceLock::new();

pub fn install(resolver: Resolver) {
    let _ = RESOLVER.set(resolver);
}

pub fn installed() -> bool {
    resolver().is_some()
}

#[cfg(not(any(test, feature = "test-words")))]
fn resolver() -> Option<&'static Resolver> {
    RESOLVER.get()
}

#[cfg(any(test, feature = "test-words"))]
fn resolver() -> Option<&'static Resolver> {
    Some(RESOLVER.get_or_init(testing::locale))
}

pub fn text(key: &'static str) -> &'static str {
    resolver().and_then(|r| (r.text)(key)).unwrap_or(key)
}

pub fn say(key: &'static str, args: &[Arg<'_>]) -> String {
    resolver()
        .and_then(|r| (r.say)(key, args))
        .unwrap_or_else(|| key.to_owned())
}

#[cfg(any(test, feature = "test-words"))]
mod testing {
    use super::{Arg, Resolver};

    pub(super) fn locale() -> Resolver {
        Resolver {
            text: |key| notchling_locale::lookup(key).map(|t| t.get()),
            say: |key, args| {
                let args: Vec<notchling_locale::Arg<'_>> = args
                    .iter()
                    .map(|arg| match arg {
                        Arg::Str(s) => notchling_locale::Arg::Str(s),
                        Arg::Num(n) => notchling_locale::Arg::Num(n.0.into()),
                    })
                    .collect();
                notchling_locale::format_key(key, &args)
            },
        }
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod words_tests;
