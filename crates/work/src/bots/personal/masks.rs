use base64::Engine as _;
use std::collections::BTreeSet;

use super::secrets::MIN_SHARE_LEN;
use notchling_engine::vault::redact::wipe_string;

pub struct MaskSet {
    forms: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Masked {
    pub text: String,
    pub hits: BTreeSet<String>,
}

pub fn mask_of(name: &str) -> String {
    format!("[secret:{name}]")
}

pub fn maskable(value: &str) -> bool {
    value.len() >= MIN_SHARE_LEN
}

fn url_encoded(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn hex(value: &str, upper: bool) -> String {
    value
        .bytes()
        .map(|b| {
            if upper {
                format!("{b:02X}")
            } else {
                format!("{b:02x}")
            }
        })
        .collect()
}

pub fn forms(value: &str) -> Vec<String> {
    if !maskable(value) {
        return Vec::new();
    }
    let mut all: BTreeSet<String> = BTreeSet::new();
    let mut add = |v: &str| {
        let b = v.as_bytes();
        all.insert(v.to_string());
        all.insert(base64::engine::general_purpose::STANDARD.encode(b));
        all.insert(base64::engine::general_purpose::STANDARD_NO_PAD.encode(b));
        all.insert(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b));
        all.insert(url_encoded(v));
        all.insert(url_encoded(v).to_ascii_lowercase());
        all.insert(hex(v, false));
        all.insert(hex(v, true));
        if let Ok(json) = serde_json::to_string(v) {
            all.insert(json.trim_matches('"').to_string());
        }
    };
    add(value);
    if value.contains('\n') {
        for line in value.lines().map(str::trim).filter(|l| maskable(l)) {
            add(line);
        }
    }
    all.into_iter().filter(|f| maskable(f)).collect()
}

impl MaskSet {
    pub fn new(values: &[(String, String)]) -> MaskSet {
        let mut forms_list: Vec<(String, String)> = values
            .iter()
            .filter(|(_, v)| maskable(v))
            .flat_map(|(name, v)| forms(v).into_iter().map(move |f| (f, name.clone())))
            .collect();
        forms_list.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        forms_list.dedup_by(|a, b| a.0 == b.0);
        MaskSet { forms: forms_list }
    }

    pub fn union(&self, other: &MaskSet) -> MaskSet {
        let mut forms_list: Vec<(String, String)> =
            self.forms.iter().chain(&other.forms).cloned().collect();
        forms_list.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        forms_list.dedup_by(|a, b| a.0 == b.0);
        MaskSet { forms: forms_list }
    }

    pub fn is_empty(&self) -> bool {
        self.forms.is_empty()
    }

    pub fn mask(&self, text: &str) -> Masked {
        let mut out = text.to_string();
        let mut hits = BTreeSet::new();
        for (form, name) in &self.forms {
            if out.contains(form.as_str()) {
                out = out.replace(form.as_str(), &mask_of(name));
                hits.insert(name.clone());
            }
        }
        Masked { text: out, hits }
    }

    pub fn mask_json(&self, value: &serde_json::Value) -> (serde_json::Value, BTreeSet<String>) {
        let mut hits = BTreeSet::new();
        let out = self.walk(value, &mut hits);
        (out, hits)
    }

    fn walk(&self, value: &serde_json::Value, hits: &mut BTreeSet<String>) -> serde_json::Value {
        use serde_json::Value as V;
        match value {
            V::String(s) => {
                let m = self.mask(s);
                hits.extend(m.hits);
                V::String(m.text)
            }
            V::Array(items) => V::Array(items.iter().map(|v| self.walk(v, hits)).collect()),
            V::Object(map) => V::Object(
                map.iter()
                    .map(|(k, v)| {
                        let m = self.mask(k);
                        hits.extend(m.hits);
                        (m.text, self.walk(v, hits))
                    })
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

impl Drop for MaskSet {
    fn drop(&mut self) {
        for (form, _) in std::mem::take(&mut self.forms) {
            wipe_string(form);
        }
    }
}
