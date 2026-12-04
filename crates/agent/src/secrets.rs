use notchling_engine::vault::{hide_forms, Redactor};
use std::collections::BTreeMap;
use zeroize::Zeroize;

pub const MASK: &str = "***";

pub trait Env {
    fn get(&self, name: &str) -> Option<String>;
    fn remove(&mut self, name: &str);
}

pub struct ProcessEnv;

impl Env for ProcessEnv {
    fn get(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn remove(&mut self, name: &str) {
        std::env::remove_var(name);
    }
}

#[derive(Default)]
pub struct MapEnv(pub BTreeMap<String, String>);

impl Env for MapEnv {
    fn get(&self, name: &str) -> Option<String> {
        self.0.get(name).cloned()
    }

    fn remove(&mut self, name: &str) {
        self.0.remove(name);
    }
}

pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Secret {
        Secret(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[derive(Clone, Default)]
pub struct Masker {
    hide: BTreeMap<String, String>,
}

impl Masker {
    pub fn none() -> Masker {
        Masker::default()
    }

    pub fn of(secrets: &[&str]) -> Masker {
        let mut hide = BTreeMap::new();
        for secret in secrets {
            hide.extend(hide_forms(secret, MASK));
        }
        Masker { hide }
    }

    pub fn mask(&self, text: &str) -> String {
        if self.hide.is_empty() {
            return text.to_string();
        }
        let mut stream = self.stream();
        let mut out = stream.push(text);
        out.push_str(&stream.finish());
        out
    }

    pub fn stream(&self) -> MaskStream {
        MaskStream {
            redactor: Redactor::new(&self.hide),
            carry: Vec::new(),
            active: !self.hide.is_empty(),
        }
    }
}

pub struct MaskStream {
    redactor: Redactor,
    carry: Vec<u8>,
    active: bool,
}

impl MaskStream {
    pub fn push(&mut self, text: &str) -> String {
        if !self.active {
            return text.to_string();
        }
        let bytes = self.redactor.feed(text.as_bytes());
        self.text_of(bytes)
    }

    pub fn finish(&mut self) -> String {
        if !self.active {
            return String::new();
        }
        let bytes = self.redactor.finish();
        let mut out = self.text_of(bytes);
        out.push_str(&String::from_utf8_lossy(&std::mem::take(&mut self.carry)));
        out
    }

    fn text_of(&mut self, bytes: Vec<u8>) -> String {
        let mut all = std::mem::take(&mut self.carry);
        all.extend(bytes);
        match std::str::from_utf8(&all) {
            Ok(s) => s.to_string(),
            Err(e) => {
                let good = e.valid_up_to();
                if e.error_len().is_none() {
                    self.carry = all[good..].to_vec();
                    String::from_utf8_lossy(&all[..good]).into_owned()
                } else {
                    String::from_utf8_lossy(&all).into_owned()
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_masked_whole_and_when_split_across_pieces() {
        let key = "sk-test-0123456789abcdef";
        let masker = Masker::of(&[key]);
        assert_eq!(masker.mask(&format!("a {key} b")), "a *** b");
        let mut stream = masker.stream();
        let mut out = String::new();
        for piece in ["token sk-test-01", "23456789", "abcdef done é"] {
            out.push_str(&stream.push(piece));
        }
        out.push_str(&stream.finish());
        assert_eq!(out, "token *** done é");
    }

    #[test]
    fn nothing_to_hide_passes_text_through() {
        assert_eq!(Masker::none().mask("plain"), "plain");
    }

    #[test]
    fn a_secret_never_prints_in_debug() {
        let s = Secret::new("abc-secret".into());
        assert!(!format!("{s:?}").contains("abc"));
        assert_eq!(s.expose(), "abc-secret");
    }
}
